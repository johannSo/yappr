//! Live text: the engine writes along with someone who is still speaking.
//! It only gets what nobody else needs. Every dictation that waits for its
//! text goes first, and nothing here can fail one.

use super::{Running, Shared, State, Worker};
use crate::{
    audio,
    engine::{CancelToken, EngineError},
    live::{Ear, Words},
    recording::Recording,
};
use std::{
    sync::{Arc, PoisonError},
    time::{Duration, Instant},
};

/// Someone who wants to see what they are saying.
pub struct Follow {
    /// Still growing. Once it's complete, there is nothing left to show.
    pub recording: Arc<Recording>,
    pub languages: Vec<String>,
    /// Cancelled when they stop speaking, so that the engine is free for what
    /// they said.
    pub cancel: CancelToken,
    pub tell: Tell,
}

/// Hears all words so far, or `None` when there won't be any more and the old
/// ones should go away.
pub type Tell = Arc<dyn Fn(Option<Words>) + Send + Sync>;

/// How much speech the engine gets at once. More when it has to catch up.
const LEAST: f64 = 0.25;
const MOST: f64 = 2.;
/// How often to look for new speech.
const LOOK: Duration = Duration::from_millis(80);
/// Text that is further behind than this many seconds is late, and nobody
/// wants to see it if it stays that late for this long.
const LATE: f64 = 3.;
pub(super) const TOO_LONG: Duration = Duration::from_secs(5);
/// Unless it gets this many seconds closer.
const CATCHING_UP: f64 = 0.5;
/// An engine that works more than this much of the time can't keep up for
/// long, and whoever stops speaking has to wait for it.
const MOST_OF_THE_TIME: f64 = 0.9;
/// So much speech in seconds has to be heard to tell.
const TO_TELL: f64 = 6.;
/// After an interruption, more than this many seconds are left out.
const SKIP: f64 = 5.;
/// An engine that doesn't stop within this time never will. It's in the
/// middle of a few seconds of speech at most.
pub(super) const STOPPING: Duration = Duration::from_secs(30);
/// Dictations in a row for which live text didn't work out. After that, this
/// model isn't asked again until Yappr restarts.
const ATTEMPTS: u32 = 2;

/// Live text that begins or goes on when the engine has time.
pub(super) struct Following {
    follow: Follow,
    /// How much of the recording the engine has got.
    at: usize,
    /// What was understood before the engine had to begin anew.
    earlier: String,
    shown: Words,
}

/// The engine is working on live text.
pub(super) struct Feeding {
    /// Drops only what it is doing now. It may go on afterwards.
    pub pause: CancelToken,
    /// Drops it for good.
    end: CancelToken,
    tell: Tell,
    model: String,
    /// Too late if it is still working on the same piece then.
    pub until: Option<Instant>,
    /// It was too late.
    gave_up: bool,
}

impl State {
    /// Someone needs the engine now.
    pub(super) fn interrupt_live(&mut self) {
        let Some(feeding) = &mut self.feeding else {
            return;
        };
        feeding.pause.cancel();
        // Otherwise it is only waiting for speech, or loading the model.
        if feeding.until.take().is_some()
            && let Some(running) = &mut self.running
        {
            running.until = running.until.min(Instant::now() + self.stopping);
        }
    }

    /// Whoever has to be told that live text is over, because it hasn't even
    /// begun again.
    pub(super) fn end_live(&mut self) -> Option<Tell> {
        self.interrupt_live();
        self.following.take().map(|f| f.follow.tell)
    }

    fn failed_live(&mut self, model: &str, times: u32) {
        *self.unfit.entry(model.to_owned()).or_default() += times;
    }

    /// The engine takes too long for one piece. The text goes away, and the
    /// engine has to come back soon.
    pub(super) fn give_up_live(&mut self) -> Option<Tell> {
        let feeding = self.feeding.as_mut()?;
        feeding.gave_up = true;
        let (end, tell) = (feeding.end.clone(), feeding.tell.clone());
        let model = feeding.model.clone();
        self.failed_live(&model, 1);
        self.interrupt_live();
        end.cancel();
        Some(tell)
    }

