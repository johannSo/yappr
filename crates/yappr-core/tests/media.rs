//! What the hub does about music and videos, where the command line can't
//! reach it.

use std::{
    process::Command,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use yappr_core::{
    app::{App, Do, Parts},
    clean_up,
    handy::Places,
    insert::{Inserter, Outcome, Way},
    ipc::{self, Command as Key, Listener},
    media::{Id, News, Players, Status, Tell},
    net::{identity::about_this_computer, reach::Reach},
    paths::Paths,
    recorder::FileMicrophone,
    worker::fake::{Fixed, always},
};

/// One song, and what it was told.
#[derive(Default, Clone)]
struct Music(Arc<Mutex<Vec<&'static str>>>, Option<Tell>);

impl Players for Music {
    fn start(&mut self, tell: Tell) {
        self.1 = Some(tell);
    }
    fn look(&mut self) {
        self.1
            .as_ref()
            .unwrap()
            .news(News::Plays(Id("music".into())));
    }
    fn ask(&mut self, player: &Id) {
        let news = News::Is(player.clone(), Status::Paused);
        self.1.as_ref().unwrap().news(news);
    }
    fn pause(&mut self, _: &Id) {
        self.0.lock().unwrap().push("pause");
    }
    fn play(&mut self, _: &Id) {
        self.0.lock().unwrap().push("play");
    }
}

impl Music {
    #[track_caller]
    fn until_told(&self, told: &[&str]) {
        let started = Instant::now();
        while *self.0.lock().unwrap() != told {
            let now = self.0.lock().unwrap().clone();
            assert!(started.elapsed().as_secs() < 10, "{now:?}, not {told:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

struct Nowhere;

impl Inserter for Nowhere {
    fn insert(&mut self, _: &str, _: &Way) -> Outcome {
        Outcome::Inserted
    }
}

#[test]
fn turning_it_off_or_losing_the_desktop_brings_the_music_back_at_once() {
    // Starting the app looks for an old autostart entry, so this has to run
    // where the real one can't be found.
    const FOLDER: &str = "YAPPR_TEST_HUB_FOLDER";
    let Some(folder) = std::env::var_os(FOLDER) else {
        let folder = std::env::temp_dir().join(format!("yappr-hub-{}", std::process::id()));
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
    let speech = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/speech/jfk.wav");
    let paths = Paths::under(std::path::Path::new(&folder));
    let music = Music::default();
    let app = App::start(Parts {
        about: about_this_computer(),
        paths: paths.clone(),
        microphone: Box::new(FileMicrophone::new(speech.into())),
        inserter: Box::new(Nowhere),
        players: Box::new(music.clone()),
        engine: Some(always(Fixed::new("Words.", Duration::ZERO))),
        clean_up: Box::new(clean_up::Helper::new("no-helper".into())),
        model_host: "http://127.0.0.1:9".into(),
        updater: None,
        reach: Reach::default(),
        handy: Places::from_env(),
    })
    .unwrap();
    let listener = Listener::bind(&paths).unwrap().unwrap();
    let commands = app.clone();
    std::thread::spawn(move || listener.serve(|c, a| commands.command(c, a)));
    let press = |key: Key| ipc::send(&paths, &key, |_| {}).unwrap();

    app.change(|s| s.dictation.pause_media = true);
    press(Key::Start);
    music.until_told(&["pause"]);
    app.change(|s| s.dictation.pause_media = false);
    music.until_told(&["pause", "play"]);
    // Turned on again too late for this recording, and off for the next.
    app.change(|s| s.dictation.pause_media = true);
    press(Key::Cancel);
    app.change(|s| s.dictation.pause_media = false);
    press(Key::Start);
    press(Key::Cancel);
    std::thread::sleep(Duration::from_millis(200));
    music.until_told(&["pause", "play"]);

    app.change(|s| s.dictation.pause_media = true);
    press(Key::Start);
    music.until_told(&["pause", "play", "pause"]);
    app.act(Do::LetPlay);
    music.until_told(&["pause", "play", "pause", "play"]);
    press(Key::Cancel);
    app.act(Do::Quit);
    std::thread::sleep(Duration::from_millis(200));
    music.until_told(&["pause", "play", "pause", "play"]);
}
