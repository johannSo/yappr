//! Stand-ins for hardware, so the finished program can be tested on a machine
//! without a microphone or a desktop:
//!
//! - `YAPPR_TEST_MICROPHONE=speech.wav` plays a file instead of listening.
//! - `YAPPR_TEST_OUTPUT=typed.txt` appends to a file instead of typing.
//!   The screen counts as locked while there is a file next to it that is called
//!   the same with `.locked` at the end.
//! - `YAPPR_TEST_ENGINE=words` always understands the same words, after
//!   `YAPPR_TEST_ENGINE_SECONDS`.
//! - `YAPPR_TEST_CLEAN_UP=program` starts this program instead of the helper
//!   with the clean-up model.
//! - `YAPPR_TEST_PLAYERS=folder` has a file for each music player instead of
//!   asking the desktop. The last line says what it does: `playing`, `paused`,
//!   `stopped`, or `stuck` if it doesn't answer. Yappr adds a line for
//!   everything it tells the player.
//! - `YAPPR_TEST_NAME=laptop` is what the computer calls itself.
//! - `YAPPR_TEST_MODEL_HOST` downloads models from somewhere else. Their
//!   checksums still have to match.
//!
//! Debug builds also have some for updates, see `pretended_updater`.

use std::{env, fs, io::Write, path::PathBuf, time::Duration};
use yappr_core::{
    app::Parts,
    clean_up,
    download::MODEL_HOST,
    gnome::memory::Memory,
    handy::Places,
    insert::{Desktop, Inserter, Outcome, Way},
    media::{Bus, Id, News, Players, Status, Tell},
    net::{identity::about_this_computer, protocol::Kind, reach::Reach},
    paths::Paths,
    recorder::{FileMicrophone, Microphone, SystemMicrophone},
    update::{Times, Updater, install::Installed, release::Source},
    worker::fake::{Fixed, always},
};

struct File(PathBuf);

impl Inserter for File {
    fn is_locked(&mut self) -> Option<bool> {
        Some(self.0.with_extension("txt.locked").exists())
    }

    fn insert(&mut self, text: &str, _: &Way) -> Outcome {
        let written = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.0)
            .and_then(|mut f| f.write_all(text.as_bytes()));
        match written {
            Ok(()) => Outcome::Inserted,
            Err(_) => Outcome::Failed,
        }
    }
}

struct Folder {
    path: PathBuf,
    tell: Option<Tell>,
}

impl Folder {
    fn news(&self, news: News) {
        if let Some(tell) = &self.tell {
            tell.news(news);
        }
    }

    fn status(&self, player: &Id) -> Option<News> {
        let player = player.clone();
        let Ok(text) = fs::read_to_string(self.path.join(&player.0)) else {
            return Some(News::Gone(player));
        };
        match text.split_whitespace().last() {
            Some("stuck") => None,
            Some("playing") => Some(News::Is(player, Status::Playing)),
            Some("paused") => Some(News::Is(player, Status::Paused)),
            _ => Some(News::Is(player, Status::Stopped)),
        }
    }

    fn add(&self, player: &Id, line: &str) {
        let file = fs::OpenOptions::new()
            .append(true)
            .open(self.path.join(&player.0));
        if let Ok(mut file) = file {
            let _ = writeln!(file, "{line}");
        }
    }
}

impl Players for Folder {
    fn start(&mut self, tell: Tell) {
        self.tell = Some(tell);
    }

    fn look(&mut self) {
        for file in fs::read_dir(&self.path).into_iter().flatten().flatten() {
            let player = Id(file.file_name().to_string_lossy().into_owned());
            if let Some(News::Is(player, Status::Playing)) = self.status(&player) {
                self.news(News::Plays(player));
            }
        }
    }

    fn ask(&mut self, player: &Id) {
        let silent = News::Silent(player.clone());
        self.news(self.status(player).unwrap_or(silent));
    }

    fn pause(&mut self, player: &Id) {
        self.add(player, "yappr: paused");
        self.news(News::Is(player.clone(), Status::Paused));
    }

