//! Whatever breaks around a dictation, it ends, and what was said is at the
//! cursor or in the history afterwards.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc::{Receiver, Sender, channel},
    time::{Duration, Instant},
};
use yappr_core::{
    app::{App, Do, Parts},
    clean_up,
    engine::{CancelToken, EngineError},
    handy::Places,
    history::{Entry, History},
    insert::{Inserter, Outcome, Way},
    ipc::{self, Command as Key, Listener},
    media::{Id, Players, Tell},
    net::{
        identity::{Server, Servers, about_this_computer},
        protocol::{Credentials, Kind},
        reach::Reach,
    },
    order::Who,
    paths::Paths,
    recorder::{Microphone, OnAudio, OnLost},
    settings::Settings,
    view::{Notice, Phase},
    worker::{Engine, fake::always},
};

/// Starting the app looks for an old autostart entry, so each test runs in a
/// process of its own that can't find the real one.
fn alone(test: &str, run: impl FnOnce(&Path)) {
    const FOLDER: &str = "YAPPR_TEST_RELIABILITY_FOLDER";
    if let Some(folder) = std::env::var_os(FOLDER) {
        return run(Path::new(&folder));
    }
    let name = format!("yappr-rely-{}-{test}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    fs::create_dir_all(&folder).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args([test, "--exact", "--nocapture"])
        .env_clear()
        .env("PATH", &folder)
        .env("HOME", &folder)
        .env(FOLDER, &folder)
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(&folder);
    let text = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{text}");
    let ran = String::from_utf8_lossy(&output.stdout).contains("1 passed");
    assert!(ran, "there is no test called {test}");
}

struct Nothing;

impl Players for Nothing {
    fn start(&mut self, _: Tell) {}
    fn look(&mut self) {}
    fn ask(&mut self, _: &Id) {}
    fn pause(&mut self, _: &Id) {}
    fn play(&mut self, _: &Id) {}
}

/// A microphone that hears a tone, unless something is wrong with it.
#[derive(Clone, Copy, PartialEq)]
enum Mic {
    Works,
    HearsNothing,
    NeverCloses,
    CrashesOnClosing,
}

struct Tone(Mic, Option<(Sender<()>, std::thread::JoinHandle<()>)>);

impl Microphone for Tone {
    fn start(&mut self, _: Option<&str>, mut on_audio: OnAudio, _: OnLost) -> anyhow::Result<()> {
        self.close();
        if self.0 != Mic::HearsNothing {
            let (stop, stopped): (_, Receiver<()>) = channel();
            let thread = std::thread::spawn(move || {
                let pause = Duration::from_millis(10);
                while stopped
                    .recv_timeout(pause)
                    .is_err_and(|e| matches!(e, std::sync::mpsc::RecvTimeoutError::Timeout))
                {
                    on_audio(&[0.1; 480]);
                }
            });
            self.1 = Some((stop, thread));
        }
        Ok(())
    }

    fn stop(&mut self) {
        match self.0 {
            Mic::NeverCloses => std::thread::sleep(Duration::from_secs(1000)),
            Mic::CrashesOnClosing if self.1.is_some() => {
                self.close();
                panic!("the microphone crashed");
            }
            _ => self.close(),
        }
    }
}

impl Tone {
    fn close(&mut self) {
        if let Some((stop, thread)) = self.1.take() {
            drop(stop);
            let _ = thread.join();
        }
    }
}

/// Says when it was asked, and then does what it's told.
struct Cursor(Sender<String>, fn() -> Outcome);

impl Inserter for Cursor {
    fn insert(&mut self, text: &str, _: &Way) -> Outcome {
        self.0.send(text.to_owned()).unwrap();
        (self.1)()
    }
}

type Hears = fn(&CancelToken) -> Result<Option<String>, EngineError>;

#[derive(Clone)]
struct Ears(Hears);

impl Engine for Ears {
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
        (self.0)(cancel)
    }
    fn unload(&mut self) {}
    fn measure(&mut self, _: &str, _: &CancelToken) -> Result<(), EngineError> {
        Ok(())
    }
}

fn words(_: &CancelToken) -> Result<Option<String>, EngineError> {
    Ok(Some("words".into()))
}

fn fails(_: &CancelToken) -> Result<Option<String>, EngineError> {
    Err(EngineError::Failed("as asked".into()))
}

struct Desk {
    app: App,
    paths: Paths,
    typed: Receiver<String>,
}

impl Desk {
    fn new(folder: &Path, mic: Mic, hears: Hears, cursor: fn() -> Outcome) -> Self {
        Self::with(folder, mic, hears, cursor, |_| {})
    }

