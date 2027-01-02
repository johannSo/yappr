//! Spoken symbols and numbers when a failed recording is tried again, which
//! the command line can't do.

use std::{
    process::Command,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use yappr_core::{
    app::{App, Do, Parts},
    catalog::catalog,
    clean_up,
    engine::{CancelToken, EngineError},
    handy::Places,
    history::History,
    insert::{Inserter, Outcome, Way},
    media::{Id, Players, Tell},
    net::{identity::about_this_computer, reach::Reach},
    paths::Paths,
    recorder::FileMicrophone,
    settings::{Numbers, Settings},
    worker::{Engine, fake::always},
};

const SAID: &str = "Hello. New line. We need three chairs.";
const WRITTEN: &str = "Hello.\nWe need 3 chairs.";

#[derive(Clone)]
struct Says(&'static str);

impl Engine for Says {
    fn load(&mut self, _: &str) -> Result<(), EngineError> {
        Ok(())
    }
    fn transcribe(
        &mut self,
        _: &str,
        _: &[f32],
        _: &[String],
        _: &CancelToken,
    ) -> Result<Option<String>, EngineError> {
        Ok(Some(self.0.to_owned()))
    }
    fn unload(&mut self) {}
    fn measure(&mut self, _: &str, _: &CancelToken) -> Result<(), EngineError> {
        Ok(())
    }
}

#[derive(Default, Clone)]
struct Paper(Arc<Mutex<String>>);

impl Inserter for Paper {
    fn insert(&mut self, text: &str, _: &Way) -> Outcome {
        self.0.lock().unwrap().push_str(text);
        Outcome::Inserted
    }
}

struct Silence;

impl Players for Silence {
    fn start(&mut self, _: Tell) {}
    fn look(&mut self) {}
    fn ask(&mut self, _: &Id) {}
    fn pause(&mut self, _: &Id) {}
    fn play(&mut self, _: &Id) {}
}

#[track_caller]
fn until(what: &str, mut check: impl FnMut() -> bool) {
    let started = Instant::now();
    while !check() {
        assert!(started.elapsed().as_secs() < 20, "waited for: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn trying_again_writes_symbols_and_numbers_too() {
    // Starting the app looks for an old autostart entry, so this has to run
    // where the real one can't be found.
    const FOLDER: &str = "YAPPR_TEST_HUB_FOLDER";
    let Some(folder) = std::env::var_os(FOLDER) else {
        let folder = std::env::temp_dir().join(format!("yappr-spoken-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .env_clear()
            .env("PATH", &folder)
            .env("HOME", &folder)
            .env(FOLDER, &folder)
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&folder);
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{said}");
        return;
    };
    let paths = Paths::under(std::path::Path::new(&folder));
    paths.create().unwrap();
    let model = catalog().get("whisper-tiny.en").unwrap();
    std::fs::create_dir_all(paths.models()).unwrap();
    let file = std::fs::File::create(paths.models().join(&model.file().filename)).unwrap();
    file.set_len(model.file().size).unwrap();
    let mut settings = Settings {
        setup_done: true,
        languages: vec!["en".into()],
        model: Some(model.id.clone()),
        ..Default::default()
    };
    settings.dictation.spoken_symbols = true;
    settings.dictation.numbers = Numbers::Digits;
    settings.save(&paths.settings()).unwrap();
    let failed = || {
        let history = History::open(&paths).unwrap();
        history.add_failed(1, &[0.5; 16_000], "off").unwrap()
    };
    let paper = Paper::default();
    let app = App::start(Parts {
        about: about_this_computer(),
        paths: paths.clone(),
        microphone: Box::new(FileMicrophone::default()),
        inserter: Box::new(paper.clone()),
        players: Box::new(Silence),
        engine: Some(always(Says(SAID))),
        clean_up: Box::new(clean_up::Helper::new("no-helper".into())),
        model_host: "http://127.0.0.1:9".into(),
        updater: None,
        handy: Places::from_env(),
        reach: Reach::default(),
    })
    .unwrap();
    let text = |entry: i64| {
        let history = History::look(&paths).unwrap();
        history.get(entry).unwrap().and_then(|e| e.text)
    };

    let entry = failed();
    app.act(Do::Retry { entry, here: false });
    until("the text in the history", || text(entry).is_some());
    assert_eq!(text(entry).as_deref(), Some(WRITTEN));
    assert_eq!(*paper.0.lock().unwrap(), "");

    let entry = failed();
    app.act(Do::RetryAndInsert { entry });
    until("the text at the cursor", || {
        !paper.0.lock().unwrap().is_empty()
    });
    assert_eq!(*paper.0.lock().unwrap(), WRITTEN);
    assert_eq!(text(entry).as_deref(), Some(WRITTEN));
    app.act(Do::Quit);
}
