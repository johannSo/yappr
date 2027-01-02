//! The one place on this computer where transcribing happens. Dictations made
//! here and those of paired computers wait in the same line.

mod live;

pub use live::{Follow, Tell};

use crate::{
    engine::{CancelToken, EngineError, Processor},
    live::Ear,
};
use std::{
    collections::{HashMap, VecDeque},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

pub use yappr_link::request::{Answer, Problem, Request, Transcriber};

/// Turns speech into text. The real one is
/// [`LocalEngine`](crate::engine::LocalEngine).
pub trait Engine: Send {
    fn load(&mut self, model: &str) -> Result<(), EngineError>;
    /// `None` means nobody spoke.
    fn transcribe(
        &mut self,
        model: &str,
        pcm: &[f32],
        languages: &[String],
        cancel: &CancelToken,
    ) -> Result<Option<String>, EngineError>;
    /// Writes along for as long as `ear` has more speech. Returns right away
    /// if `model` can't do that.
    fn follow(
        &mut self,
        model: &str,
        languages: &[String],
        ear: &mut dyn Ear,
    ) -> Result<(), EngineError> {
        let _ = (model, languages, ear);
        Ok(())
    }
    fn unload(&mut self);
    /// Finds out how fast `model` is here, unless that is known.
    fn measure(&mut self, model: &str, cancel: &CancelToken) -> Result<(), EngineError>;
}

/// Makes the engine, and another one if the first gets stuck. The question is
/// how many got stuck already.
pub type Engines = Box<dyn FnMut(usize) -> Box<dyn Engine> + Send>;

impl From<EngineError> for Problem {
    fn from(e: EngineError) -> Self {
        match e {
            EngineError::Cancelled => Self::Cancelled,
            EngineError::OutOfMemory => Self::OutOfMemory,
            EngineError::BadModel(_) | EngineError::Failed(_) => Self::Failed,
        }
    }
}

pub struct Job {
    pub pcm: Arc<Vec<f32>>,
    pub languages: Vec<String>,
    /// Part of an audio file. Every dictation goes first, even if this has
    /// already begun.
    pub can_wait: bool,
    pub cancel: CancelToken,
    pub answer: Box<dyn FnOnce(Answer) + Send>,
}

/// Seconds of speech handled per second, by model and processor.
#[derive(Clone, Default)]
pub struct Speeds(Arc<Mutex<SpeedTable>>);

type OnMeasured = Box<dyn Fn(&str, Processor, f64) + Send>;

#[derive(Default)]
struct SpeedTable {
    known: HashMap<(String, Processor), f64>,
    changed: Option<OnMeasured>,
}

impl Speeds {
    fn lock(&self) -> MutexGuard<'_, SpeedTable> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// What was measured earlier, and what to do with new measurements.
    pub fn new(known: HashMap<(String, Processor), f64>, changed: OnMeasured) -> Self {
        Self(Arc::new(Mutex::new(SpeedTable {
            known,
            changed: Some(changed),
        })))
    }
    pub fn get(&self, model: &str, processor: Processor) -> Option<f64> {
        self.lock()
            .known
            .get(&(model.to_owned(), processor))
            .copied()
    }
    pub fn set(&self, model: &str, processor: Processor, realtime: f64) {
        let mut table = self.lock();
        table.known.insert((model.to_owned(), processor), realtime);
        if let Some(changed) = &table.changed {
            changed(model, processor, realtime);
        }
    }
    /// The better processor's speed for each model.
    pub fn best(&self) -> HashMap<String, f64> {
        let mut best = HashMap::new();
        for ((model, _), speed) in &self.lock().known {
            let entry = best.entry(model.clone()).or_insert(*speed);
            *entry = speed.max(*entry);
        }
        best
    }
}

/// Waiting dictations, at most. More would mean minutes of delay.
pub const LONGEST_QUEUE: usize = 16;
/// Of these, places that only this computer's own dictations get.
const RESERVED: usize = 4;

/// An engine that needs longer than this, and than the recording's length
/// `TIMES_LONGER`, won't come back. Both are far beyond what the slowest
/// computer needs, because giving up on one that still works would be worse.
const PATIENCE: Duration = Duration::from_secs(180);
const TIMES_LONGER: u32 = 20;
/// Loading and measuring count as a recording of this length. They can read a
/// large model from a slow disk twice.
const LOADING: Duration = Duration::from_secs(10);

type OnAnswer = Box<dyn FnOnce(Answer) + Send>;

/// What the engine is doing right now.
struct Running {
    /// It's stuck if it is still doing it then.
    until: Instant,
    /// For a dictation.
    waiting: Option<(OnAnswer, CancelToken)>,
}

#[derive(Default)]
struct State {
    jobs: VecDeque<Job>,
    /// Those that can wait.
    later: VecDeque<Job>,
    /// The model to use for everything.
    model: Option<String>,
    prepare: bool,
    measure: VecDeque<String>,
    unload: bool,
    /// How long the model stays in memory unused.
    idle: Duration,
    quit: bool,
    running: Option<Running>,
    /// Running right now, if it can be put off.
    measuring: Option<CancelToken>,
    /// The same for a job that can wait.
    putting_off: Option<CancelToken>,
    /// How many engines got stuck. The thread of an earlier one has nothing
    /// more to say, should it ever come back.
    stuck: usize,
    patience: Duration,
    /// Live text that waits for the engine, and live text it works on.
    following: Option<live::Following>,
    feeding: Option<live::Feeding>,
    /// How often in a row live text didn't work out with a model.
    unfit: HashMap<String, u32>,
    too_long: Duration,
    stopping: Duration,
}

impl State {
    fn begin(&mut self, length: Duration, waiting: Option<(OnAnswer, CancelToken)>) {
        let until = Instant::now() + self.patience + length * TIMES_LONGER;
        self.running = Some(Running { until, waiting });
    }

    /// The engine does this next.
    fn take_on(&mut self, job: Job) -> Speech {
        let length = Duration::from_secs_f64(crate::audio::seconds(job.pcm.len()));
        self.begin(length, Some((job.answer, job.cancel.clone())));
        let cancel = if job.can_wait {
            let put_off = CancelToken::new();
            let stop = put_off.clone();
            job.cancel.when_cancelled(move || stop.cancel());
            self.putting_off = Some(put_off.clone());
            put_off
        } else {
            job.cancel
        };
        Speech {
            pcm: job.pcm,
            languages: job.languages,
            can_wait: job.can_wait,
            cancel,
        }
    }

    /// Someone is speaking or wants their text. A file goes on after that.
    fn put_off_file(&self) {
        if let Some(file) = &self.putting_off {
            file.cancel();
        }
    }
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Clone)]
pub struct Worker(Arc<Shared>);

