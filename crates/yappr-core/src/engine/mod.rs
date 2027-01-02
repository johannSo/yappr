//! Speech to text on this computer, with transcribe.cpp.

pub mod live;
mod local;
pub mod segments;

pub use local::LocalEngine;

use crate::audio;
use crate::catalog::LanguagePlan;
use anyhow::Result;
use segments::Span;
use std::path::Path;
use std::sync::OnceLock;
use transcribe_cpp::{
    Device, DeviceType, Error as NativeError, Feature, LangIdOptions, LangIdSession, Model,
    ModelOptions, RunOptions, Session, SessionOptions, VadOptions, VadSession,
};

pub use yappr_link::request::CancelToken;

/// Silero VAD, about 1 MB, always available.
static VAD_MODEL: &[u8] = include_bytes!("../../../../assets/models/silero-vad-v6.2-F32.gguf");

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("cancelled")]
    Cancelled,
    #[error("there isn't enough memory for this model")]
    OutOfMemory,
    #[error("the model file can't be used: {0}")]
    BadModel(String),
    #[error("{0}")]
    Failed(String),
}

impl From<NativeError> for EngineError {
    fn from(e: NativeError) -> Self {
        match e {
            NativeError::Aborted { .. } => Self::Cancelled,
            NativeError::OutOfMemory(_) => Self::OutOfMemory,
            NativeError::ModelFileNotFound(m) | NativeError::ModelLoad(m) => Self::BadModel(m),
            other => Self::Failed(other.to_string()),
        }
    }
}