    /// The engine never came back from live text.
    pub(super) fn stuck_live(&mut self) -> Option<Tell> {
        let feeding = self.feeding.take()?;
        self.failed_live(&feeding.model, ATTEMPTS);
        (!feeding.end.is_cancelled()).then_some(feeding.tell)
    }
}

impl Worker {
    /// Shows someone their words while they speak, as well as the model can.
    /// There is only one at a time: the newest.
    pub fn follow(&self, follow: Follow) {
        let mut nobody = Vec::new();
        self.change(|s| {
            nobody.extend(s.end_live());
            if s.model.is_none() {
                nobody.push(follow.tell);
                return;
            }
            s.put_off_file();
            s.following = Some(Following {
                follow,
                at: 0,
                earlier: String::new(),
                shown: Words::default(),
            });
        });
        for tell in nobody {
            tell(None);
        }
    }
}

impl Following {
    pub(super) fn languages(&self) -> Vec<String> {
        self.follow.languages.clone()
    }

    /// Whether the engine should do it. Otherwise it's over.
    pub(super) fn may_begin(&self, state: &State, model: &str) -> Result<(), Option<Tell>> {
        if self.follow.cancel.is_cancelled() || self.follow.recording.is_finished() {
            return Err(None);
        }
        if state.unfit.get(model).is_some_and(|n| *n >= ATTEMPTS) {
            return Err(Some(self.follow.tell.clone()));
        }
        Ok(())
    }

    pub(super) fn feeding(&self, model: &str) -> Feeding {
        let pause = CancelToken::new();
        let stop = pause.clone();
        self.follow.cancel.when_cancelled(move || stop.cancel());
        Feeding {
            pause,
            end: self.follow.cancel.clone(),
            tell: self.follow.tell.clone(),
            model: model.to_owned(),
            until: None,
            gave_up: false,
        }
    }
}

/// Reads along for the engine.
pub(super) struct Reader<'a> {
    shared: &'a Shared,
    /// Which engine this is.
    number: usize,
    model: String,
    pause: CancelToken,
    following: Following,
    late: Late,
    effort: Effort,
    /// When the engine got the piece it works on.
    since: Option<Instant>,
    gave_up: bool,
}

/// How many seconds the engine worked, on how many seconds of speech.
#[derive(Default)]
struct Effort {
    work: f64,
    speech: f64,
}

impl Effort {
    fn is_too_much(&self) -> bool {
        self.speech >= TO_TELL && self.work > self.speech * MOST_OF_THE_TIME
    }
}

/// Since when the text is late, and how late it was then.
#[derive(Default)]
struct Late(Option<(Instant, f64)>);

impl Late {
    /// Whether it had better go away, when it is `behind` seconds behind.
    fn is_too_late(&mut self, behind: f64, now: Instant) -> bool {
        match self.0 {
            _ if behind <= LATE => self.0 = None,
            Some((since, was)) if behind > was - CATCHING_UP => return now - since >= TOO_LONG,
            // It is catching up.
            _ => self.0 = Some((now, behind)),
        }
        false
    }
}

impl<'a> Reader<'a> {
    pub(super) fn new(
        shared: &'a Shared,
        number: usize,
        model: String,
        pause: CancelToken,
        mut following: Following,
    ) -> Self {
        let length = audio::samples(following.follow.recording.length().as_secs_f64());
        if following.at > 0 && length > following.at + audio::samples(SKIP) {
            following.at = length;
            if !following.earlier.is_empty() {
                following.earlier += " …";
            }
        }
        Self {
            shared,
            number,
            model,
            pause,
            following,
            late: Late::default(),
            effort: Effort::default(),
            since: None,
            gave_up: false,
        }
    }