impl Worker {
    /// `idle` is how long the model stays in memory unused.
    pub fn start(mut engines: Engines, model: Option<String>, idle: Duration) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                model,
                idle,
                patience: PATIENCE,
                too_long: live::TOO_LONG,
                stopping: live::STOPPING,
                ..Default::default()
            }),
            wake: Condvar::new(),
        });
        work(shared.clone(), engines(0), 0);
        let watched = shared.clone();
        std::thread::Builder::new()
            .name("watch the engine".into())
            .spawn(move || watch(&watched, engines))
            .expect("a thread can be started");
        Self(shared)
    }

    fn change(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.0.lock());
        self.0.wake.notify_all();
    }

    /// Puts a dictation at the end of the line.
    pub fn submit(&self, job: Job) {
        self.queue(job, LONGEST_QUEUE);
    }

    /// The same for a paired computer.
    pub fn submit_for_others(&self, job: Job) {
        self.queue(job, LONGEST_QUEUE - RESERVED);
    }

    fn queue(&self, job: Job, most: usize) {
        let mut state = self.0.lock();
        // Files are never in the way of a dictation, not even in this line.
        let before = state.jobs.len() + if job.can_wait { state.later.len() } else { 0 };
        let problem = if state.model.is_none() {
            Problem::NoModel
        } else if before >= most {
            Problem::Busy
        } else {
            if let Some(measuring) = &state.measuring {
                measuring.cancel();
            }
            if job.can_wait {
                state.later.push_back(job);
            } else {
                state.put_off_file();
                state.interrupt_live();
                state.jobs.push_back(job);
            }
            drop(state);
            self.0.wake.notify_all();
            return;
        };
        drop(state);
        (job.answer)(Err(problem));
    }

    /// Loads the model, because a dictation is on its way.
    pub fn prepare(&self) {
        self.change(|s| {
            s.prepare = true;
            if let Some(measuring) = &s.measuring {
                measuring.cancel();
            }
        });
    }

    pub fn use_model(&self, model: Option<String>) {
        let mut left = VecDeque::new();
        let mut live = None;
        self.change(|s| {
            if s.model != model {
                s.model = model;
                s.unload = true;
                live = s.end_live();
            }
            if s.model.is_none() {
                left = std::mem::take(&mut s.jobs);
                left.append(&mut s.later);
            }
        });
        if let Some(tell) = live {
            tell(None);
        }
        // Nobody would ever come for them.
        for job in left {
            (job.answer)(Err(Problem::NoModel));
        }
    }

    /// From now on, an unused model stays in memory for this long.
    pub fn unload_after(&self, idle: Duration) {
        self.change(|s| s.idle = idle);
    }

    /// Measures `model` as soon as nobody is waiting for text.
    pub fn measure(&self, model: String) {
        self.change(|s| s.measure.push_back(model));
    }

    /// Frees the model's file and memory before it is deleted.
    pub fn release(&self) {
        let mut live = None;
        self.change(|s| {
            s.unload = true;
            live = s.end_live();
        });
        if let Some(tell) = live {
            tell(None);
        }
    }

    /// Whether anything is being transcribed or waits for it.
    pub fn is_busy(&self) -> bool {
        let state = self.0.lock();
        let working = state.running.as_ref().is_some_and(|r| r.waiting.is_some());
        working || !state.jobs.is_empty() || !state.later.is_empty()
    }

    pub fn quit(&self) {
        self.change(|s| {
            s.quit = true;
            s.interrupt_live();
        });
    }
}

