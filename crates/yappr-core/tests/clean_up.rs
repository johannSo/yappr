//! Clean-up where the command line can't reach it: trying again, getting the
//! model, and a model that never comes back.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use yappr_core::{
    app::{App, Do, Get, Parts},
    catalog::catalog,
    clean_up::{Kept, Model, SIZE, Trouble},
    handy::Places,
    history::Entry,
    insert::{Inserter, Outcome, Way},
    ipc::{self, Command as Key, Listener},
    media::Bus,
    net::{identity::about_this_computer, protocol::DownloadProblem, reach::Reach},
    paths::Paths,
    recorder::FileMicrophone,
    settings::Settings,
    worker::fake::{Fixed, always},
};

const SAID: &str = "Um, we need a door.";
const CLEAN: &str = "We need a door.";

/// What reached the cursor.
#[derive(Default, Clone)]
struct Cursor(Arc<Mutex<Vec<String>>>);

impl Inserter for Cursor {
    fn insert(&mut self, text: &str, _: &Way) -> Outcome {
        self.0.lock().unwrap().push(text.to_owned());
        Outcome::Inserted
    }
}

/// Answers, until it's told to hang. It doesn't keep to the time then, which
/// the real one always does.
#[derive(Default, Clone)]
struct Pretended {
    hangs: Arc<Mutex<bool>>,
    asked: Arc<Mutex<u32>>,
}

impl Model for Pretended {
    fn prepare(&mut self, _: &Path) {}
    fn answer(&mut self, _: &Path, _: &str, _: Instant) -> Result<String, Trouble> {
        *self.asked.lock().unwrap() += 1;
        while *self.hangs.lock().unwrap() {
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(CLEAN.into())
    }
    fn release(&mut self) {}
}

#[track_caller]
fn until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(started.elapsed().as_secs() < 60, "waited for: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn entry(app: &App, id: i64) -> Entry {
    app.history(|h| h.get(id)).unwrap().unwrap()
}

#[test]
fn trying_again_cleans_up_and_a_model_that_hangs_holds_nobody_up_for_long() {
    // Starting the app looks for an old autostart entry, so this has to run
    // where the real one can't be found.
    const FOLDER: &str = "YAPPR_TEST_HUB_FOLDER";
    let Some(folder) = std::env::var_os(FOLDER) else {
        let folder = std::env::temp_dir().join(format!("yappr-clean-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .env_clear()
            .env("PATH", &folder)
            .env("HOME", &folder)
            .env(FOLDER, &folder)
            .output()
            .unwrap();
        let _ = fs::remove_dir_all(&folder);
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{said}");
        return;
    };
    let paths = Paths::under(&PathBuf::from(folder));
    paths.create().unwrap();
    let mut settings = Settings {
        setup_done: true,
        model: Some("whisper-tiny.en".into()),
        ..Default::default()
    };
    settings.dictation.clean_up = true;
    settings.save(&paths.settings()).unwrap();
    // Both models have the right size, which is all that is looked at here.
    let speech_model = catalog().get("whisper-tiny.en").unwrap().file();
    let pretend_model = |path: &Path, size| fs::File::create(path).unwrap().set_len(size).unwrap();
    fs::create_dir_all(paths.models()).unwrap();
    pretend_model(
        &paths.models().join(&speech_model.filename),
        speech_model.size,
    );
    let (cursor, model) = (Cursor::default(), Pretended::default());
    let speech = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/speech/jfk.wav");
    let app = App::start(Parts {
        about: about_this_computer(),
        paths: paths.clone(),
        microphone: Box::new(FileMicrophone::new(speech.into())),
        inserter: Box::new(cursor.clone()),
        players: Box::new(Bus::default()),
        engine: Some(always(Fixed::new(SAID, Duration::ZERO))),
        clean_up: Box::new(model.clone()),
        model_host: "http://127.0.0.1:1".into(),
        updater: None,
        handy: Places::from_env(),
        reach: Reach::default(),
    })
    .unwrap();
    let listener = Listener::bind(&paths).unwrap().unwrap();
    let commands = app.clone();
    std::thread::spawn(move || listener.serve(|c, a| commands.command(c, a)));
    let press = |key: Key| ipc::send(&paths, &key, |_| {}).unwrap();

    // Nobody answers there.
    assert!(!app.view().clean_up.installed);
    app.act(Do::CleanUp(Get::Model));
    let problem = until("the problem", || {
        app.view().clean_up.download.as_ref()?.problem
    });
    assert_eq!(problem, DownloadProblem::Connection);
    app.act(Do::CleanUp(Get::Nothing));
    until("a clean slate", || {
        app.view().clean_up.download.is_none().then_some(())
    });

    let kept = Kept::new(&paths.models(), "");
    pretend_model(kept.path(), SIZE);
    app.act(Do::CleanUp(Get::Model));
    app.act(Do::CleanUp(Get::Nothing));
    until("the model", || app.view().clean_up.installed.then_some(()));

    let failed = |problem: &str| {
        app.history(|h| h.add_failed(1, &[0.3; 16_000], problem))
            .unwrap()
    };
    let first = failed("no model");
    app.act(Do::Retry {
        entry: first,
        here: true,
    });
    until("the text", || entry(&app, first).text);
    until("the original", || entry(&app, first).original);
    let Entry { text, original, .. } = entry(&app, first);
    assert_eq!(text.as_deref(), Some(CLEAN));
    assert_eq!(original.unwrap(), SAID);
    assert_eq!(*cursor.0.lock().unwrap(), [""; 0]);

    let second = failed("no model");
    app.act(Do::RetryAndInsert { entry: second });
    until("the text", || entry(&app, second).original);
    until("the cursor", || {
        (!cursor.0.lock().unwrap().is_empty()).then_some(())
    });
    assert_eq!(entry(&app, second).text.as_deref(), Some(CLEAN));
    assert_eq!(*cursor.0.lock().unwrap(), [CLEAN]);
    assert_eq!(*model.asked.lock().unwrap(), 2, "each text once");

    *model.hangs.lock().unwrap() = true;
    let started = Instant::now();
    press(Key::Start);
    std::thread::sleep(Duration::from_millis(300));
    press(Key::Stop);
    until("the words", || {
        (cursor.0.lock().unwrap().len() == 2).then_some(())
    });
    let took = started.elapsed();
    assert!(took < Duration::from_secs(20), "{took:?}");
    assert_eq!(cursor.0.lock().unwrap()[1], SAID);

    // Its answer comes too late and must not be inserted as well.
    *model.hangs.lock().unwrap() = false;
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(cursor.0.lock().unwrap().len(), 2);
    let newest = app.history(|h| h.list("", 1)).unwrap().remove(0);
    assert_eq!(
        (newest.text.as_deref(), newest.original),
        (Some(SAID), None)
    );

    app.act(Do::CleanUp(Get::RidOfIt));
    until("the end of the model", || {
        (!app.view().clean_up.installed).then_some(())
    });
    assert!(!kept.path().exists());
}