    fn with(
        folder: &Path,
        mic: Mic,
        hears: Hears,
        cursor: fn() -> Outcome,
        change: impl FnOnce(&mut Settings),
    ) -> Self {
        let paths = Paths::under(folder);
        paths.create().unwrap();
        fs::create_dir_all(&paths.runtime).unwrap();
        let mut settings = Settings {
            setup_done: true,
            model: Some("whisper-tiny.en".into()),
            ..Default::default()
        };
        change(&mut settings);
        settings.save(&paths.settings()).unwrap();
        let (tx, typed) = channel();
        let app = App::start(Parts {
            about: about_this_computer(),
            paths: paths.clone(),
            microphone: Box::new(Tone(mic, None)),
            inserter: Box::new(Cursor(tx, cursor)),
            players: Box::new(Nothing),
            engine: Some(always(Ears(hears))),
            clean_up: Box::new(clean_up::Helper::new("no-helper".into())),
            model_host: "http://127.0.0.1:1".into(),
            updater: None,
            handy: Places::from_env(),
            reach: Reach::default(),
        })
        .unwrap();
        let listener = Listener::bind(&paths).unwrap().unwrap();
        let commands = app.clone();
        std::thread::spawn(move || listener.serve(|c, a| commands.command(c, a)));
        Self { app, paths, typed }
    }

    fn press(&self, key: &Key) {
        ipc::send(&self.paths, key, |_| {}).unwrap();
    }

    fn dictate(&self, milliseconds: u64) {
        self.press(&Key::Start);
        std::thread::sleep(Duration::from_millis(milliseconds));
        self.press(&Key::Stop);
    }