impl Transcriber for Worker {
    fn transcribe(&self, request: Request) {
        self.prepare();
        let worker = self.clone();
        request.recording.when_finished(move |pcm| {
            worker.submit(Job {
                pcm,
                languages: request.languages,
                can_wait: request.can_wait,
                cancel: request.cancel,
                answer: request.answer,
            });
        });
    }
}

/// What the engine needs for one dictation. Its answer stays with [`Running`].
struct Speech {
    pcm: Arc<Vec<f32>>,
    languages: Vec<String>,
    can_wait: bool,
    /// Of its own if it can be put off.
    cancel: CancelToken,
}

enum Task {
    Job(Speech, String),
    Load(String),
    Follow(Box<live::Following>, String, CancelToken),
    Measure(String, CancelToken),
    Unload,
    Quit,
}

fn next(shared: &Shared, number: usize, loaded: bool) -> Task {
    let mut state = shared.lock();
    if state.stuck != number {
        return Task::Quit;
    }
    state.running = None;
    state.measuring = None;
    state.putting_off = None;
    let since = Instant::now();
    let task = loop {
        if state.quit {
            return Task::Quit;
        }
        if std::mem::take(&mut state.unload) {
            break Task::Unload;
        }
        if let Some(model) = state.model.clone() {
            if let Some(job) = state.jobs.pop_front() {
                state.prepare = false;
                break Task::Job(state.take_on(job), model);
            }
            if std::mem::take(&mut state.prepare) {
                break Task::Load(model);
            }
            if let Some(following) = state.following.take() {
                match following.may_begin(&state, &model) {
                    Ok(()) => {
                        let feeding = following.feeding(&model);
                        let pause = feeding.pause.clone();
                        state.feeding = Some(feeding);
                        break Task::Follow(Box::new(following), model, pause);
                    }
                    Err(None) => {}
                    Err(Some(tell)) => {
                        drop(state);
                        tell(None);
                        state = shared.lock();
                    }
                }
                continue;
            }
            if let Some(job) = state.later.pop_front() {
                break Task::Job(state.take_on(job), model);
            }
        }
        if let Some(model) = state.measure.pop_front() {
            let cancel = CancelToken::new();
            state.measuring = Some(cancel.clone());
            break Task::Measure(model, cancel);
        }
        state = if loaded {
            let left = state.idle.saturating_sub(since.elapsed());
            if left.is_zero() {
                break Task::Unload;
            }
            shared
                .wake
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0
        } else {
            shared
                .wake
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner)
        };
    };
    if state.running.is_none() {
        state.begin(LOADING, None);
    }
    drop(state);
    // Whoever watches has to know until when.
    shared.wake.notify_all();
    task
}

