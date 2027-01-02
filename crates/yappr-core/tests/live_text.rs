//! What someone says is shown while they speak, and that changes nothing
//! about what happens to it afterwards.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::{Duration, Instant},
};
use yappr_core::{
    app::{App, Do, Parts},
    catalog::catalog,
    clean_up,
    download::{MODEL_HOST, Store},
    engine::{CancelToken, EngineError},
    handy::Places,
    insert::{Inserter, Outcome, Way},
    ipc::{self, Command as Key, Listener},
    live::{Ear, Words},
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
    view::Phase,
    worker::{Engine, fake::always},
};

const MODEL: &str = "moonshine-streaming-tiny";

/// Starting the app looks for an old autostart entry, so each test runs in a
/// process of its own that can't find the real one.
fn alone(test: &str, run: impl FnOnce(&Path)) {
    const FOLDER: &str = "YAPPR_TEST_LIVE_TEXT_FOLDER";
    if let Some(folder) = std::env::var_os(FOLDER) {
        return run(Path::new(&folder));
    }
    let name = format!("yappr-live-{}-{test}", std::process::id());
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

/// Hears a tone. The cable is pulled when told to.
struct Tone {
    pulled: Arc<Mutex<Option<OnLost>>>,
    running: Option<(Sender<()>, std::thread::JoinHandle<()>)>,
}

impl Microphone for Tone {
    fn start(
        &mut self,
        _: Option<&str>,
        mut on_audio: OnAudio,
        lost: OnLost,
    ) -> anyhow::Result<()> {
        self.stop();
        *self.pulled.lock().unwrap() = Some(lost);
        let (stop, stopped): (_, Receiver<()>) = channel();
        let thread = std::thread::spawn(move || {
            let pause = Duration::from_millis(10);
            while stopped.recv_timeout(pause) == Err(RecvTimeoutError::Timeout) {
                on_audio(&[0.1; 160]);
            }
        });
        self.running = Some((stop, thread));
        Ok(())
    }

    fn stop(&mut self) {
        if let Some((stop, thread)) = self.running.take() {
            drop(stop);
            let _ = thread.join();
        }
    }
}

struct Cursor(Sender<String>);

impl Inserter for Cursor {
    fn insert(&mut self, text: &str, _: &Way) -> Outcome {
        self.0.send(text.to_owned()).unwrap();
        Outcome::Inserted
    }
}

#[derive(Clone, Copy, PartialEq)]
enum How {
    Well,
    Fails,
    Crashes,
}

/// Mumbles while someone speaks, and understands them at the end.
#[derive(Clone)]
struct Along(How, Arc<Mutex<Vec<String>>>);

impl Engine for Along {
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
        self.1.lock().unwrap().push("transcribe".into());
        // Long enough to look at it.
        for _ in 0..30 {
            if cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(Some("the text".into()))
    }
    fn follow(&mut self, _: &str, _: &[String], ear: &mut dyn Ear) -> Result<(), EngineError> {
        self.1.lock().unwrap().push("follow".into());
        let mut said = String::new();
        while ear.listen().is_some() {
            said += " mumble";
            ear.heard(Words::new(&said, &said));
            match self.0 {
                How::Well => {}
                How::Fails => return Err(EngineError::Failed("as asked".into())),
                How::Crashes => panic!("the engine crashed"),
            }
        }
        Ok(())
    }
    fn unload(&mut self) {}
    fn measure(&mut self, _: &str, _: &CancelToken) -> Result<(), EngineError> {
        Ok(())
    }
}

struct Desk {
    app: App,
    paths: Paths,
    typed: Receiver<String>,
    did: Arc<Mutex<Vec<String>>>,
    pulled: Arc<Mutex<Option<OnLost>>>,
}

impl Desk {
    fn new(folder: &Path, how: How, change: impl FnOnce(&mut Settings)) -> Self {
        let paths = Paths::under(folder);
        paths.create().unwrap();
        fs::create_dir_all(&paths.runtime).unwrap();
        let mut settings = Settings {
            setup_done: true,
            model: Some(MODEL.into()),
            ..Default::default()
        };
        change(&mut settings);
        settings.save(&paths.settings()).unwrap();
        // Counts as installed.
        for model in [MODEL, "whisper-tiny.en"] {
            let model = catalog().get(model).unwrap();
            let store = Store::new(paths.models(), MODEL_HOST);
            fs::create_dir_all(paths.models()).unwrap();
            let file = fs::File::create(store.path(model)).unwrap();
            file.set_len(model.file().size).unwrap();
        }
        let did = Arc::<Mutex<Vec<String>>>::default();
        let pulled = Arc::<Mutex<Option<OnLost>>>::default();
        let (tx, typed) = channel();
        let app = App::start(Parts {
            about: about_this_computer(),
            paths: paths.clone(),
            microphone: Box::new(Tone {
                pulled: pulled.clone(),
                running: None,
            }),
            inserter: Box::new(Cursor(tx)),
            players: Box::new(Nothing),
            engine: Some(always(Along(how, did.clone()))),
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
        Self {
            app,
            paths,
            typed,
            did,
            pulled,
        }
    }

    fn press(&self, key: &Key) {
        ipc::send(&self.paths, key, |_| {}).unwrap();
    }

    fn until(&self, what: &str, mut check: impl FnMut() -> bool) {
        let started = Instant::now();
        while !check() {
            let view = self.app.view();
            assert!(
                started.elapsed().as_secs() < 10,
                "waited for {what}: {:?}, {:?}, {:?}",
                view.phase,
                view.live,
                view.notice
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn shown(&self) -> Option<String> {
        self.app.view().live.as_ref().map(Words::all)
    }

    fn until_shown(&self) {
        self.until("words", || {
            self.shown().is_some_and(|w| w.contains("mumble"))
        });
    }

    #[track_caller]
    fn until_typed(&self) {
        let text = self.typed.recv_timeout(Duration::from_secs(10));
        assert_eq!(text.unwrap(), "the text");
        self.until("the end", || {
            self.app.view().phase == Phase::Idle && self.shown().is_none()
        });
        assert!(self.typed.try_recv().is_err(), "it was typed twice");
    }

    fn times(&self, what: &str) -> usize {
        let did = self.did.lock().unwrap();
        did.iter().filter(|d| *d == what).count()
    }

    fn texts(&self) -> Vec<Option<String>> {
        let list = self.app.history(|h| h.list("", 100).unwrap());
        list.into_iter().map(|e| e.text).collect()
    }
}

/// Every file below a folder that has these words in it.
fn files_with(folder: &Path, words: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            found.extend(files_with(&path, words));
        } else if kind.is_file() && !path.starts_with(folder.join("models")) {
            let bytes = fs::read(&path).unwrap_or_default();
            if bytes.windows(words.len()).any(|w| w == words.as_bytes()) {
                found.push(path);
            }
        }
    }
    found
}

#[test]
fn words_are_shown_while_speaking_and_nothing_else_changes() {
    alone(
        "words_are_shown_while_speaking_and_nothing_else_changes",
        |folder| {
            let desk = Desk::new(folder, How::Well, |_| {});
            for n in 1..=2 {
                desk.press(&Key::Start);
                desk.until_shown();
                assert_eq!(desk.app.view().phase, Phase::Recording);
                assert!(desk.typed.try_recv().is_err());
                desk.press(&Key::Stop);
                desk.until("the engine", || {
                    desk.app.view().phase == Phase::Transcribing && desk.times("transcribe") == n
                });
                assert!(desk.shown().is_some(), "they stay until the text is there");
                desk.until_typed();
                desk.until("the history", || desk.texts().len() == n);
            }
            assert_eq!(desk.texts(), vec![Some("the text".to_owned()); 2]);
            assert_eq!(files_with(folder, "mumble"), Vec::<PathBuf>::new());
        },
    );
}

#[test]
fn cancelling_takes_the_words_away() {
    alone("cancelling_takes_the_words_away", |folder| {
        let desk = Desk::new(folder, How::Well, |_| {});
        desk.press(&Key::Start);
        desk.until_shown();
        desk.press(&Key::Cancel);
        desk.until("a clean slate", || {
            desk.app.view().phase == Phase::Idle && desk.shown().is_none()
        });
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(desk.shown(), None);
        assert!(desk.typed.try_recv().is_err());
        assert_eq!(desk.times("transcribe"), 0);
        // The next one works as ever.
        desk.press(&Key::Start);
        desk.until_shown();
        desk.press(&Key::Stop);
        desk.until_typed();
    });
}

fn without_live_text(test: &str, change: fn(&mut Settings)) {
    alone(test, |folder| {
        let desk = Desk::new(folder, How::Well, change);
        desk.press(&Key::Start);
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(desk.shown(), None);
        desk.press(&Key::Stop);
        desk.until_typed();
        assert_eq!(desk.times("follow"), 0);
    });
}

#[test]
fn it_can_be_switched_off() {
    without_live_text("it_can_be_switched_off", |s| s.dictation.live_text = false);
}

#[test]
fn without_the_overlay_nobody_would_see_it() {
    without_live_text("without_the_overlay_nobody_would_see_it", |s| {
        s.dictation.overlay = false;
    });
}

#[test]
fn most_models_cant_do_it() {
    without_live_text("most_models_cant_do_it", |s| {
        s.model = Some("whisper-tiny.en".into());
    });
}

#[test]
fn a_desktop_without_the_overlay_doesnt_work_for_nothing() {
    alone(
        "a_desktop_without_the_overlay_doesnt_work_for_nothing",
        |folder| {
            let desk = Desk::new(folder, How::Well, |_| {});
            desk.app.act(Do::NoPill);
            desk.press(&Key::Start);
            std::thread::sleep(Duration::from_millis(700));
            desk.press(&Key::Stop);
            desk.until_typed();
            assert_eq!(desk.times("follow"), 0);
        },
    );
}

fn broken_live_text(test: &str, how: How) {
    alone(test, |folder| {
        let desk = Desk::new(folder, how, |_| {});
        for _ in 0..3 {
            desk.press(&Key::Start);
            std::thread::sleep(Duration::from_millis(700));
            assert_eq!(desk.app.view().phase, Phase::Recording);
            assert_eq!(desk.shown(), None, "it went away quietly");
            assert_eq!(desk.app.view().notice, None);
            desk.press(&Key::Stop);
            desk.until_typed();
        }
        desk.until("the history", || desk.texts().len() == 3);
        assert_eq!(desk.times("follow"), 2, "it isn't tried forever");
    });
}

#[test]
fn live_text_that_fails_goes_away() {
    broken_live_text("live_text_that_fails_goes_away", How::Fails);
}

#[test]
fn live_text_that_crashes_goes_away() {
    broken_live_text("live_text_that_crashes_goes_away", How::Crashes);
}

#[test]
fn a_microphone_that_is_pulled_out_keeps_what_was_said() {
    alone(
        "a_microphone_that_is_pulled_out_keeps_what_was_said",
        |folder| {
            let desk = Desk::new(folder, How::Well, |_| {});
            desk.press(&Key::Start);
            desk.until_shown();
            let lost = desk.pulled.lock().unwrap().take().unwrap();
            lost();
            desk.until_typed();
            desk.until("the history", || desk.texts().len() == 1);
        },
    );
}

#[test]
fn another_model_while_speaking_loses_nothing() {
    alone("another_model_while_speaking_loses_nothing", |folder| {
        let desk = Desk::new(folder, How::Well, |_| {});
        desk.press(&Key::Start);
        desk.until_shown();
        desk.app
            .change(|s| s.model = Some("whisper-tiny.en".into()));
        desk.until("no more words", || desk.shown().is_none());
        assert_eq!(desk.app.view().phase, Phase::Recording);
        desk.press(&Key::Stop);
        desk.until_typed();
    });
}

#[test]
fn quitting_while_words_are_shown_keeps_the_recording() {
    alone(
        "quitting_while_words_are_shown_keeps_the_recording",
        |folder| {
            let desk = Desk::new(folder, How::Well, |_| {});
            desk.press(&Key::Start);
            desk.until_shown();
            desk.app.act(Do::Quit);
            desk.until("quitting", || desk.app.view().quitting);
            std::thread::sleep(Duration::from_millis(200));
            // Both go away with the process.
            fs::remove_file(desk.paths.socket()).unwrap();
            fs::remove_file(desk.paths.lock()).unwrap();
            drop(desk);
            let next = Desk::new(folder, How::Well, |_| {});
            let kept = next.app.history(|h| h.list("", 100).unwrap());
            assert_eq!(kept.len(), 1, "{kept:?}");
            assert!(kept[0].has_recording && kept[0].text.is_none());
            assert_eq!(files_with(folder, "mumble"), Vec::<PathBuf>::new());
        },
    );
}

#[test]
fn a_computer_that_steps_in_shows_the_words_too() {
    alone("a_computer_that_steps_in_shows_the_words_too", |folder| {
        let paths = Paths::under(folder);
        paths.create().unwrap();
        fs::create_dir_all(paths.identity()).unwrap();
        let server = Server {
            id: "other".into(),
            name: "desktop".into(),
            kind: Kind::Computer,
            addresses: vec!["127.0.0.1:1".into()],
            fingerprint: "00".repeat(32),
            credentials: Credentials {
                client: "me".into(),
                token: "secret".into(),
            },
        };
        let servers = Servers::load(&paths.identity()).unwrap();
        servers.put(server).unwrap();
        let desk = Desk::new(folder, How::Well, |s| {
            s.computers.order = vec![Who::Computer("other".into()), Who::Here];
        });
        desk.until("the connection to fail", || {
            desk.app.view().stepping_in() == Some(Who::Here)
        });
        desk.press(&Key::Start);
        desk.until_shown();
        desk.press(&Key::Stop);
        desk.until_typed();
    });
}
