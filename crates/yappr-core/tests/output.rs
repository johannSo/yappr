//! "Try again" in the history, which the command line can't reach. The text
//! comes out the way it would have at the cursor.

use std::{
    path::Path,
    process::Command,
    time::{Duration, Instant},
};
use yappr_core::{
    app::{App, Do, Parts},
    catalog::catalog,
    clean_up,
    handy::Places,
    history::History,
    insert::{Inserter, Outcome, Way},
    media::Bus,
    net::{identity::about_this_computer, reach::Reach},
    paths::Paths,
    recorder::FileMicrophone,
    settings::{FullStop, Letters, Settings},
    worker::fake::{Fixed, always},
};

struct Nowhere;

impl Inserter for Nowhere {
    fn insert(&mut self, _: &str, _: &Way) -> Outcome {
        panic!("this text belongs in the history")
    }
}

#[test]
fn trying_again_gives_the_text_the_way_you_like_it() {
    // Starting the app looks for an old autostart entry, so this has to run
    // where the real one can't be found.
    const FOLDER: &str = "YAPPR_TEST_HUB_FOLDER";
    let Some(folder) = std::env::var_os(FOLDER) else {
        let folder = std::env::temp_dir().join(format!("yappr-output-{}", std::process::id()));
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
    let paths = Paths::under(Path::new(&folder));
    paths.create().unwrap();
    // Something with the size of a model, but not its contents.
    let model = catalog().get("whisper-tiny.en").unwrap();
    std::fs::create_dir_all(paths.models()).unwrap();
    let file = std::fs::File::create(paths.models().join(&model.file().filename)).unwrap();
    file.set_len(model.file().size).unwrap();
    let mut settings = Settings {
        setup_done: true,
        languages: vec!["en".into()],
        model: Some(model.id.clone()),
        ..Settings::default()
    };
    settings.output.leave_out = true;
    settings.output.letters = Letters::CapitalStart;
    settings.output.full_stop = FullStop::Always;
    settings.save(&paths.settings()).unwrap();
    let failed = History::open(&paths)
        .unwrap()
        .add_failed(1, &[0.1; 16_000], "it was off")
        .unwrap();

    let app = App::start(Parts {
        about: about_this_computer(),
        paths,
        microphone: Box::new(FileMicrophone::default()),
        inserter: Box::new(Nowhere),
        players: Box::new(Bus::default()),
        engine: Some(always(Fixed::new("uh, call Ada", Duration::ZERO))),
        clean_up: Box::new(clean_up::Helper::new("no-helper".into())),
        model_host: "http://127.0.0.1:9".into(),
        updater: None,
        handy: Places::default(),
        reach: Reach::default(),
    })
    .unwrap();
    app.act(Do::Retry {
        entry: failed,
        here: false,
    });
    let started = Instant::now();
    let text = loop {
        let entry = app.history(|h| h.get(failed)).unwrap().unwrap();
        if let Some(text) = entry.text {
            break text;
        }
        assert!(started.elapsed().as_secs() < 20, "{:?}", entry.problem);
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(text, "Call Ada.");
}
