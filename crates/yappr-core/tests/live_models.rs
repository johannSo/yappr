//! Models that write along, with real speech at speaking speed. Compares what
//! is left at the end with the text of the whole recording, and measures what
//! it costs. Needs installed models and WAV files with a text beside them:
//!
//!     YAPPR_TEST_MODELS=~/yappr-test-models YAPPR_TEST_SPEECH=~/speech/en \
//!         YAPPR_TEST_LANGUAGE=en YAPPR_TEST_LIVE=moonshine-streaming-tiny \
//!         cargo test --release -p yappr-core --test live_models -- --ignored --nocapture

use std::{
    collections::HashMap,
    path::PathBuf,
    time::{Duration, Instant},
};
use yappr_core::{
    audio,
    download::{MODEL_HOST, Store},
    engine::{CancelToken, LocalEngine},
    live::{Ear, Words},
    worker::{Engine, Speeds},
};

/// Hears a recording as if someone spoke it right now, or as fast as it goes.
struct Player {
    pcm: Vec<f32>,
    at: usize,
    since: Instant,
    paced: bool,
    earlier: String,
    shown: Words,
    changes: usize,
    first: Option<f64>,
    /// Settled words that changed after all.
    broken: usize,
    late: f64,
    cancel: CancelToken,
    /// Give up in the middle of a piece, after this many seconds of speech.
    abort: Option<f64>,
    aborted: std::sync::Arc<std::sync::Mutex<Option<Instant>>>,
    /// How long one piece took at most.
    longest: f64,
    /// And all of them together.
    busy: f64,
    asked: Instant,
}

impl Player {
    fn new(pcm: Vec<f32>, paced: bool) -> Self {
        Self {
            pcm,
            at: 0,
            since: Instant::now(),
            paced,
            earlier: String::new(),
            shown: Words::default(),
            changes: 0,
            first: None,
            broken: 0,
            late: 0.,
            cancel: CancelToken::new(),
            abort: None,
            aborted: Default::default(),
            longest: 0.,
            busy: 0.,
            asked: Instant::now(),
        }
    }
}

impl Ear for Player {
    fn listen(&mut self) -> Option<Vec<f32>> {
        if self.at > 0 {
            let took = self.asked.elapsed().as_secs_f64();
            self.longest = self.longest.max(took);
            self.busy += took;
        }
        let step = audio::samples(0.25);
        let end = if self.paced {
            let spoken = audio::samples(self.since.elapsed().as_secs_f64());
            self.late = self
                .late
                .max(audio::seconds(spoken.saturating_sub(self.at)));
            if spoken < self.at + step {
                let wait = audio::seconds(self.at + step - spoken);
                std::thread::sleep(Duration::from_secs_f64(wait + 0.001));
            }
            audio::samples(self.since.elapsed().as_secs_f64()).min(self.at + 8 * step)
        } else {
            self.at + step
        };
        if self.at >= self.pcm.len() {
            return None;
        }
        let piece = self.pcm[self.at..end.min(self.pcm.len())].to_vec();
        self.at += piece.len();
        if self.abort.is_some_and(|s| audio::seconds(self.at) >= s) {
            let (cancel, aborted) = (self.cancel.clone(), self.aborted.clone());
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(30));
                *aborted.lock().unwrap() = Some(Instant::now());
                cancel.cancel();
            });
        }
        self.asked = Instant::now();
        Some(piece)
    }
    fn heard(&mut self, words: Words) {
        let words = words.after(&self.earlier);
        if !words.settled.starts_with(self.shown.settled.as_str()) {
            self.broken += 1;
        }
        if std::env::var_os("YAPPR_TEST_SHOW").is_some() {
            let s = self.since.elapsed().as_secs_f64();
            println!("  {s:5.1} {:?} | {:?}", words.settled, words.open);
        }
        self.first.get_or_insert(self.since.elapsed().as_secs_f64());
        self.changes += 1;
        self.shown = words;
    }
    fn go_on(&mut self) {
        self.earlier = self.shown.all();
    }
    fn cancel(&self) -> &CancelToken {
        &self.cancel
    }
}

/// Processor seconds this process has used.
fn processor() -> f64 {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
    let fields: Vec<&str> = stat
        .rsplit(')')
        .next()
        .unwrap()
        .split_whitespace()
        .collect();
    (fields[11].parse::<f64>().unwrap() + fields[12].parse::<f64>().unwrap()) / 100.
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('-', " ")
        .split_whitespace()
        .map(|w| w.chars().filter(|c| c.is_alphanumeric()).collect())
        .filter(|w: &String| !w.is_empty())
        .collect()
}