/// Waits for an engine that is stuck, for example in a graphics driver. It
/// can't be stopped, only left alone, so another one takes its place.
fn watch(shared: &Arc<Shared>, mut engines: Engines) {
    let mut state = shared.lock();
    while !state.quit {
        let late = state.feeding.as_ref().and_then(|f| f.until);
        if late.is_some_and(|t| t <= Instant::now()) {
            let tell = state.give_up_live();
            drop(state);
            log::info!("live text takes too long here");
            if let Some(tell) = tell {
                tell(None);
            }
            state = shared.lock();
            continue;
        }
        let until = state.running.as_ref().map(|r| r.until);
        let until = until.into_iter().chain(late).min();
        let left = until.map(|t| t.saturating_duration_since(Instant::now()));
        state = match left {
            None => shared
                .wake
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner),
            Some(left) if !left.is_zero() => {
                shared
                    .wake
                    .wait_timeout(state, left)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0
            }
            Some(_) => {
                state.stuck += 1;
                let number = state.stuck;
                let running = state.running.take();
                state.measuring = None;
                state.putting_off = None;
                let live = state.stuck_live();
                drop(state);
                log::error!("the engine is stuck; starting another one");
                work(shared.clone(), engines(number), number);
                if let Some(tell) = live {
                    tell(None);
                }
                if let Some((answer, cancel)) = running.and_then(|r| r.waiting) {
                    cancel.cancel();
                    answer(Err(Problem::Failed));
                }
                shared.lock()
            }
        };
    }
}

fn work(shared: Arc<Shared>, engine: Box<dyn Engine>, number: usize) {
    std::thread::Builder::new()
        .name("transcribe".into())
        .spawn(move || run(&shared, engine, number))
        .expect("a thread can be started");
}

/// A crash is only an error. Otherwise it would end the thread, and everyone
/// would wait forever.
fn guarded<T>(
    engine: &mut Box<dyn Engine>,
    f: impl FnOnce(&mut dyn Engine) -> Result<T, EngineError>,
) -> Result<T, EngineError> {
    catch_unwind(AssertUnwindSafe(|| f(engine.as_mut()))).unwrap_or_else(|_| {
        // Whatever it had loaded may be in an odd state.
        let _ = catch_unwind(AssertUnwindSafe(|| engine.unload()));
        Err(EngineError::Failed("it crashed".into()))
    })
}

fn run(shared: &Shared, mut engine: Box<dyn Engine>, number: usize) {
    let mut loaded = false;
    loop {
        match next(shared, number, loaded) {
            Task::Job(job, model) => {
                let answer = if job.cancel.is_cancelled() {
                    Err(Problem::Cancelled)
                } else {
                    guarded(&mut engine, |e| {
                        e.transcribe(&model, &job.pcm, &job.languages, &job.cancel)
                    })
                    .map_err(|e| {
                        if !matches!(e, EngineError::Cancelled) {
                            log::error!("transcribing failed: {e}");
                        }
                        e.into()
                    })
                };
                loaded = true;
                let mut state = shared.lock();
                if state.stuck != number {
                    // It was given up, and someone else has the word now.
                    return;
                }
                let running = state.running.as_mut();
                let Some((tell, cancel)) = running.and_then(|r| r.waiting.take()) else {
                    continue;
                };
                let stopped = answer == Err(Problem::Cancelled);
                let put_off = job.can_wait && stopped && !cancel.is_cancelled();
                if put_off && state.model.is_some() {
                    // Someone dictates. It gets another try right after that.
                    state.later.push_front(Job {
                        pcm: job.pcm,
                        languages: job.languages,
                        can_wait: true,
                        cancel,
                        answer: tell,
                    });
                    continue;
                }
                drop(state);
                // Without a model nobody would ever come for it.
                tell(if put_off {
                    Err(Problem::NoModel)
                } else {
                    answer
                });
            }
            Task::Load(model) => match guarded(&mut engine, |e| e.load(&model)) {
                Ok(()) => loaded = true,
                // The dictation itself will report it.
                Err(e) => log::warn!("{model} can't be loaded: {e}"),
            },
            Task::Follow(following, model, pause) => {
                loaded = true;
                log::debug!("live text begins");
                let languages = following.languages();
                let mut reader =
                    live::Reader::new(shared, number, model.clone(), pause, *following);
                let result = guarded(&mut engine, |e| e.follow(&model, &languages, &mut reader));
                reader.end(result);
            }
            Task::Measure(model, cancel) => {
                loaded = true;
                match guarded(&mut engine, |e| e.measure(&model, &cancel)) {
                    // Someone started dictating. Later, then.
                    Err(EngineError::Cancelled) => shared.lock().measure.push_back(model),
                    Err(e) => log::warn!("{model} can't be measured: {e}"),
                    Ok(()) => {}
                }
            }
            Task::Unload => {
                let unloaded = guarded(&mut engine, |e| {
                    e.unload();
                    Ok(())
                });
                if let Err(e) = unloaded {
                    log::warn!("the model can't be unloaded: {e}");
                }
                loaded = false;
            }
            Task::Quit => return,
        }
    }
}