    fn play(&mut self, player: &Id) {
        self.add(player, "yappr: playing");
        self.news(News::Played(player.clone()));
    }
}

pub fn model_host() -> String {
    env::var("YAPPR_TEST_MODEL_HOST").unwrap_or_else(|_| MODEL_HOST.to_owned())
}

/// The folder the install script made, if this program is in it.
pub fn installed(paths: &Paths) -> Option<Installed> {
    #[cfg(debug_assertions)]
    if let Some(folder) = env::var_os("YAPPR_TEST_FOLDER") {
        return Installed::find(paths, &PathBuf::from(folder));
    }
    Installed::find(paths, env::current_exe().ok()?.parent()?)
}

/// Only a version that the install script put in its place updates itself.
fn updater(paths: &Paths) -> Option<Updater> {
    #[cfg(debug_assertions)]
    if env::var_os("YAPPR_TEST_RELEASES").is_some() {
        // Even if that gives none. The real key and GitHub are not for tests.
        return pretended_updater(paths);
    }
    Some(Updater {
        installed: installed(paths)?,
        source: Source::official()?,
        times: Times::default(),
    })
}

/// Another key and another place for releases. Finished builds don't have
/// this, so nobody can talk them into anything.
#[cfg(debug_assertions)]
fn pretended_updater(paths: &Paths) -> Option<Updater> {
    let seconds = |name: &str, default: Duration| {
        env::var(name)
            .ok()
            .and_then(|s| s.parse().ok())
            .map_or(default, Duration::from_secs_f64)
    };
    let usual = Times::default();
    let key = env::var("YAPPR_TEST_UPDATE_KEY").ok()?;
    let releases = env::var("YAPPR_TEST_RELEASES").ok()?;
    Some(Updater {
        installed: installed(paths)?,
        source: Source::new(&releases, &key)?,
        times: Times {
            between_checks: seconds("YAPPR_TEST_CHECK_SECONDS", usual.between_checks),
            idle: seconds("YAPPR_TEST_IDLE_SECONDS", usual.idle),
            countdown: seconds("YAPPR_TEST_COUNTDOWN_SECONDS", usual.countdown),
            patience: seconds("YAPPR_TEST_PATIENCE_SECONDS", usual.patience),
        },
    })
}

pub fn parts(paths: Paths) -> Parts {
    let microphone: Box<dyn Microphone> = match env::var_os("YAPPR_TEST_MICROPHONE") {
        Some(file) => Box::new(FileMicrophone::new(file.into())),
        None => Box::new(SystemMicrophone::default()),
    };
    let inserter: Box<dyn Inserter> = match env::var_os("YAPPR_TEST_OUTPUT") {
        Some(file) => Box::new(File(file.into())),
        None => Box::new(Desktop::default().remembering(Memory::new(&paths))),
    };
    let players: Box<dyn Players> = match env::var_os("YAPPR_TEST_PLAYERS") {
        Some(folder) => Box::new(Folder {
            path: folder.into(),
            tell: None,
        }),
        None => Box::new(Bus::default()),
    };
    let takes = env::var("YAPPR_TEST_ENGINE_SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .map_or(Duration::from_millis(50), Duration::from_secs_f64);
    let engine = env::var("YAPPR_TEST_ENGINE")
        .ok()
        .map(|words| always(Fixed::new(&words, takes)));
    // This program is the helper as well, see `cli.rs`.
    let helper = env::var_os("YAPPR_TEST_CLEAN_UP")
        .map(PathBuf::from)
        .or_else(|| env::current_exe().ok())
        .unwrap_or_else(|| "yappr".into());
    let mut about = about_this_computer();
    if let Ok(name) = env::var("YAPPR_TEST_NAME") {
        about.kind = if name.contains("laptop") {
            Kind::Laptop
        } else {
            Kind::Computer
        };
        about.name = name;
    }
    let updater = updater(&paths);
    Parts {
        about,
        paths,
        microphone,
        inserter,
        players,
        engine,
        clean_up: Box::new(clean_up::Helper::new(helper)),
        model_host: model_host(),
        handy: Places::from_env(),
        updater,
        reach: Reach::default(),
    }
}
