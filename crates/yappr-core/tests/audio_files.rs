//! What the hub does with a file that someone drops onto the window.

use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use yappr_core::{
    app::{App, Do, Parts},
    audio,
    catalog::catalog,
    clean_up,
    handy::Places,
    insert::{Inserter, Outcome, Way},
    ipc::{self, Command as Key, Listener},
    media::{Id, Players, Tell},
    net::{identity::about_this_computer, reach::Reach},
    paths::Paths,
    recorder::FileMicrophone,
    view::{File, FileStage},
    worker::fake::{Fixed, always},
};

const MODEL: &str = "whisper-tiny.en";

struct Nobody;

impl Players for Nobody {
    fn start(&mut self, _: Tell) {}
    fn look(&mut self) {}
    fn ask(&mut self, _: &Id) {}
    fn pause(&mut self, _: &Id) {}
    fn play(&mut self, _: &Id) {}
}

/// Everything typed at the cursor.
#[derive(Clone, Default)]
struct Cursor(Arc<Mutex<Vec<String>>>);

impl Inserter for Cursor {
    fn insert(&mut self, text: &str, _: &Way) -> Outcome {
        self.0.lock().unwrap().push(text.to_owned());
        Outcome::Inserted
    }
}

struct Computer {
    app: App,
    paths: Paths,
    folder: PathBuf,
    cursor: Cursor,
    /// What the engine was told.
    engine: Arc<Mutex<Vec<String>>>,
}

fn sample(name: &str) -> PathBuf {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/files");
    Path::new(folder).join(name)
}

fn speech() -> PathBuf {
    concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/speech/jfk.wav").into()
}

