//! Taking over from Handy, through the running app. The only test in this
//! file, because it changes variables that the whole process shares.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use yappr_core::{
    app::{App, Do, Parts},
    catalog::catalog,
    clean_up,
    handy::{Places, Report, Stage},
    insert::{Inserter, Outcome, Way},
    media::Bus,
    net::{identity::about_this_computer, reach::Reach},
    paths::Paths,
    recorder::FileMicrophone,
    settings::{Press, Settings},
    worker::fake::{Fixed, always},
};

struct Nowhere;

impl Inserter for Nowhere {
    fn insert(&mut self, _: &str, _: &Way) -> Outcome {
        Outcome::Inserted
    }
}

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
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

fn start(root: &Path) -> App {
    App::start(Parts {
        about: about_this_computer(),
        paths: Paths::under(root),
        microphone: Box::new(FileMicrophone::default()),
        inserter: Box::new(Nowhere),
        players: Box::new(Bus::default()),
        engine: Some(always(Fixed::new("words", Duration::ZERO))),
        clean_up: Box::new(clean_up::Helper::new("no-helper".into())),
        model_host: "http://127.0.0.1:1".into(),
        updater: None,
        reach: Reach::default(),
        handy: Places::from_env(),
    })
    .unwrap()
}

fn take_over(app: &App) -> Report {
    app.act(Do::TakeOver { settings: true });
    // The report of an earlier one goes away first.
    until("the end", || match &app.view().handy.stage {
        Stage::Done(report) => Some(report.clone()),
        _ => None,
    })
}

/// Something with the size of a model, but not its contents.
fn pretend_model(folder: &Path, id: &str) {
    let file = catalog().get(id).unwrap().file();
    let pretended = fs::File::create(folder.join(&file.filename)).unwrap();
    pretended.set_len(file.size).unwrap();
}

#[test]
fn settings_move_in_when_asked_and_the_old_ones_are_kept() {
    let temp = Temp(std::env::temp_dir().join(format!("yappr-handy-{}", std::process::id())));
    let root = &temp.0;
    let handy = root.join("share/com.pais.handy");
    let models = handy.join("models");
    fs::create_dir_all(&models).unwrap();
    // Nothing of the real desktop may be reached or changed.
    for (name, value) in [
        ("HOME", root.join("home")),
        ("XDG_DATA_HOME", root.join("share")),
        ("XDG_CONFIG_HOME", root.join("home/.config")),
        ("XDG_RUNTIME_DIR", root.join("run")),
        ("HF_HOME", root.join("hf")),
        ("PATH", root.join("no-programs")),
    ] {
        // SAFETY: the only test here, and no other thread has started yet.
        unsafe { std::env::set_var(name, value) };
    }
    let paths = Paths::under(root);
    fs::create_dir_all(&paths.runtime).unwrap();
    fs::create_dir_all(&paths.config).unwrap();
    let file = handy.join("settings_store.json");
    let theirs = r#"{"settings": {"spoken_languages": ["de", "en"], "custom_words": ["Hyprland"],
        "shortcut_activation": "toggle", "model_unload_timeout": "min2",
        "selected_model": "handy-computer/whisper-tiny.en-gguf/whisper-tiny.en-Q8_0.gguf",
        "post_process_api_keys": {"openai": "sk-secret"}}}"#;
    fs::write(&file, theirs).unwrap();
    let mut mine = Settings {
        setup_done: true,
        languages: vec!["pl".into()],
        ..Default::default()
    };
    mine.vocabulary.terms = vec!["Yappr".into()];
    mine.save(&paths.settings()).unwrap();
    let before = fs::read_to_string(paths.settings()).unwrap();

    let app = start(root);
    let found = until("Handy", || app.view().handy.found.clone());
    assert!(found.settings && found.models.is_empty());
    assert_eq!(app.view().settings, mine, "nothing happens without asking");

    let report = take_over(&app);
    assert!(!report.settings.is_empty() && report.models.is_empty());
    let view = app.view();
    assert_eq!(view.settings.languages, ["de", "en"]);
    assert_eq!(view.settings.vocabulary.terms, ["Yappr", "Hyprland"]);
    assert_eq!(view.settings.dictation.press, Press::Once);
    assert_eq!(view.settings.dictation.unload_model_after_seconds, 120);
    assert_eq!(view.settings.model, None, "it isn't here");
    let backup = paths.config.join("settings.toml.before-handy");
    assert_eq!(fs::read_to_string(&backup).unwrap(), before);
    let now = fs::read_to_string(paths.settings()).unwrap();
    assert!(now.contains("Hyprland") && !now.contains("sk-secret"));

    // A file that only looks like a model isn't used.
    pretend_model(&models, "whisper-tiny.en");
    app.change(|s| s.languages = vec!["fr".into()]);
    app.act(Do::TakeOver { settings: false });
    let report = until("the second report", || match &app.view().handy.stage {
        Stage::Done(report) if report.settings.is_empty() => Some(report.clone()),
        _ => None,
    });
    assert_eq!(report.left.len(), 1);
    assert!(report.left[0].contains("damaged"), "{:?}", report.left);
    assert!(app.view().installed.is_empty());
    assert_eq!(app.view().settings.languages, ["fr"], "only the models");

    // Stopping changes nothing.
    pretend_model(&models, "whisper-small");
    app.act(Do::TakeOver { settings: true });
    app.act(Do::StopTakingOver);
    until("it to stop", || {
        (app.view().handy.stage == Stage::Idle).then_some(())
    });
    assert_eq!(app.view().settings.languages, ["fr"]);
    assert_eq!(fs::read_dir(paths.models()).unwrap().count(), 0);

    assert_eq!(fs::read_to_string(&file).unwrap(), theirs);
    app.act(Do::Quit);
    until("the end", || app.view().quitting.then_some(()));
}