/// Engines that don't need a model, for tests of everything around them.
pub mod fake {
    use super::*;
    use crate::live::Words;

    /// Answers with a fixed text, after a while.
    #[derive(Clone)]
    pub struct Fixed {
        pub text: String,
        pub takes: Duration,
        pub log: Arc<Mutex<Vec<String>>>,
    }

    /// The same engine every time.
    pub fn always(engine: impl Engine + Clone + 'static) -> Engines {
        Box::new(move |_| Box::new(engine.clone()))
    }

    impl Fixed {
        pub fn new(text: &str, takes: Duration) -> Self {
            Self {
                text: text.to_owned(),
                takes,
                log: Arc::default(),
            }
        }
        fn note(&self, what: String) {
            self.log
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(what);
        }
    }

    fn wait(takes: Duration, cancel: &CancelToken) -> Result<(), EngineError> {
        let started = Instant::now();
        while started.elapsed() < takes {
            if cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(5).min(takes));
        }
        Ok(())
    }

    impl Engine for Fixed {
        fn load(&mut self, model: &str) -> Result<(), EngineError> {
            self.note(format!("load {model}"));
            Ok(())
        }
        fn transcribe(
            &mut self,
            model: &str,
            pcm: &[f32],
            _: &[String],
            cancel: &CancelToken,
        ) -> Result<Option<String>, EngineError> {
            self.note(format!("transcribe {model}"));
            wait(self.takes, cancel)?;
            if self.text == "fail" {
                return Err(EngineError::Failed("as asked".into()));
            }
            let silent = pcm.iter().all(|s| s.abs() < 0.001);
            Ok((!silent).then(|| self.text.clone()))
        }
        fn follow(
            &mut self,
            model: &str,
            _: &[String],
            ear: &mut dyn Ear,
        ) -> Result<(), EngineError> {
            self.note(format!("follow {model}"));
            let mut heard = 0;
            while let Some(pcm) = ear.listen() {
                heard += pcm.len();
                // About as fast as people speak.
                let words = (crate::audio::seconds(heard) * 2.5) as usize;
                let so_far = |words| {
                    let words = self.text.split(' ').take(words);
                    words.collect::<Vec<_>>().join(" ")
                };
                let settled = so_far(words.saturating_sub(2));
                ear.heard(Words::new(&settled, &so_far(words)));
            }
            Ok(())
        }
        fn unload(&mut self) {
            self.note("unload".into());
        }
        fn measure(&mut self, model: &str, cancel: &CancelToken) -> Result<(), EngineError> {
            self.note(format!("measure {model}"));
            wait(self.takes, cancel)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recording::Recording;
    use std::sync::mpsc;

    type Log = Arc<Mutex<Vec<String>>>;

    fn start(text: &str, takes: u64, model: Option<&str>, idle: u64) -> (Worker, Log) {
        let engine = fake::Fixed::new(text, Duration::from_millis(takes));
        let log = engine.log.clone();
        let idle = Duration::from_millis(idle);
        (
            Worker::start(fake::always(engine), model.map(str::to_owned), idle),
            log,
        )
    }

    fn job(tx: &mpsc::Sender<(u32, Answer)>, n: u32) -> (Job, CancelToken) {
        let (tx, cancel) = (tx.clone(), CancelToken::new());
        let job = Job {
            pcm: Arc::new(vec![0.1; 1600]),
            languages: vec!["en".into()],
            can_wait: false,
            cancel: cancel.clone(),
            answer: Box::new(move |a| tx.send((n, a)).unwrap()),
        };
        (job, cancel)
    }

    fn wait_for(log: &Log, line: &str) {
        let started = Instant::now();
        while !log.lock().unwrap().iter().any(|l| l == line) {
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "{line}: {log:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn dictations_are_answered_in_order() {
        let (worker, _) = start("hi", 5, Some("m"), 60_000);
        let (tx, rx) = mpsc::channel();
        for n in 0..5 {
            worker.submit(job(&tx, n).0);
        }
        assert!(worker.is_busy());
        let answers: Vec<_> = rx.iter().take(5).collect();
        assert_eq!(
            answers,
            (0..5)
                .map(|n| (n, Ok(Some("hi".into()))))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_cancelled_one_does_not_hold_up_the_rest() {
        let (worker, log) = start("hi", 5_000, Some("m"), 60_000);
        let (tx, rx) = mpsc::channel();
        let (first, cancel_first) = job(&tx, 0);
        let (second, cancel_second) = job(&tx, 1);
        worker.submit(first);
        worker.submit(second);
        wait_for(&log, "transcribe m");
        cancel_second.cancel();
        cancel_first.cancel();
        assert_eq!(rx.recv().unwrap(), (0, Err(Problem::Cancelled)));
        assert_eq!(rx.recv().unwrap(), (1, Err(Problem::Cancelled)));
        assert_eq!(log.lock().unwrap().len(), 1);
    }

    #[test]
    fn without_a_model_or_with_a_full_queue_it_answers_at_once() {
        let (tx, rx) = mpsc::channel();
        start("hi", 0, None, 1).0.submit(job(&tx, 0).0);
        assert_eq!(rx.recv().unwrap().1, Err(Problem::NoModel));
        let (worker, log) = start("hi", 5_000, Some("m"), 60_000);
        worker.submit(job(&tx, 0).0);
        wait_for(&log, "transcribe m");
        for n in 0..=LONGEST_QUEUE as u32 {
            worker.submit(job(&tx, n).0);
        }
        assert_eq!(
            rx.recv().unwrap(),
            (LONGEST_QUEUE as u32, Err(Problem::Busy))
        );
    }

    #[test]
    fn an_unused_model_is_unloaded_and_a_new_choice_replaces_it() {
        let (worker, log) = start("hi", 0, Some("m"), 50);
        worker.prepare();
        wait_for(&log, "unload");
        worker.use_model(Some("n".into()));
        worker.prepare();
        wait_for(&log, "load n");
    }

    #[test]
    fn a_shorter_time_in_memory_counts_at_once() {
        let (worker, log) = start("hi", 0, Some("m"), 60_000);
        worker.prepare();
        wait_for(&log, "load m");
        worker.unload_after(Duration::from_millis(20));
        wait_for(&log, "unload");
    }

    #[test]
    fn a_stuck_engine_is_replaced_and_nobody_waits_forever() {
        /// Only the first one gets stuck.
        #[derive(Clone)]
        struct Stuck(mpsc::Sender<()>, usize);
        impl Engine for Stuck {
            fn load(&mut self, _: &str) -> Result<(), EngineError> {
                Ok(())
            }
            fn transcribe(
                &mut self,
                _: &str,
                _: &[f32],
                _: &[String],
                cancel: &CancelToken,
            ) -> Result<Option<String>, EngineError> {
                if self.1 == 0 {
                    while !cancel.is_cancelled() {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    // It comes back after all, much too late.
                    std::thread::sleep(Duration::from_millis(100));
                    self.0.send(()).unwrap();
                }
                Ok(Some(format!("from {}", self.1)))
            }
            fn unload(&mut self) {}
            fn measure(&mut self, _: &str, _: &CancelToken) -> Result<(), EngineError> {
                Ok(())
            }
        }
        let (back, came_back) = mpsc::channel();
        let worker = Worker::start(
            Box::new(move |n| Box::new(Stuck(back.clone(), n))),
            Some("m".into()),
            Duration::from_secs(60),
        );
        worker.change(|s| s.patience = Duration::ZERO);
        let (tx, rx) = mpsc::channel();
        let soon = Duration::from_secs(10);
        worker.submit(job(&tx, 0).0);
        worker.submit(job(&tx, 1).0);
        // A tenth of a second of sound, so two seconds.
        assert_eq!(rx.recv_timeout(soon).unwrap(), (0, Err(Problem::Failed)));
        let second = rx.recv_timeout(soon).unwrap();
        assert_eq!(second, (1, Ok(Some("from 1".into()))));
        came_back.recv_timeout(soon).unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        assert!(!worker.is_busy());
    }

    #[test]
    fn without_a_model_any_more_nobody_is_left_waiting() {
        let (worker, log) = start("hi", 300, Some("m"), 60_000);
        let (tx, rx) = mpsc::channel();
        worker.submit(job(&tx, 0).0);
        wait_for(&log, "transcribe m");
        worker.submit(job(&tx, 1).0);
        worker.use_model(None);
        let mut answers: Vec<_> = (0..2)
            .map(|_| rx.recv_timeout(Duration::from_secs(5)).unwrap())
            .collect();
        answers.sort_by_key(|(n, _)| *n);
        assert_eq!(answers[0].1, Ok(Some("hi".into())));
        assert_eq!(answers[1].1, Err(Problem::NoModel));
    }

    #[test]
    fn a_dictation_goes_before_a_file_that_has_already_begun() {
        let (worker, log) = start("hi", 300, Some("m"), 60_000);
        let (tx, rx) = mpsc::channel();
        for n in [1, 2] {
            let (piece, _) = job(&tx, n);
            worker.submit(Job {
                can_wait: true,
                ..piece
            });
        }
        wait_for(&log, "transcribe m");
        worker.submit(job(&tx, 3).0);
        let answers: Vec<_> = rx.iter().take(3).collect();
        let hi = Ok(Some("hi".to_owned()));
        assert_eq!(answers, [(3, hi.clone()), (1, hi.clone()), (2, hi)]);
        // The first piece began twice.
        assert_eq!(log.lock().unwrap().len(), 4);
    }

    #[test]
    fn live_text_goes_before_a_file_as_well() {
        let (worker, log) = start("hi there", 5_000, Some("m"), 60_000);
        let (tx, _rx) = mpsc::channel();
        let (piece, _) = job(&tx, 1);
        worker.submit(Job {
            can_wait: true,
            ..piece
        });
        wait_for(&log, "transcribe m");
        let recording = Recording::new();
        let (told, words) = mpsc::channel();
        worker.follow(Follow {
            recording: recording.clone(),
            languages: Vec::new(),
            cancel: CancelToken::new(),
            tell: Arc::new(move |words| told.send(words).unwrap()),
        });
        recording.push(&vec![0.1; 16_000]);
        let words = words.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(words.is_some());
        assert!(worker.is_busy(), "the file still waits");
        recording.finish();
        let started = Instant::now();
        while *log.lock().unwrap() != ["transcribe m", "follow m", "transcribe m"] {
            assert!(started.elapsed() < Duration::from_secs(5), "{log:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_cancelled_file_is_not_begun_again() {
        let (worker, log) = start("hi", 5_000, Some("m"), 60_000);
        let (tx, rx) = mpsc::channel();
        let (piece, cancel) = job(&tx, 1);
        worker.submit(Job {
            can_wait: true,
            ..piece
        });
        wait_for(&log, "transcribe m");
        cancel.cancel();
        assert_eq!(rx.recv().unwrap(), (1, Err(Problem::Cancelled)));
        assert_eq!(log.lock().unwrap().len(), 1);
    }

    #[test]
    fn without_a_model_a_waiting_file_is_not_forgotten() {
        let (worker, log) = start("hi", 300, Some("m"), 60_000);
        let (tx, rx) = mpsc::channel();
        worker.submit(job(&tx, 1).0);
        wait_for(&log, "transcribe m");
        let (piece, _) = job(&tx, 2);
        worker.submit(Job {
            can_wait: true,
            ..piece
        });
        worker.use_model(None);
        assert_eq!(rx.recv().unwrap(), (2, Err(Problem::NoModel)));
        assert_eq!(rx.recv().unwrap().0, 1);
        assert!(!worker.is_busy());
    }

    #[test]
    fn measuring_waits_for_dictations() {
        let (worker, log) = start("hi", 300, Some("m"), 60_000);
        let (tx, rx) = mpsc::channel();
        worker.measure("m".into());
        wait_for(&log, "measure m");
        let started = Instant::now();
        worker.submit(job(&tx, 1).0);
        assert_eq!(rx.recv().unwrap().1, Ok(Some("hi".into())));
        assert!(started.elapsed() < Duration::from_millis(550));
        std::thread::sleep(Duration::from_millis(100));
        let log = log.lock().unwrap();
        assert_eq!(*log, ["measure m", "transcribe m", "measure m"]);
    }
}