    /// The engine is done with it, for now or for good.
    pub(super) fn end(mut self, result: Result<(), EngineError>) {
        let follow = &self.following.follow;
        let tell = follow.tell.clone();
        let mut state = self.shared.lock();
        if state.stuck != self.number {
            // Whoever watches has cleaned up.
            return;
        }
        if state.feeding.take().is_some_and(|f| f.gave_up) {
            // The watcher has said and counted it.
            return;
        }
        if let Err(e) = &result
            && !matches!(e, EngineError::Cancelled)
        {
            log::warn!("no live text: {e}");
            state.failed_live(&self.model, 1);
            // It has to be loaded again, better now than when it's needed.
            state.prepare = true;
        } else if self.gave_up {
            log::info!("{} is too slow for live text here", self.model);
            state.failed_live(&self.model, 1);
        } else if follow.cancel.is_cancelled() || follow.recording.is_finished() {
            // The usual end. The words stay until the text is there.
            if self.late.0.is_none() && !self.following.shown.is_empty() {
                state.unfit.remove(&self.model);
            }
            return;
        } else if self.pause.is_cancelled()
            && state.following.is_none()
            && !state.unload
            && !state.quit
            && state.model.as_ref() == Some(&self.model)
        {
            // Someone else was in a hurry. On it goes after that.
            self.following.earlier = self.following.shown.all();
            state.following = Some(self.following);
            return;
        }
        drop(state);
        tell(None);
    }
}