/// Loads the CPU and GPU modules once per process. ggml picks the fastest CPU
/// module this processor can run, which is how one build serves both a
/// processor with AVX2 and one that stops at SSE4.2.
pub fn init() -> Result<()> {
    static INIT: OnceLock<Result<(), String>> = OnceLock::new();
    INIT.get_or_init(|| {
        transcribe_cpp::init_logging();
        transcribe_cpp::init_backends_default().map_err(|e| e.to_string())
    })
    .clone()
    .map_err(|e| anyhow::anyhow!("the speech engine can't start: {e}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Processor {
    Cpu,
    Gpu,
}

/// Mesa's software renderers show up as Vulkan devices. They are the CPU in
/// disguise and much slower than using it directly.
fn is_software_renderer(name: &str, description: &str) -> bool {
    let text = format!("{name} {description}").to_lowercase();
    [
        "llvmpipe",
        "lavapipe",
        "softpipe",
        "swiftshader",
        "software",
    ]
    .iter()
    .any(|needle| text.contains(needle))
}

fn usable_gpu(device: &Device) -> bool {
    matches!(device.device_type, DeviceType::Gpu | DeviceType::Igpu)
        && !is_software_renderer(&device.name, &device.description)
}

fn find_device(processor: Processor) -> Option<Device> {
    let devices = transcribe_cpp::devices();
    match processor {
        Processor::Cpu => devices
            .into_iter()
            .find(|d| d.device_type == DeviceType::Cpu && d.kind == "cpu"),
        // A separate card before one built into the processor.
        Processor::Gpu => devices
            .into_iter()
            .filter(usable_gpu)
            .min_by_key(|d| (d.device_type != DeviceType::Gpu, u64::MAX - d.memory_total)),
    }
}

/// Whether a real graphics processor can be used for transcription.
pub fn has_gpu() -> bool {
    gpu().is_some()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gpu {
    pub description: String,
    /// A card of its own rather than part of the processor.
    pub separate: bool,
    pub memory: u64,
    pub free: u64,
}

pub fn gpu() -> Option<Gpu> {
    init().ok()?;
    find_device(Processor::Gpu).map(|d| Gpu {
        separate: d.device_type == DeviceType::Gpu,
        memory: d.memory_total,
        free: d.memory_free,
        description: d.description,
    })
}

/// One line per device, for the problem report and the log.
pub fn describe_devices() -> Vec<String> {
    if let Err(e) = init() {
        return vec![e.to_string()];
    }
    transcribe_cpp::devices()
        .iter()
        .map(|d| {
            let skipped = if d.kind != "cpu" && !usable_gpu(d) {
                " (not used)"
            } else {
                ""
            };
            format!("{} [{}] {}{skipped}", d.name, d.kind, d.description)
        })
        .collect()
}

/// Physical cores: a second thread on the same core only slows ggml down.
pub fn threads() -> i32 {
    static THREADS: OnceLock<i32> = OnceLock::new();
    *THREADS.get_or_init(|| {
        let logical = std::thread::available_parallelism().map_or(4, |n| n.get());
        let physical = std::fs::read_to_string("/proc/cpuinfo")
            .map(|info| count_cores(&info))
            .unwrap_or(0);
        let cores = if physical == 0 {
            logical
        } else {
            physical.min(logical)
        };
        cores.clamp(1, 16) as i32
    })
}

fn count_cores(cpuinfo: &str) -> usize {
    let mut cores = std::collections::HashSet::new();
    let (mut package, mut core) = (String::new(), None);
    for line in cpuinfo.lines().chain([""]) {
        match line.split_once(':').map(|(k, v)| (k.trim(), v.trim())) {
            Some(("physical id", v)) => package = v.to_owned(),
            Some(("core id", v)) => core = Some(v.to_owned()),
            Some(_) => {}
            None => {
                if let Some(core) = core.take() {
                    cores.insert((package.clone(), core));
                }
            }
        }
    }
    cores.len()
}

/// A speech model in memory.
pub struct LoadedModel {
    // Declared before `model`: sessions go first.
    session: Session,
    model: Model,
    processor: Processor,
}

impl LoadedModel {
    /// Loads on `processor` exactly, without falling back.
    pub fn load_on(path: &Path, processor: Processor) -> Result<Self, EngineError> {
        init().map_err(|e| EngineError::Failed(e.to_string()))?;
        let device = find_device(processor)
            .ok_or_else(|| EngineError::Failed("no such processor on this computer".into()))?;
        let model = Model::load_with(
            path,
            &ModelOptions {
                device: Some(device),
                ..Default::default()
            },
        )?;
        let session = model.session_with(&SessionOptions {
            n_threads: threads(),
            ..Default::default()
        })?;
        Ok(Self {
            session,
            model,
            processor,
        })
    }

    pub fn processor(&self) -> Processor {
        self.processor
    }

    /// Transcribes speech that already has its silence trimmed.
    pub fn run(
        &mut self,
        pcm: &[f32],
        language: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<String, EngineError> {
        if cancel.is_cancelled() {
            return Err(EngineError::Cancelled);
        }
        if self.model.supports(Feature::Cancellation) {
            let native = transcribe_cpp::CancelToken::new();
            self.session.set_cancel_token(&native);
            cancel.when_cancelled(move || native.cancel());
        }
        let options = RunOptions {
            language: language.map(str::to_owned),
            ..Default::default()
        };
        let text = match self.session.run(pcm, &options) {
            Ok(transcript) => transcript.text,
            // Cut short by the model's own limit. What it did understand is
            // worth more than an error.
            Err(
                NativeError::OutputTruncated {
                    partial: Some(partial),
                    ..
                }
                | NativeError::OutputRepetition {
                    partial: Some(partial),
                    ..
                },
            ) => partial.text,
            Err(e) => return Err(e.into()),
        };
        if cancel.is_cancelled() {
            return Err(EngineError::Cancelled);
        }
        Ok(text.trim().to_owned())
    }
}

/// Finds the speech in a recording.
pub struct Vad {
    session: VadSession,
}

impl Vad {
    /// `cache_dir` is where the bundled model is unpacked: transcribe.cpp
    /// loads models from files only.
    pub fn load(cache_dir: &Path) -> Result<Self> {
        init()?;
        let path = cache_dir.join("silero-vad-v6.2.gguf");
        let current = std::fs::metadata(&path).is_ok_and(|m| m.len() == VAD_MODEL.len() as u64);
        if !current {
            crate::paths::private_dir(cache_dir)?;
            crate::paths::write_private(&path, VAD_MODEL)?;
        }
        let model = Model::load_with(
            &path,
            &ModelOptions {
                device: find_device(Processor::Cpu),
                ..Default::default()
            },
        )?;
        Ok(Self {
            session: model.vad_session()?,
        })
    }

    pub fn speech(&mut self, pcm: &[f32]) -> Result<Vec<Span>> {
        if pcm.is_empty() {
            return Ok(Vec::new());
        }
        let found = self.session.run(pcm, &VadOptions::default())?;
        Ok(found
            .segments
            .iter()
            .map(|s| Span {
                start: (s.start_sample.max(0) as usize).min(pcm.len()),
                end: (s.end_sample.max(0) as usize).min(pcm.len()),
            })
            .filter(|s| s.end > s.start)
            .collect())
    }
}

/// Tells which language someone speaks.
pub struct Detector {
    session: LangIdSession,
}

/// Listening longer doesn't make the detector any surer.
const DETECT_SECONDS: f64 = 20.;
/// Shorter than this it's guessing.
const DETECT_LEAST: f64 = 0.5;

impl Detector {
    pub fn load(path: &Path) -> Result<Self, EngineError> {
        init().map_err(|e| EngineError::Failed(e.to_string()))?;
        let model = Model::load_with(
            path,
            &ModelOptions {
                device: find_device(Processor::Cpu),
                ..Default::default()
            },
        )?;
        Ok(Self {
            session: model.langid_session()?,
        })
    }

    /// The model's code for the most likely of `choices`.
    fn detect(
        &mut self,
        pcm: &[f32],
        choices: &[(String, String)],
    ) -> Result<Option<String>, EngineError> {
        let options = LangIdOptions {
            allowed: Some(choices.iter().map(|c| c.0.clone()).collect()),
        };
        let found = self.session.run(pcm, &options)?;
        let best = found.candidates.first().filter(|c| c.p.is_finite());
        Ok(best.and_then(|best| {
            choices
                .iter()
                .find(|c| c.0 == best.code)
                .map(|c| c.1.clone())
        }))
    }
}

/// Trims silence, settles the language, splits what the model can't take in
/// one go, and joins the text. `None` means nobody spoke.
pub fn transcribe(
    model: &mut LoadedModel,
    vad: &mut Vad,
    detector: Option<&mut Detector>,
    pcm: &[f32],
    plan: &LanguagePlan,
    max_audio_seconds: Option<f64>,
    cancel: &CancelToken,
) -> Result<Option<String>, EngineError> {
    let speech = vad
        .speech(pcm)
        .map_err(|e| EngineError::Failed(e.to_string()))?;
    let spans = segments::plan(&speech, pcm, max_audio_seconds.map(audio::samples));
    let language = match plan {
        LanguagePlan::Fixed(code) => Some(code.clone()),
        LanguagePlan::Model => None,
        LanguagePlan::Detector(choices) => {
            let spoken: Vec<f32> = speech
                .iter()
                .flat_map(|s| &pcm[s.start..s.end])
                .copied()
                .take(audio::samples(DETECT_SECONDS))
                .collect();
            let detected = match detector {
                Some(d) if spoken.len() >= audio::samples(DETECT_LEAST) => {
                    d.detect(&spoken, choices)?
                }
                _ => None,
            };
            // The first language is the one spoken most.
            detected.or_else(|| choices.first().map(|c| c.1.clone()))
        }
    };
    let mut parts = Vec::new();
    for span in spans {
        let text = model.run(&pcm[span.start..span.end], language.as_deref(), cancel)?;
        if !text.is_empty() {
            parts.push(text);
        }
    }
    let text = crate::repetition::collapse(&segments::join(&parts));
    Ok((!text.is_empty()).then_some(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn software_renderers_are_never_a_gpu() {
        assert!(is_software_renderer(
            "Vulkan1",
            "llvmpipe (LLVM 21.1.6, 256 bits)"
        ));
        assert!(!is_software_renderer("Vulkan0", "NVIDIA GeForce GTX 1080"));
        assert!(!is_software_renderer(
            "Vulkan0",
            "Intel(R) UHD Graphics 620 (KBL GT2)"
        ));
    }

    #[test]
    fn hyperthreads_count_as_one_core() {
        let cpu = |package: u32, core: u32| {
            format!("processor : 0\nphysical id : {package}\ncore id : {core}\n\n")
        };
        let info: String = [cpu(0, 0), cpu(0, 1), cpu(0, 0), cpu(0, 1)].concat();
        assert_eq!(count_cores(&info), 2);
        assert_eq!(count_cores("processor : 0\n\n"), 0);
    }
}