    fn until<T>(&self, what: &str, seconds: u64, mut check: impl FnMut() -> Option<T>) -> T {
        let started = Instant::now();
        loop {
            if let Some(found) = check() {
                return found;
            }
            let view = self.app.view();
            assert!(
                started.elapsed().as_secs() < seconds,
                "waited for {what}: {:?}, {:?}",
                view.phase,
                view.notice
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn until_idle(&self, seconds: u64) {
        self.until("the end", seconds, || {
            (self.app.view().phase == Phase::Idle).then_some(())
        });
    }

    fn kept(&self) -> Vec<Entry> {
        self.app.history(|h| h.list("", 100).unwrap())
    }

    /// The only entry, which has a recording but no text.
    #[track_caller]
    fn until_kept(&self, seconds: u64) -> Entry {
        let entry = self.until("the recording", seconds, || self.kept().pop());
        assert!(entry.has_recording && entry.text.is_none(), "{entry:?}");
        assert_eq!(self.kept().len(), 1);
        entry
    }

    fn until_failed(&self, seconds: u64) -> (i64, String) {
        self.until("the notice", seconds, || match &self.app.view().notice {
            Some(Notice::Failed { entry, reason }) => Some((*entry, reason.clone())),
            _ => None,
        })
    }

    /// Another program holds the history, like a backup that reads it.
    fn lock_history(&self) -> rusqlite::Connection {
        let other = rusqlite::Connection::open(self.paths.database()).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        other
    }

    fn leftovers(&self) -> Vec<PathBuf> {
        let files = fs::read_dir(self.paths.recordings()).unwrap().flatten();
        files
            .map(|f| f.path())
            .filter(|p| p.extension().is_none_or(|e| e != "wav"))
            .collect()
    }
}

#[test]
fn a_computer_that_is_forgotten_while_someone_speaks_loses_nothing() {
    alone(
        "a_computer_that_is_forgotten_while_someone_speaks_loses_nothing",
        |folder| {
            let paths = Paths::under(folder);
            paths.create().unwrap();
            fs::create_dir_all(paths.identity()).unwrap();
            let servers = Servers::load(&paths.identity()).unwrap();
            let id = "other".to_owned();
            servers
                .put(Server {
                    id: id.clone(),
                    name: "desktop".into(),
                    kind: Kind::Computer,
                    addresses: vec!["127.0.0.1:1".into()],
                    fingerprint: "00".repeat(32),
                    credentials: Credentials {
                        client: "me".into(),
                        token: "secret".into(),
                    },
                })
                .unwrap();
            let desk = Desk::with(
                folder,
                Mic::Works,
                words,
                || Outcome::Inserted,
                |s| {
                    s.computers.put_first(Who::Computer(id.clone()));
                },
            );
            desk.press(&Key::Start);
            std::thread::sleep(Duration::from_millis(300));
            desk.app.act(Do::Forget { computer: id });
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(desk.app.view().phase, Phase::Recording);
            desk.press(&Key::Stop);
            desk.until_failed(5);
            desk.until_idle(1);
            desk.until_kept(1);
        },
    );
}

#[test]
fn an_engine_that_crashes_is_only_a_failed_dictation() {
    alone(
        "an_engine_that_crashes_is_only_a_failed_dictation",
        |folder| {
            static CRASHED: std::sync::Once = std::sync::Once::new();
            let once = |_: &CancelToken| {
                let first = !CRASHED.is_completed();
                CRASHED.call_once(|| {});
                assert!(!first, "the engine crashed");
                Ok(Some("words".to_owned()))
            };
            let desk = Desk::new(folder, Mic::Works, once, || Outcome::Inserted);
            desk.dictate(400);
            assert_ne!(desk.until_failed(5).0, 0);
            desk.until_kept(1);
            // The next one works again.
            desk.dictate(400);
            let text = desk.typed.recv_timeout(Duration::from_secs(5));
            assert_eq!(text.unwrap(), "words");
        },
    );
}

#[test]
fn an_engine_that_gives_up_by_itself_ends_the_dictation() {
    alone(
        "an_engine_that_gives_up_by_itself_ends_the_dictation",
        |folder| {
            let gives_up = |_: &CancelToken| Err(EngineError::Cancelled);
            let desk = Desk::new(folder, Mic::Works, gives_up, || Outcome::Inserted);
            desk.dictate(400);
            desk.until_failed(5);
            desk.until_kept(1);
        },
    );
}

#[test]
fn a_tool_that_crashes_while_typing_ends_the_dictation() {
    alone(
        "a_tool_that_crashes_while_typing_ends_the_dictation",
        |folder| {
            let crash = || panic!("typing crashed");
            let desk = Desk::new(folder, Mic::Works, words, crash);
            desk.dictate(400);
            assert_eq!(desk.until_failed(5).1, "Couldn’t type it");
            desk.until_idle(1);
            assert_eq!(desk.kept()[0].text.as_deref(), Some("words"));
            // Whoever types is still there for the next one.
            desk.typed.recv().unwrap();
            desk.dictate(400);
            desk.typed.recv_timeout(Duration::from_secs(5)).unwrap();
        },
    );
}

#[test]
fn a_microphone_that_crashes_keeps_what_was_said() {
    alone("a_microphone_that_crashes_keeps_what_was_said", |folder| {
        let mic = Mic::CrashesOnClosing;
        let desk = Desk::new(folder, mic, words, || Outcome::Inserted);
        for _ in 0..2 {
            desk.dictate(400);
            let text = desk.typed.recv_timeout(Duration::from_secs(5));
            assert_eq!(text.unwrap(), "words");
        }
    });
}

#[test]
fn a_microphone_that_never_closes_keeps_what_was_said() {
    alone(
        "a_microphone_that_never_closes_keeps_what_was_said",
        |folder| {
            let desk = Desk::new(folder, Mic::NeverCloses, words, || Outcome::Inserted);
            desk.dictate(400);
            let text = desk.typed.recv_timeout(Duration::from_secs(40));
            assert_eq!(text.unwrap(), "words");
            desk.until_idle(1);
        },
    );
}

#[test]
fn a_microphone_that_hears_nothing_says_so() {
    alone("a_microphone_that_hears_nothing_says_so", |folder| {
        let mic = Mic::HearsNothing;
        let desk = Desk::new(folder, mic, words, || Outcome::Inserted);
        // Nobody has to be told about a tap.
        desk.dictate(50);
        desk.until_idle(5);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(desk.app.view().notice, None);
        desk.dictate(1700);
        desk.until("the notice", 5, || {
            (desk.app.view().notice == Some(Notice::Microphone)).then_some(())
        });
        desk.until_idle(1);
        assert_eq!(desk.kept(), []);
    });
}

#[test]
fn a_locked_history_doesnt_hold_up_the_text() {
    alone("a_locked_history_doesnt_hold_up_the_text", |folder| {
        let desk = Desk::new(folder, Mic::Works, words, || Outcome::Inserted);
        let other = desk.lock_history();
        let started = Instant::now();
        desk.dictate(400);
        desk.typed.recv_timeout(Duration::from_secs(20)).unwrap();
        assert!(started.elapsed().as_secs() < 3, "{:?}", started.elapsed());
        // The next one can be spoken meanwhile, too.
        desk.dictate(400);
        desk.typed.recv_timeout(Duration::from_secs(20)).unwrap();
        assert!(started.elapsed().as_secs() < 4, "{:?}", started.elapsed());
        // Longer than anyone waits for it. It is written down later.
        std::thread::sleep(Duration::from_secs(12));
        drop(other);
        desk.until("both texts", 40, || (desk.kept().len() == 2).then_some(()));
        assert!(desk.kept().iter().all(|e| e.text.is_some()));
        desk.until("a tidy folder", 5, || {
            desk.leftovers().is_empty().then_some(())
        });
    });
}

#[test]
fn a_full_disk_is_said_and_the_recording_kept_until_there_is_room() {
    alone(
        "a_full_disk_is_said_and_the_recording_kept_until_there_is_room",
        |folder| {
            let desk = Desk::new(folder, Mic::Works, fails, || Outcome::Inserted);
            // Nothing can be written there any more.
            let recordings = desk.paths.recordings();
            fs::remove_dir(&recordings).unwrap();
            desk.dictate(400);
            assert_eq!(desk.until_failed(5).0, 0, "there is nothing to retry yet");
            assert_eq!(desk.kept(), []);
            fs::create_dir(&recordings).unwrap();
            desk.until_kept(40);
            let id = desk.kept()[0].id;
            let pcm = desk.app.history(|h| h.recording(id).unwrap());
            assert!(pcm.len() > 4000, "{}", pcm.len());
        },
    );
}

#[test]
fn a_text_that_cant_be_typed_or_saved_isnt_lost() {
    alone("a_text_that_cant_be_typed_or_saved_isnt_lost", |folder| {
        let desk = Desk::new(folder, Mic::Works, words, || Outcome::Failed);
        let recordings = desk.paths.recordings();
        fs::remove_dir(&recordings).unwrap();
        desk.dictate(400);
        assert_eq!(desk.until_failed(5).1, "Couldn’t type it");
        fs::create_dir(&recordings).unwrap();
        let entry = desk.until("the text", 40, || desk.kept().pop());
        assert_eq!(entry.text.as_deref(), Some("words"));
        assert!(entry.has_recording);
    });
}

/// A full disk has no room for the files that SQLite needs next to the list.
#[test]
fn it_starts_without_the_history_and_finds_it_later() {
    alone(
        "it_starts_without_the_history_and_finds_it_later",
        |folder| {
            let paths = Paths::under(folder);
            paths.create().unwrap();
            let before = History::open(&paths).unwrap();
            before.add(1, &[0.1; 16_000], "before").unwrap();
            drop(before);
            let in_the_way = paths.database().with_file_name("yappr.db-shm");
            fs::create_dir(&in_the_way).unwrap();
            let desk = Desk::new(folder, Mic::Works, words, || Outcome::Inserted);
            desk.dictate(400);
            desk.typed.recv_timeout(Duration::from_secs(5)).unwrap();
            desk.press(&Key::Start);
            std::thread::sleep(Duration::from_millis(400));
            fs::remove_dir(&in_the_way).unwrap();
            desk.until("both texts", 40, || (desk.kept().len() == 2).then_some(()));
            // The one that is still being spoken isn't taken for a leftover.
            desk.press(&Key::Stop);
            desk.until("all texts", 20, || (desk.kept().len() == 3).then_some(()));
            let texts: Vec<_> = desk.kept().into_iter().map(|e| e.text).collect();
            assert_eq!(
                texts,
                [
                    Some("words".into()),
                    Some("words".into()),
                    Some("before".into())
                ]
            );
        },
    );
}

#[test]
fn trying_a_recording_again_that_is_gone_says_so() {
    alone("trying_a_recording_again_that_is_gone_says_so", |folder| {
        let desk = Desk::new(folder, Mic::Works, fails, || Outcome::Inserted);
        desk.dictate(400);
        let (entry, _) = desk.until_failed(5);
        let file = desk.app.history(|h| h.recording_file(entry)).unwrap();
        fs::remove_file(file).unwrap();
        desk.app.act(Do::Dismiss);
        desk.until("a clean slate", 5, || {
            desk.app.view().notice.is_none().then_some(())
        });
        desk.app.act(Do::RetryAndInsert { entry });
        let gone = desk.until("the notice", 5, || match &desk.app.view().notice {
            Some(Notice::Failed { reason, .. }) => Some(reason.clone()),
            _ => None,
        });
        assert_eq!(gone, "The recording is gone");
        desk.until_idle(1);
    });
}

#[test]
fn quitting_in_the_middle_keeps_the_recording_for_the_next_start() {
    alone(
        "quitting_in_the_middle_keeps_the_recording_for_the_next_start",
        |folder| {
            let slow = |cancel: &CancelToken| {
                while !cancel.is_cancelled() {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(EngineError::Cancelled)
            };
            let desk = Desk::new(folder, Mic::Works, slow, || Outcome::Inserted);
            desk.dictate(400);
            desk.press(&Key::Start);
            std::thread::sleep(Duration::from_millis(400));
            desk.app.act(Do::Quit);
            desk.until("quitting", 5, || desk.app.view().quitting.then_some(()));
            std::thread::sleep(Duration::from_millis(200));
            // Both go away with the process.
            fs::remove_file(desk.paths.socket()).unwrap();
            fs::remove_file(desk.paths.lock()).unwrap();
            drop(desk);
            let next = Desk::new(folder, Mic::Works, fails, || Outcome::Inserted);
            let kept = next.kept();
            assert_eq!(kept.len(), 2, "{kept:?}");
            assert!(kept.iter().all(|e| e.has_recording && e.text.is_none()));
        },
    );
}
