//! Runs the models in the store: picks the processor, falls back to the CPU,
//! and measures.

use super::{
    CancelToken, Detector, EngineError, LoadedModel, Processor, Vad, gpu, live::first_words,
    transcribe,
};
use crate::{
    audio,
    catalog::{LanguagePlan, Model, catalog},
    download::Store,
    live::Ear,
    worker::{Engine, Speeds},
};
use std::{
    collections::HashSet,
    path::PathBuf,
    time::{Duration, Instant},
};

/// Clearly spoken and free to use: President Kennedy, 1961.
static SAMPLE: &[u8] = include_bytes!("../../../../assets/speech/jfk.wav");

/// A model that needs longer than this for the sample is slow enough.
const LONGEST_MEASUREMENT: Duration = Duration::from_secs(30);

pub struct LocalEngine {
    store: Store,
    cache: PathBuf,
    speeds: Speeds,
    vad: Option<Vad>,
    detector: Option<Detector>,
    loaded: Option<(String, LoadedModel)>,
    /// Models that failed on the graphics card since the app started.
    not_on_gpu: HashSet<String>,
    /// Another engine got stuck, and that is the graphics driver's doing.
    never_on_gpu: bool,
}

impl LocalEngine {
    pub fn new(store: Store, cache: PathBuf, speeds: Speeds) -> Self {
        Self {
            store,
            cache,
            speeds,
            vad: None,
            detector: None,
            loaded: None,
            not_on_gpu: HashSet::new(),
            never_on_gpu: false,
        }
    }

    pub fn without_gpu(mut self) -> Self {
        self.never_on_gpu = true;
        self
    }

    fn may_use_gpu(&self, model: &Model) -> bool {
        !self.never_on_gpu && !self.not_on_gpu.contains(&model.id) && gpu().is_some()
    }

    fn find(&self, id: &str) -> Result<&'static Model, EngineError> {
        catalog()
            .get(id)
            .filter(|m| self.store.is_installed(m))
            .ok_or_else(|| EngineError::BadModel("it isn't installed".into()))
    }

    /// Starting on a card without room can take the whole driver down, so
    /// look first. Other apps use graphics memory too.
    fn fits_gpu(&self, model: &Model) -> bool {
        let needed = self.store.file(model).size / 4 * 5 + (300 << 20);
        gpu().is_some_and(|g| !g.separate || g.free == 0 || g.free >= needed)
    }

    fn choose(&self, model: &Model) -> Processor {
        if !self.may_use_gpu(model) || !self.fits_gpu(model) {
            return Processor::Cpu;
        }
        match (
            self.speeds.get(&model.id, Processor::Gpu),
            self.speeds.get(&model.id, Processor::Cpu),
        ) {
            (Some(gpu), Some(cpu)) if cpu > gpu => Processor::Cpu,
            _ => Processor::Gpu,
        }
    }

    fn load_model(&mut self, model: &'static Model) -> Result<(), EngineError> {
        if self.loaded.as_ref().is_some_and(|(id, _)| *id == model.id) {
            return Ok(());
        }
        // Never two at once: the old one goes first.
        self.loaded = None;
        let path = self.store.path(model);
        let started = Instant::now();
        let loaded = match self.choose(model) {
            Processor::Cpu => LoadedModel::load_on(&path, Processor::Cpu)?,
            Processor::Gpu => LoadedModel::load_on(&path, Processor::Gpu).or_else(|e| {
                log::warn!(
                    "{} can't use the graphics card ({e}); using the CPU",
                    model.id
                );
                self.not_on_gpu.insert(model.id.clone());
                LoadedModel::load_on(&path, Processor::Cpu)
            })?,
        };
        log::info!(
            "loaded {} on the {:?} in {:.1} s",
            model.id,
            loaded.processor(),
            started.elapsed().as_secs_f64()
        );
        self.loaded = Some((model.id.clone(), loaded));
        Ok(())
    }

    fn load_vad(&mut self) -> Result<(), EngineError> {
        if self.vad.is_none() {
            let vad = Vad::load(&self.cache).map_err(|e| EngineError::Failed(format!("{e:#}")))?;
            self.vad = Some(vad);
        }
        Ok(())
    }

    fn run(
        &mut self,
        model: &'static Model,
        pcm: &[f32],
        plan: &LanguagePlan,
        cancel: &CancelToken,
    ) -> Result<Option<String>, EngineError> {
        self.load_vad()?;
        if matches!(plan, LanguagePlan::Detector(_)) && self.detector.is_none() {
            let detector = catalog().detector();
            if self.store.is_installed(detector) {
                match Detector::load(&self.store.path(detector)) {
                    Ok(d) => self.detector = Some(d),
                    Err(e) => log::warn!("the language detector can't be used: {e}"),
                }
            }
        }
        let (Some(vad), Some((_, loaded))) = (&mut self.vad, &mut self.loaded) else {
            return Err(EngineError::Failed("nothing is loaded".into()));
        };
        let limit = model.max_audio_seconds;
        transcribe(
            loaded,
            vad,
            self.detector.as_mut(),
            pcm,
            plan,
            limit,
            cancel,
        )
    }

    fn processor(&self) -> Option<Processor> {
        self.loaded.as_ref().map(|(_, m)| m.processor())
    }
}