impl Ear for Reader<'_> {
    fn listen(&mut self) -> Option<Vec<f32>> {
        if let Some(since) = self.since.take() {
            self.effort.work += since.elapsed().as_secs_f64();
        }
        loop {
            let recording = &self.following.follow.recording;
            let (pcm, finished) = recording.read(self.following.at, audio::samples(MOST));
            let length = recording.length().as_secs_f64();
            let behind = length - audio::seconds(self.following.at);
            let enough = pcm.len() >= audio::samples(LEAST);
            if self.late.is_too_late(behind, Instant::now()) || self.effort.is_too_much() {
                self.gave_up = true;
                return None;
            }
            let mut state = self.shared.lock();
            if state.stuck != self.number {
                return None;
            }
            // Waiting for someone to speak isn't being stuck.
            state.running = None;
            if finished
                || self.pause.is_cancelled()
                || state.quit
                || state.unload
                || !state.jobs.is_empty()
            {
                return None;
            }
            let now = Instant::now();
            if !enough {
                if let Some(feeding) = &mut state.feeding {
                    feeding.until = None;
                }
                let waited = self.shared.wake.wait_timeout(state, LOOK);
                drop(waited.unwrap_or_else(PoisonError::into_inner));
                continue;
            }
            let patience = state.patience;
            let too_long = state.too_long;
            if let Some(feeding) = &mut state.feeding {
                feeding.until = Some(now + too_long);
            }
            state.running = Some(Running {
                until: now + patience,
                waiting: None,
            });
            drop(state);
            self.shared.wake.notify_all();
            self.following.at += pcm.len();
            self.effort.speech += audio::seconds(pcm.len());
            self.since = Some(now);
            return Some(pcm);
        }
    }

    fn heard(&mut self, words: Words) {
        let words = words.after(&self.following.earlier);
        if words == self.following.shown || self.pause.is_cancelled() {
            return;
        }
        if self.shared.lock().stuck != self.number {
            return;
        }
        self.following.shown = words.clone();
        (self.following.follow.tell)(Some(words));
    }

    fn go_on(&mut self) {
        self.following.earlier = self.following.shown.all();
    }

    fn cancel(&self) -> &CancelToken {
        &self.pause
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Answer, Engine, Job};
    use super::*;
    use std::sync::{Mutex, mpsc};

    #[derive(Clone, Copy, PartialEq)]
    enum How {
        Well,
        /// Every piece takes forever, but it can be stopped.
        Slowly,
        /// The first piece is quick.
        SlowsDown,
        /// Nothing stops it.
        Stuck,
        Fails,
        Crashes,
    }

    type Log = Arc<Mutex<Vec<String>>>;

    /// Understands one word per piece.
    #[derive(Clone)]
    struct Along(How, usize, Log);

    impl Along {
        fn note(&self, what: String) {
            self.2.lock().unwrap().push(what);
        }
    }

    impl Engine for Along {
        fn load(&mut self, model: &str) -> Result<(), EngineError> {
            self.note(format!("load {model}"));
            Ok(())
        }
        fn transcribe(
            &mut self,
            _: &str,
            pcm: &[f32],
            _: &[String],
            _: &CancelToken,
        ) -> Result<Option<String>, EngineError> {
            self.note("transcribe".into());
            Ok(Some(format!("{} from {}", pcm.len(), self.1)))
        }
        fn follow(
            &mut self,
            model: &str,
            _: &[String],
            ear: &mut dyn Ear,
        ) -> Result<(), EngineError> {
            self.note(format!("follow {model}"));
            let mut said = String::new();
            while ear.listen().is_some() {
                match self.0 {
                    How::Well => {}
                    How::SlowsDown if said.is_empty() => {}
                    How::Slowly | How::SlowsDown => {
                        while !ear.cancel().is_cancelled() {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        return Err(EngineError::Cancelled);
                    }
                    How::Stuck if self.1 == 0 => std::thread::sleep(Duration::from_secs(1000)),
                    How::Stuck => {}
                    How::Fails => return Err(EngineError::Failed("as asked".into())),
                    How::Crashes => panic!("the engine crashed"),
                }
                said += " word";
                ear.heard(Words::new(&said, &said));
            }
            Ok(())
        }
        fn unload(&mut self) {
            self.note("unload".into());
        }
        fn measure(&mut self, _: &str, _: &CancelToken) -> Result<(), EngineError> {
            Ok(())
        }
    }

    struct Desk {
        worker: Worker,
        log: Log,
        told: mpsc::Receiver<Option<String>>,
        tell: mpsc::Sender<Option<String>>,
    }

    const SOON: Duration = Duration::from_secs(10);

    impl Desk {
        fn new(how: How) -> Self {
            let log = Log::default();
            let notes = log.clone();
            let engines = move |n| Box::new(Along(how, n, notes.clone())) as Box<dyn Engine>;
            let worker = Worker::start(Box::new(engines), Some("m".into()), SOON * 6);
            let (tell, told) = mpsc::channel();
            Self {
                worker,
                log,
                told,
                tell,
            }
        }

        /// Someone starts to speak.
        fn speak(&self) -> (Arc<Recording>, CancelToken) {
            let (recording, cancel) = (Recording::new(), CancelToken::new());
            let tell = self.tell.clone();
            self.worker.follow(Follow {
                recording: recording.clone(),
                languages: Vec::new(),
                cancel: cancel.clone(),
                tell: Arc::new(move |words| {
                    let _ = tell.send(words.map(|w| w.all()));
                }),
            });
            (recording, cancel)
        }

        fn told(&self) -> Option<String> {
            self.told.recv_timeout(SOON).unwrap()
        }

        /// What someone gets for a second of speech, and how long that took.
        fn text(&self) -> (Answer, Duration) {
            let (tx, rx) = mpsc::channel();
            let since = Instant::now();
            self.worker.submit(Job {
                pcm: Arc::new(second()),
                languages: Vec::new(),
                can_wait: false,
                cancel: CancelToken::new(),
                answer: Box::new(move |a| tx.send(a).unwrap()),
            });
            (rx.recv_timeout(SOON).unwrap(), since.elapsed())
        }

        fn count(&self, line: &str) -> usize {
            self.log
                .lock()
                .unwrap()
                .iter()
                .filter(|l| *l == line)
                .count()
        }

        /// Waits until the engine has begun with live text so many times.
        fn until_followed(&self, times: usize) {
            self.until("follow m", times);
        }

        fn until(&self, line: &str, times: usize) {
            let since = Instant::now();
            while self.count(line) < times {
                assert!(since.elapsed() < SOON);
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        /// Waits until the engine works on a piece of speech.
        fn until_working(&self) {
            let since = Instant::now();
            let mut working = false;
            while !working {
                assert!(since.elapsed() < SOON);
                std::thread::sleep(Duration::from_millis(1));
                self.worker.change(|s| {
                    working = s.feeding.as_ref().is_some_and(|f| f.until.is_some());
                });
            }
        }

        fn is_quiet(&self) -> bool {
            self.told.recv_timeout(Duration::from_millis(200)).is_err()
        }
    }

    fn second() -> Vec<f32> {
        vec![0.1; audio::samples(1.)]
    }

    fn text(engine: u32) -> Answer {
        Ok(Some(format!("16000 from {engine}")))
    }

    #[test]
    fn words_appear_while_someone_speaks_and_stay_until_the_text_is_there() {
        let desk = Desk::new(How::Well);
        let (recording, cancel) = desk.speak();
        assert!(desk.is_quiet(), "nobody has said anything yet");
        recording.push(&second());
        assert_eq!(desk.told().unwrap(), "word");
        recording.push(&second());
        assert_eq!(desk.told().unwrap(), "word word");
        cancel.cancel();
        recording.push(&second());
        recording.finish();
        assert_eq!(desk.text().0, text(0));
        assert!(desk.is_quiet());
        assert_eq!(*desk.log.lock().unwrap(), ["follow m", "transcribe"]);
    }

    #[test]
    fn a_microphone_that_is_gone_ends_it() {
        let desk = Desk::new(How::Well);
        let (recording, _cancel) = desk.speak();
        recording.push(&second());
        desk.told().unwrap();
        recording.finish();
        assert!(desk.is_quiet());
        assert_eq!(desk.text().0, text(0));
    }

    #[test]
    fn another_dictation_goes_first_and_live_text_goes_on_after_it() {
        let desk = Desk::new(How::Well);
        let (recording, _cancel) = desk.speak();
        recording.push(&second());
        assert_eq!(desk.told().unwrap(), "word");
        let (answer, took) = desk.text();
        assert_eq!(answer, text(0));
        assert!(took < Duration::from_secs(1), "{took:?}");
        recording.push(&second());
        assert_eq!(desk.told().unwrap(), "word word", "what was there stays");
        assert_eq!(desk.count("follow m"), 2);

        // So much was said meanwhile that nobody wants to read it now.
        desk.worker.change(|s| {
            let feeding = s.feeding.as_ref().unwrap();
            (0..7).for_each(|_| recording.push(&second()));
            feeding.pause.cancel();
        });
        desk.until_followed(3);
        recording.push(&second());
        let words = desk.told().unwrap();
        assert!(words.starts_with("word word"), "{words}");
    }

    #[test]
    fn a_piece_that_is_being_worked_on_is_dropped_for_another_dictation() {
        let desk = Desk::new(How::Slowly);
        let (recording, _cancel) = desk.speak();
        recording.push(&second());
        desk.until_working();
        let (answer, took) = desk.text();
        assert_eq!(answer, text(0));
        assert!(took < Duration::from_secs(1), "{took:?}");
    }

    #[test]
    fn text_that_comes_too_late_goes_away_and_isnt_tried_forever() {
        let desk = Desk::new(How::Slowly);
        desk.worker
            .change(|s| s.too_long = Duration::from_millis(50));
        for _ in 0..ATTEMPTS {
            let (recording, _cancel) = desk.speak();
            recording.push(&second());
            assert_eq!(desk.told(), None);
            recording.push(&second());
            assert!(desk.is_quiet());
            assert_eq!(desk.text().0, text(0));
        }
        let (recording, _cancel) = desk.speak();
        recording.push(&second());
        assert_eq!(desk.told(), None);
        assert_eq!(desk.count("follow m"), ATTEMPTS as usize);
    }

    #[test]
    fn a_few_quick_words_dont_make_up_for_being_too_late() {
        let desk = Desk::new(How::SlowsDown);
        desk.worker
            .change(|s| s.too_long = Duration::from_millis(50));
        for _ in 0..ATTEMPTS {
            let (recording, _cancel) = desk.speak();
            recording.push(&second());
            assert_eq!(desk.told().unwrap(), "word");
            recording.push(&second());
            assert_eq!(desk.told(), None);
            assert_eq!(desk.text().0, text(0));
        }
        let _speaking = desk.speak();
        assert_eq!(desk.told(), None);
        assert_eq!(desk.count("follow m"), ATTEMPTS as usize);
    }

    #[test]
    fn a_stuck_engine_is_replaced_without_losing_a_dictation() {
        let desk = Desk::new(How::Stuck);
        desk.worker
            .change(|s| s.stopping = Duration::from_millis(100));
        let (recording, _cancel) = desk.speak();
        recording.push(&second());
        desk.until_working();
        let (answer, took) = desk.text();
        assert_eq!(answer, text(1), "another engine did it");
        assert!(took < Duration::from_secs(5), "{took:?}");
        assert_eq!(desk.told(), None);
        let (_recording, _cancel) = desk.speak();
        assert_eq!(desk.told(), None, "it isn't risked again");
        assert_eq!(desk.count("follow m"), 1);
    }

    #[test]
    fn stuck_live_text_goes_away_although_nobody_needs_the_engine() {
        let desk = Desk::new(How::Stuck);
        desk.worker.change(|s| {
            s.too_long = Duration::from_millis(50);
            s.stopping = Duration::from_millis(50);
        });
        let (recording, _cancel) = desk.speak();
        recording.push(&second());
        assert_eq!(desk.told(), None);
        assert!(desk.is_quiet(), "said once");
        assert_eq!(desk.text().0, text(1));
    }

    #[test]
    fn live_text_that_fails_doesnt_fail_the_dictation() {
        for how in [How::Fails, How::Crashes] {
            let desk = Desk::new(how);
            for attempt in 1..=ATTEMPTS + 1 {
                let (recording, _cancel) = desk.speak();
                recording.push(&second());
                assert_eq!(desk.told(), None);
                // It's ready again before it is needed.
                desk.until("load m", attempt.min(ATTEMPTS) as usize);
                assert_eq!(desk.text().0, text(0));
            }
            assert_eq!(desk.count("follow m"), ATTEMPTS as usize);
        }
    }

    #[test]
    fn it_ends_when_the_model_goes() {
        type Goes = fn(&Worker);
        let ways: [Goes; 3] = [
            |w| w.release(),
            |w| w.use_model(Some("n".into())),
            |w| w.use_model(None),
        ];
        for goes in ways {
            let desk = Desk::new(How::Well);
            let (recording, _cancel) = desk.speak();
            recording.push(&second());
            desk.told().unwrap();
            goes(&desk.worker);
            assert_eq!(desk.told(), None);
            recording.push(&second());
            assert!(desk.is_quiet());
            assert_eq!(desk.count("unload"), 1);
        }
        let desk = Desk::new(How::Well);
        desk.worker.use_model(None);
        let _speaking = desk.speak();
        assert_eq!(desk.told(), None);
    }

    #[test]
    fn only_the_newest_dictation_has_live_text() {
        let desk = Desk::new(How::Well);
        let (first, _cancel) = desk.speak();
        first.push(&second());
        desk.told().unwrap();
        let (then, _cancel) = desk.speak();
        assert_eq!(desk.told(), None);
        first.push(&second());
        assert!(desk.is_quiet());
        then.push(&second());
        assert_eq!(desk.told().unwrap(), "word");
    }

    #[test]
    fn working_all_the_time_is_too_much() {
        let effort = |work, speech| Effort { work, speech }.is_too_much();
        assert!(!effort(5., 2.), "the graphics card only warms up");
        assert!(!effort(5., 6.));
        assert!(effort(6., 6.));
        assert!(!effort(48., 60.));
    }

    #[test]
    fn being_late_is_fine_while_it_catches_up() {
        let start = Instant::now();
        let after = |s: u64| start + Duration::from_secs(s);
        let mut late = Late::default();
        assert!(!late.is_too_late(2., start));
        assert!(!late.is_too_late(8., start), "the model was being loaded");
        assert!(!late.is_too_late(7., after(4)));
        assert!(!late.is_too_late(6., after(8)));
        assert!(!late.is_too_late(6.5, after(12)));
        assert!(late.is_too_late(6.5, after(13)));
        assert!(!late.is_too_late(1., after(14)));
        assert!(!late.is_too_late(4., after(15)));
    }
}