/// Starting the app looks for an old autostart entry, so each test has to run
/// where the real one can't be found: in a process of its own.
fn with(name: &str, hears: &str, takes: Duration, test: impl FnOnce(Computer)) {
    const FOLDER: &str = "YAPPR_TEST_HUB_FOLDER";
    let Some(folder) = std::env::var_os(FOLDER) else {
        let folder = std::env::temp_dir().join(format!("yappr-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name])
            .env_clear()
            .env("PATH", &folder)
            .env("HOME", &folder)
            .env(FOLDER, &folder)
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&folder);
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{said}");
        assert!(said.contains("1 passed"), "{said}");
        return;
    };
    let folder = PathBuf::from(folder);
    let paths = Paths::under(&folder);
    paths.create().unwrap();
    std::fs::create_dir_all(&paths.runtime).unwrap();
    let settings = format!(
        "setup_done = true\nlanguages = [\"en\"]\nmodel = \"{MODEL}\"\n\
         [[vocabulary.replacements]]\nfrom = \"yapper\"\nto = \"Yappr\"\n"
    );
    std::fs::write(paths.settings(), settings).unwrap();
    // Something in the place of an installed model.
    let model = catalog().get(MODEL).unwrap().file();
    let file = std::fs::File::create(paths.models().join(&model.filename)).unwrap();
    file.set_len(model.size).unwrap();

    let engine = Fixed::new(hears, takes);
    let log = engine.log.clone();
    let cursor = Cursor::default();
    let app = App::start(Parts {
        about: about_this_computer(),
        paths: paths.clone(),
        microphone: Box::new(FileMicrophone::new(speech())),
        inserter: Box::new(cursor.clone()),
        players: Box::new(Nobody),
        engine: Some(always(engine)),
        clean_up: Box::new(clean_up::Helper::new("no-helper".into())),
        model_host: "http://127.0.0.1:9".into(),
        updater: None,
        handy: Places::from_env(),
        reach: Reach::default(),
    })
    .unwrap();
    let listener = Listener::bind(&paths).unwrap().unwrap();
    let commands = app.clone();
    std::thread::spawn(move || listener.serve(|c, a| commands.command(c, a)));
    test(Computer {
        app,
        paths,
        folder,
        cursor,
        engine: log,
    });
}

impl Computer {
    fn press(&self, key: Key) {
        ipc::send(&self.paths, &key, |_| {}).unwrap();
    }

    #[track_caller]
    fn until<T>(&self, what: &str, mut check: impl FnMut() -> Option<T>) -> T {
        let started = Instant::now();
        loop {
            if let Some(found) = check() {
                return found;
            }
            let file = &self.app.view().file;
            let late = started.elapsed().as_secs() >= 20;
            assert!(!late, "waited for {what}, and the file is {file:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Waits until nobody works on the file any more.
    #[track_caller]
    fn result(&self) -> FileStage {
        self.until("the end of the file", || {
            let file = self.app.view().file.clone();
            file.filter(|f| !f.is_busy()).map(|f| f.stage)
        })
    }

    #[track_caller]
    fn until_transcribing(&self) {
        self.until("the engine", || {
            let log = self.engine.lock().unwrap();
            log.iter()
                .any(|l| l.starts_with("transcribe"))
                .then_some(())
        });
    }

    fn long_file(&self) -> PathBuf {
        let path = self.folder.join("long.wav");
        let once = audio::read_wav(&speech()).unwrap();
        audio::write_wav(&path, &once.repeat(8)).unwrap();
        path
    }

    fn typed(&self) -> Vec<String> {
        self.cursor.0.lock().unwrap().clone()
    }
}

fn done(text: &str) -> FileStage {
    FileStage::Done {
        text: text.into(),
        damaged: false,
    }
}

#[test]
fn the_text_of_a_file_is_in_the_window_and_nowhere_else() {
    let name = "the_text_of_a_file_is_in_the_window_and_nowhere_else";
    with(name, "Someone likes yapper.", Duration::ZERO, |c| {
        c.app.act(Do::OpenFile(sample("whatsapp.ogg")));
        assert_eq!(c.result(), done("Someone likes Yappr."));
        let view = c.app.view();
        assert_eq!(view.file.as_ref().unwrap().name, "whatsapp.ogg");
        std::thread::sleep(Duration::from_millis(100));
        assert!(c.typed().is_empty());
        assert_eq!(c.app.history(|h| h.list("", 10).unwrap()), []);
        assert_eq!(
            std::fs::read_dir(c.paths.recordings()).unwrap().count(),
            0,
            "its sound isn't kept either"
        );
        c.app.act(Do::CloseFile);
        c.until("an empty page", || {
            c.app.view().file.is_none().then_some(())
        });
    });
}

#[test]
fn a_dictation_goes_before_the_rest_of_a_file() {
    let name = "a_dictation_goes_before_the_rest_of_a_file";
    with(name, "Words.", Duration::from_millis(700), |c| {
        c.app.act(Do::OpenFile(c.long_file()));
        c.until_transcribing();
        c.press(Key::Start);
        std::thread::sleep(Duration::from_millis(500));
        c.press(Key::Stop);
        c.until("the dictation", || (c.typed() == ["Words."]).then_some(()));
        let file = c.app.view().file.clone();
        assert!(file.is_some_and(|f| f.is_busy()), "it was first");
        let FileStage::Done { text, damaged } = c.result() else {
            panic!("{:?}", c.app.view().file);
        };
        // One for each piece, although one of them began twice.
        let pieces = text.split(' ').count();
        assert!((3..=6).contains(&pieces) && !damaged, "{text}");
        assert_eq!(c.typed().len(), 1);
        assert_eq!(c.app.history(|h| h.list("", 10).unwrap()).len(), 1);
    });
}

#[test]
fn a_cancelled_file_makes_room_for_the_next() {
    let name = "a_cancelled_file_makes_room_for_the_next";
    with(name, "Words.", Duration::from_millis(600), |c| {
        c.app.act(Do::OpenFile(c.long_file()));
        // Only one at a time.
        c.app.act(Do::OpenFile(sample("speech.mp3")));
        c.until_transcribing();
        assert_eq!(c.app.view().file.as_ref().unwrap().name, "long.wav");
        c.app.act(Do::CloseFile);
        c.app.act(Do::OpenFile(sample("speech.mp3")));
        assert_eq!(c.result(), done("Words."));
        assert_eq!(c.app.view().file.as_ref().unwrap().name, "speech.mp3");
        c.app.act(Do::OpenFile(sample("speech.flac")));
        c.app.act(Do::Quit);
    });
}

#[test]
fn a_file_without_text_says_why() {
    let name = "a_file_without_text_says_why";
    with(name, "Words.", Duration::ZERO, |c| {
        let silent = c.folder.join("silent.wav");
        audio::write_wav(&silent, &[0.; 48_000]).unwrap();
        let picture = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/logo/icon-256.png"
        );
        for (path, wanted) in [
            (silent, "Nobody speaks in this file"),
            (picture.into(), "Yappr can’t read this kind of file"),
            ("/nowhere/voice.ogg".into(), "This file can’t be opened"),
        ] {
            c.app.act(Do::OpenFile(path.clone()));
            let named = path.file_name().unwrap().to_string_lossy().into_owned();
            let file = c.until("the reason", || {
                let file = c.app.view().file.clone();
                file.filter(|f: &File| f.name == named && !f.is_busy())
            });
            let FileStage::Failed { reason, again, .. } = file.stage else {
                panic!("{file:?}");
            };
            assert_eq!((reason.as_str(), again), (wanted, false));
        }
    });
}

#[test]
fn a_file_can_be_tried_again_when_the_model_fails() {
    let name = "a_file_can_be_tried_again_when_the_model_fails";
    with(name, "fail", Duration::from_millis(100), |c| {
        c.app.act(Do::OpenFile(sample("speech.m4a")));
        let failed = c.result();
        assert!(
            matches!(
                &failed,
                FileStage::Failed {
                    again: true,
                    text: None,
                    ..
                }
            ),
            "{failed:?}"
        );
        c.app.act(Do::TryFileAgain);
        c.until("another try", || {
            let file = c.app.view().file.clone();
            file.filter(File::is_busy)
        });
        assert_eq!(c.result(), failed);
        // Nothing of it is in the history, not even as a failed one.
        assert_eq!(c.app.history(|h| h.list("", 10).unwrap()), []);
        assert!(c.typed().is_empty());
    });
}