impl Engine for LocalEngine {
    fn load(&mut self, model: &str) -> Result<(), EngineError> {
        let model = self.find(model)?;
        self.load_model(model)
    }

    fn transcribe(
        &mut self,
        model: &str,
        pcm: &[f32],
        languages: &[String],
        cancel: &CancelToken,
    ) -> Result<Option<String>, EngineError> {
        let model = self.find(model)?;
        let plan = model.plan(languages);
        self.load_model(model)?;
        let started = Instant::now();
        let mut result = self.run(model, pcm, &plan, cancel);
        if self.processor() == Some(Processor::Gpu)
            && let Err(e @ (EngineError::OutOfMemory | EngineError::Failed(_))) = &result
        {
            log::warn!(
                "{} failed on the graphics card ({e}); using the CPU",
                model.id
            );
            self.not_on_gpu.insert(model.id.clone());
            self.loaded = None;
            self.load_model(model)?;
            result = self.run(model, pcm, &plan, cancel);
        }
        match &result {
            Ok(_) => log::info!(
                "transcribed {:.1} s of audio in {:.2} s",
                audio::seconds(pcm.len()),
                started.elapsed().as_secs_f64()
            ),
            // The model is fine, and whoever is next wants it right away.
            Err(EngineError::Cancelled) => {}
            // A model that failed may be in an odd state.
            Err(_) => self.loaded = None,
        }
        result
    }

    fn follow(
        &mut self,
        model: &str,
        languages: &[String],
        ear: &mut dyn Ear,
    ) -> Result<(), EngineError> {
        let model = self.find(model)?;
        if !model.capabilities.streaming {
            return Ok(());
        }
        let language = match model.plan(languages) {
            LanguagePlan::Fixed(code) => Some(code),
            LanguagePlan::Model => None,
            // None of the models that can do this needs the detector.
            LanguagePlan::Detector(_) => return Ok(()),
        };
        self.load_model(model)?;
        self.load_vad()?;
        let (Some(vad), Some((_, loaded))) = (&mut self.vad, &mut self.loaded) else {
            return Err(EngineError::Failed("nothing is loaded".into()));
        };
        let Some(first) = first_words(vad, ear)? else {
            return Ok(());
        };
        let limited = model.max_audio_seconds.is_some();
        match loaded.follow(first, language.as_deref(), limited, ear) {
            // The usual end. The model is fine and needed right away.
            Err(EngineError::Cancelled) => Ok(()),
            Err(e) => {
                self.loaded = None;
                Err(e)
            }
            Ok(()) => Ok(()),
        }
    }

    fn unload(&mut self) {
        self.loaded = None;
        self.detector = None;
        self.vad = None;
    }

    fn measure(&mut self, model: &str, cancel: &CancelToken) -> Result<(), EngineError> {
        let model = self.find(model)?;
        let mut processors = vec![Processor::Cpu];
        if self.may_use_gpu(model) {
            processors.push(Processor::Gpu);
        }
        let once = audio::parse_wav(SAMPLE).map_err(|e| EngineError::Failed(e.to_string()))?;
        // About as long as a normal dictation.
        let sample = [once.clone(), once].concat();
        let plan = model.plan(&["en".to_owned()]);
        for processor in processors {
            if self.speeds.get(&model.id, processor).is_some() {
                continue;
            }
            self.loaded = None;
            if processor == Processor::Gpu && !self.fits_gpu(model) {
                continue;
            }
            let loaded = match LoadedModel::load_on(&self.store.path(model), processor) {
                Ok(loaded) => loaded,
                Err(e) if processor == Processor::Gpu => {
                    log::warn!("{} can't use the graphics card: {e}", model.id);
                    self.not_on_gpu.insert(model.id.clone());
                    continue;
                }
                Err(e) => return Err(e),
            };
            self.loaded = Some((model.id.clone(), loaded));
            let limit = CancelToken::new();
            let (watched, outer) = (limit.clone(), cancel.clone());
            let (finished, wait) = std::sync::mpsc::channel::<()>();
            let watchdog = std::thread::spawn(move || {
                let started = Instant::now();
                let tick = Duration::from_millis(50);
                while wait.recv_timeout(tick) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                    if outer.is_cancelled() || started.elapsed() > LONGEST_MEASUREMENT {
                        watched.cancel();
                        return;
                    }
                }
            });
            let started = Instant::now();
            let result = self.run(model, &sample, &plan, &limit);
            let taken = started.elapsed().as_secs_f64();
            drop(finished);
            let _ = watchdog.join();
            if cancel.is_cancelled() {
                self.loaded = None;
                return Err(EngineError::Cancelled);
            }
            match result {
                Ok(_) => {
                    self.speeds
                        .set(&model.id, processor, audio::seconds(sample.len()) / taken)
                }
                // Too slow to wait for. It's at least this slow.
                Err(EngineError::Cancelled) => {
                    self.speeds.set(
                        &model.id,
                        processor,
                        audio::seconds(sample.len()) / taken / 2.,
                    );
                }
                Err(e) => {
                    log::warn!("{} failed on the {processor:?}: {e}", model.id);
                    if processor == Processor::Gpu {
                        self.not_on_gpu.insert(model.id.clone());
                    }
                }
            }
        }
        // The next dictation loads it on the better one.
        self.loaded = None;
        Ok(())
    }
}