/// How many words have to change to get from one to the other.
fn errors(said: &[String], heard: &[String]) -> usize {
    let mut row: Vec<usize> = (0..=heard.len()).collect();
    for (i, a) in said.iter().enumerate() {
        let mut before = std::mem::replace(&mut row[0], i + 1);
        for (j, b) in heard.iter().enumerate() {
            let best = (before + usize::from(a != b))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            before = std::mem::replace(&mut row[j + 1], best);
        }
    }
    row[heard.len()]
}

#[test]
#[ignore = "needs models and recordings of your own"]
fn writing_along_with_real_speech() {
    let env = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} isn't set"));
    let models = PathBuf::from(env("YAPPR_TEST_MODELS"));
    let paced = std::env::var_os("YAPPR_TEST_FAST").is_none();
    let languages = [env("YAPPR_TEST_LANGUAGE")];
    let mut clips: Vec<PathBuf> = std::fs::read_dir(env("YAPPR_TEST_SPEECH"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "wav"))
        .collect();
    clips.sort();
    assert!(!clips.is_empty());
    for model in env("YAPPR_TEST_LIVE").split(',') {
        let store = Store::new(models.clone(), MODEL_HOST);
        let speeds = Speeds::new(HashMap::new(), Box::new(|_, _, _| {}));
        let mut engine = LocalEngine::new(store, models.join("vad"), speeds);
        if std::env::var_os("YAPPR_TEST_GPU").is_none() {
            engine = engine.without_gpu();
        }
        engine.load(model).unwrap();
        // What the model makes of it when nothing was ever written along.
        let plain: Vec<String> = clips
            .iter()
            .map(|clip| {
                let pcm = audio::read_wav(clip).unwrap();
                let text = engine.transcribe(model, &pcm, &languages, &CancelToken::new());
                text.unwrap().unwrap_or_default()
            })
            .collect();
        let (mut said, mut live, mut whole) = (0, 0, 0);
        let (mut seconds, mut busy, mut live_cpu, mut whole_cpu) = (0., 0., 0., 0.);
        for (clip, plain) in clips.iter().zip(&plain) {
            let pcm = audio::read_wav(clip).unwrap();
            let truth = std::fs::read_to_string(clip.with_extension("txt")).unwrap();
            let truth = words(&truth);
            let length = audio::seconds(pcm.len());
            let begun = processor();
            let mut player = Player::new(pcm.clone(), paced);
            engine.follow(model, &languages, &mut player).unwrap();
            let followed = processor();
            let since = Instant::now();
            let text = engine
                .transcribe(model, &pcm, &languages, &CancelToken::new())
                .unwrap()
                .unwrap_or_default();
            let took = since.elapsed().as_secs_f64();
            assert_eq!(&text, plain, "live text changed the finished one");
            let finished = processor();

            // Stopped in the middle of its work, the model still does the same.
            let mut stopped = Player::new(pcm.clone(), false);
            stopped.abort = Some(length / 2.);
            let aborted = stopped.aborted.clone();
            engine.follow(model, &languages, &mut stopped).unwrap();
            let left = aborted
                .lock()
                .unwrap()
                .map_or(0., |t| t.elapsed().as_secs_f64());
            let again = engine
                .transcribe(model, &pcm, &languages, &CancelToken::new())
                .unwrap()
                .unwrap_or_default();
            assert_eq!(again, text, "a stream left something behind");

            let shown = player.shown.all();
            let wrong = (
                errors(&truth, &words(&shown)),
                errors(&truth, &words(&text)),
            );
            println!(
                "{} {length:.1} s: first words after {:.1} s, {} changes, {} broken, at most {:.1} s late, \
                 longest piece {:.2} s; live {} and whole {} of {} words wrong; {:.0} % processor; \
                 whole took {took:.2} s; stopping took {left:.3} s",
                clip.file_stem().unwrap().to_string_lossy(),
                player.first.unwrap_or(f64::NAN),
                player.changes,
                player.broken,
                player.late,
                player.longest,
                wrong.0,
                wrong.1,
                truth.len(),
                (followed - begun) / length * 100.,
            );
            if std::env::var_os("YAPPR_TEST_SHOW").is_some() {
                println!("  live:  {shown}\n  whole: {text}");
            }
            said += truth.len();
            live += wrong.0;
            whole += wrong.1;
            seconds += length;
            busy += player.busy;
            live_cpu += followed - begun;
            whole_cpu += finished - followed;
        }
        let percent = |n: usize| n as f64 / said as f64 * 100.;
        println!(
            "== {model}: {seconds:.0} s of speech; wrong words: live {:.1} %, whole {:.1} %; \
             engine busy with live text {:.0} % of the time; \
             processor seconds per second of speech: live {:.2}, whole {:.2}\n",
            percent(live),
            percent(whole),
            busy / seconds * 100.,
            live_cpu / seconds,
            whole_cpu / seconds,
        );
    }
}
