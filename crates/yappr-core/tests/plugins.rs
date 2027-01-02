//! What the hub does with plugins where the command line can't reach it:
//! trying again, and what the window is told.

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    process::Command,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use yappr_core::{
    app::{App, Do, Parts},
    clean_up,
    handy::Places,
    history::History,
    insert::{Inserter, Outcome, Way},
    media::{Id, Players, Tell},
    net::{identity::about_this_computer, reach::Reach},
    paths::Paths,
    plugins::Problem,
    recorder::FileMicrophone,
    settings::Settings,
    view::Notice,
    worker::fake::{Fixed, always},
};

struct Silence;

impl Players for Silence {
    fn start(&mut self, _: Tell) {}
    fn look(&mut self) {}
    fn ask(&mut self, _: &Id) {}
    fn pause(&mut self, _: &Id) {}
    fn play(&mut self, _: &Id) {}
}

#[derive(Clone, Default)]
struct Typed(Arc<Mutex<Vec<String>>>);

impl Inserter for Typed {
    fn insert(&mut self, text: &str, _: &Way) -> Outcome {
        self.0.lock().unwrap().push(text.to_owned());
        Outcome::Inserted
    }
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
fn trying_again_goes_through_the_plugins_and_the_window_hears_of_failures() {
    // Starting the app looks for an old autostart entry, so this has to run
    // where the real one can't be found.
    const FOLDER: &str = "YAPPR_TEST_HUB_FOLDER";
    let Some(folder) = std::env::var_os(FOLDER) else {
        let folder = std::env::temp_dir().join(format!("yappr-plugins-{}", std::process::id()));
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
    let paths = Paths::under(std::path::Path::new(&folder));
    paths.create().unwrap();
    let mut settings = Settings {
        model: Some("whisper-tiny.en".into()),
        ..Settings::default()
    };
    settings.plugins.on = vec!["lines".into(), "bad".into()];
    settings.save(&paths.settings()).unwrap();
    let write = |name: &str, script: &str| {
        let file = paths.plugins().join(name);
        fs::create_dir_all(paths.plugins()).unwrap();
        fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    };
    write(
        "lines",
        "echo x >>runs; read -r text; echo \"$text\"; echo more",
    );
    write("bad", "exit 1");

    let speech = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/speech/jfk.wav");
    let sound = yappr_core::audio::read_wav(speech.as_ref()).unwrap();
    let entries = {
        let history = History::open(&paths).unwrap();
        [1, 2].map(|n| history.add_failed(n, &sound[..16_000], "no").unwrap())
    };
    let typed = Typed::default();
    let app = App::start(Parts {
        about: about_this_computer(),
        paths: paths.clone(),
        microphone: Box::new(FileMicrophone::new(speech.into())),
        inserter: Box::new(typed.clone()),
        players: Box::new(Silence),
        engine: Some(always(Fixed::new("Words.\n", Duration::ZERO))),
        clean_up: Box::new(clean_up::Helper::new("no-helper".into())),
        model_host: "http://127.0.0.1:9".into(),
        updater: None,
        handy: Places::from_env(),
        reach: Reach::default(),
    })
    .unwrap();
    let entry = |id| app.history(|h| h.get(id)).unwrap().unwrap();

    // "Try again" only changes the history.
    app.act(Do::Retry {
        entry: entries[0],
        here: false,
    });
    until("the text in the history", || {
        entry(entries[0]).text.is_some()
    });
    let first = entry(entries[0]);
    assert_eq!(first.text.as_deref(), Some("Words.\nmore\n"));
    assert_eq!(first.original.as_deref(), Some("Words.\n"));
    until("the end of trying", || app.view().retrying.is_empty());
    assert!(typed.0.lock().unwrap().is_empty());
    let trouble = app.view().plugins.troubles.clone();
    assert_eq!(trouble.len(), 1);
    assert_eq!(
        (trouble[0].name.as_str(), trouble[0].problem),
        ("bad", Problem::Failed)
    );
    assert_eq!(
        app.view().notice,
        Some(Notice::Plugin(trouble[0].clone(), 0))
    );

    // "Retry" on the pill also types it, without line breaks.
    write(
        "bad",
        "read -r text; echo \"$text\"; read -r text; echo two",
    );
    app.act(Do::RetryAndInsert { entry: entries[1] });
    until("the typed text", || !typed.0.lock().unwrap().is_empty());
    assert_eq!(*typed.0.lock().unwrap(), ["Words. two"]);
    let second = entry(entries[1]);
    assert_eq!(second.text.as_deref(), Some("Words.\ntwo\n"));
    assert_eq!(second.original.as_deref(), Some("Words.\n"));
    until("the plugin to be fine again", || {
        app.view().plugins.troubles.is_empty()
    });
    let runs = fs::read_to_string(paths.plugins().join("runs")).unwrap();
    assert_eq!(runs, "x\nx\n", "once for each text");

    // The window sees what is in the folder.
    assert_eq!(app.view().plugins.found, None);
    app.act(Do::LookAtPlugins);
    until("the list", || app.view().plugins.found.is_some());
    let found = app.view().plugins.found.clone().unwrap();
    let names: Vec<_> = found.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["bad", "lines"]);
    app.act(Do::Quit);
    until("the end", || app.view().quitting);
}
