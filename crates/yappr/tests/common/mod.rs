//! Runs the finished program as if it was on a computer of its own.
#![allow(dead_code)]

use std::{
    fs,
    io::Read,
    net::TcpListener,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::{
        OnceLock,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};
use yappr_core::{
    catalog::catalog,
    clean_up,
    download::{MODEL_HOST, Stop, Store, agent},
    history::{Entry, History},
    paths::Paths,
};

pub const MODEL: &str = "whisper-tiny.en";

/// What the engine hears when there's a model for clean-up, and what that makes
/// of it.
pub const SPOKEN: &str = "Um, we need the the door on Monday. ";
pub const CLEANED: &str = "We need the door on Monday.";

pub struct Computer {
    pub name: String,
    pub root: PathBuf,
    env: Vec<(String, String)>,
    process: Option<Child>,
    /// The launcher, for a computer that Yappr was installed on.
    program: PathBuf,
}

pub fn speech(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/speech")
        .join(name)
}

/// The start of the same speech, as different apps would save it.
pub fn voice_file(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../yappr-core/tests/files")
        .join(name)
}

/// The folder with a real model, for the tests that need one. Downloads it if
/// it isn't there.
pub fn real_models() -> PathBuf {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    let folder = FOLDER.get_or_init(|| {
        let folder = std::env::var_os("YAPPR_TEST_MODELS");
        let folder = PathBuf::from(folder.expect("set YAPPR_TEST_MODELS to a folder for models"));
        fs::create_dir_all(&folder).unwrap();
        Store::new(folder.clone(), MODEL_HOST)
            .download(
                &agent(),
                catalog().get(MODEL).unwrap(),
                &Stop::default(),
                &mut |_| {},
            )
            .unwrap();
        folder
    });
    folder.clone()
}

/// A script that runs this program as if it was `version`.
pub fn pretend(version: &str) -> String {
    format!(
        "#!/bin/sh\nexport YAPPR_TEST_VERSION={version} YAPPR_TEST_FOLDER=\"${{0%/*}}\"\nexec {} \"$@\"\n",
        env!("CARGO_BIN_EXE_yappr")
    )
}

pub fn write_program(file: &Path, text: &str) {
    let draft = file.with_extension("draft");
    fs::write(&draft, text).unwrap();
    install_program(&draft, file);
    fs::remove_file(draft).unwrap();
}

/// Copied by another process: if this one had the file open while another
/// test starts something, that would hold it open, and it couldn't be run.
fn install_program(from: &Path, to: &Path) {
    let mut command = Command::new("install");
    let copied = command.arg("-m755").arg(from).arg(to).status();
    assert!(copied.unwrap().success());
}

pub fn free_port() -> u16 {
    TcpListener::bind("0.0.0.0:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Waits until `check` gives something. Fails the test after `seconds`.
#[track_caller]
pub fn until<T>(what: &str, seconds: f64, mut check: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(
            started.elapsed().as_secs_f64() < seconds,
            "waited {seconds} s for: {what}"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
}

pub fn wait(seconds: f64) {
    std::thread::sleep(Duration::from_secs_f64(seconds));
}

impl Computer {
    /// One that always hears the same words.
    pub fn new(name: &str) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        // Socket paths have to be short.
        let root = std::env::temp_dir().join(format!("yappr-{}-{number}", std::process::id()));
        for dir in ["home", "config", "data", "state", "run"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        let set = |k: &str, v: String| (k.to_owned(), v);
        let at = |dir: &str| root.join(dir).display().to_string();
        let env = vec![
            set("PATH", std::env::var("PATH").unwrap()),
            set("HOME", at("home")),
            set("XDG_CONFIG_HOME", at("config")),
            set("XDG_DATA_HOME", at("data")),
            set("XDG_STATE_HOME", at("state")),
            set("XDG_RUNTIME_DIR", at("run")),
            set("RUST_LOG", "warn,yappr=trace,yappr_core=trace".into()),
            set("RUST_BACKTRACE", "1".into()),
            set("YAPPR_TEST_NAME", name.into()),
            set(
                "YAPPR_TEST_MICROPHONE",
                speech("jfk.wav").display().to_string(),
            ),
            set("YAPPR_TEST_OUTPUT", at("typed.txt")),
            set("YAPPR_TEST_ENGINE", format!("Words from {name}. ")),
        ];
        let computer = Self {
            name: name.into(),
            root,
            env,
            process: None,
            program: env!("CARGO_BIN_EXE_yappr").into(),
        };
        computer.settings(&format!(
            "setup_done = true\nlanguages = [\"en\"]\nmodel = \"{MODEL}\"\n"
        ));
        computer
    }

    /// Something in the place of an installed model.
    pub fn with_model(self) -> Self {
        let models = self.paths().models();
        fs::create_dir_all(&models).unwrap();
        let file = fs::File::create(models.join("whisper-tiny.en-Q8_0.gguf")).unwrap();
        file.set_len(catalog().get(MODEL).unwrap().file().size)
            .unwrap();
        self
    }

    /// One that writes along while someone speaks.
    pub fn with_live_model(self) -> Self {
        let model = catalog().get("moonshine-streaming-tiny").unwrap();
        let models = self.paths().models();
        fs::create_dir_all(&models).unwrap();
        let file = fs::File::create(models.join(&model.file().filename)).unwrap();
        file.set_len(model.file().size).unwrap();
        let file = self.paths().settings();
        let before = fs::read_to_string(&file).unwrap();
        fs::write(file, before.replace(MODEL, &model.id)).unwrap();
        self
    }

    /// Clean-up is on, and a script is the model. It does what the file `mode`
    /// says: [`good`](Self::clean_up_is) at first.
    pub fn with_clean_up(mut self) -> Self {
        let models = self.paths().models();
        fs::create_dir_all(&models).unwrap();
        let kept = clean_up::Kept::new(&models, "");
        let file = fs::File::create(kept.path()).unwrap();
        file.set_len(clean_up::SIZE).unwrap();
        self.clean_up_is("good");
        let program = self.root.join("pretended");
        write_program(&program, include_str!("clean_up.sh"));
        self.set("YAPPR_TEST_CLEAN_UP", program.display().to_string());
        self.set("YAPPR_TEST_ENGINE", SPOKEN);
        self.change_settings("[dictation]\nclean_up = true");
        self
    }

    pub fn clean_up_is(&self, mode: &str) {
        fs::write(self.root.join("mode"), mode).unwrap();
    }

    /// How often the script was started, and how many texts it got.
    pub fn clean_ups(&self) -> (usize, usize) {
        let lines = |name: &str| {
            let file = fs::read_to_string(self.root.join(name));
            file.unwrap_or_default().lines().count()
        };
        (lines("starts"), lines("texts"))
    }

    /// The real speech engine.
    pub fn with_real_engine(mut self) -> Self {
        self.env.retain(|(k, _)| k != "YAPPR_TEST_ENGINE");
        self
    }

    pub fn with_real_model(self) -> Self {
        let models = self.paths().models();
        fs::create_dir_all(&models).unwrap();
        let file = "whisper-tiny.en-Q8_0.gguf";
        std::os::unix::fs::symlink(real_models().join(file), models.join(file)).unwrap();
        self.with_real_engine()
    }

    /// Installs this program under another version, as the install script
    /// would.
    pub fn install(&mut self, version: &str) {
        let app = self.paths().data.join("app");
        let folder = app.join("versions").join(version);
        fs::create_dir_all(&folder).unwrap();
        write_program(&folder.join("yappr"), &pretend(version));
        std::os::unix::fs::symlink(format!("versions/{version}"), app.join("current")).unwrap();
        let launcher = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/launcher.sh");
        install_program(&launcher, &app.join("launcher"));
        self.program = app.join("launcher");
    }

    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        self.env.retain(|(k, _)| k != key);
        self.env.push((key.into(), value.into()));
    }

    pub fn unset(&mut self, key: &str) {
        self.env.retain(|(k, _)| k != key);
    }

    pub fn paths(&self) -> Paths {
        Paths {
            config: self.root.join("config/yappr"),
            data: self.root.join("data/yappr"),
            state: self.root.join("state/yappr"),
            runtime: self.root.join("run"),
        }
    }

    pub fn settings(&self, toml: &str) {
        let file = self.paths().settings();
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, toml).unwrap();
    }

    pub fn change_settings(&self, more: &str) {
        let file = self.paths().settings();
        let before = fs::read_to_string(&file).unwrap();
        fs::write(file, format!("{before}\n{more}\n")).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(&self.program);
        command.args(args).env_clear().envs(self.env.clone());
        command
    }

    pub fn start(&mut self) -> &mut Self {
        self.start_with(&["--background"])
    }

    /// The same as the only thing it does, as in the container.
    pub fn serve(&mut self) -> &mut Self {
        self.start_with(&["serve", "--foreground"])
    }

    fn start_with(&mut self, args: &[&str]) -> &mut Self {
        let log = fs::File::options()
            .create(true)
            .append(true)
            .open(self.root.join("log"))
            .unwrap();
        let process = self
            .command(args)
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .process_group(0)
            .spawn()
            .unwrap();
        self.process = Some(process);
        until("the program to answer", 15., || {
            self.try_run(&["status"]).status.success().then_some(())
        });
        self
    }

    /// The power goes out.
    pub fn kill(&mut self) {
        if let Some(mut process) = self.process.take() {
            // With everything it started.
            let group = format!("-{}", process.id());
            let killed = Command::new("kill").args(["-KILL", "--", &group]).status();
            assert!(killed.unwrap().success());
            process.wait().unwrap();
        }
    }

    /// Asks nicely, as `docker stop` does.
    pub fn terminate(&mut self) -> bool {
        let process = self.process.as_ref().unwrap().id().to_string();
        let asked = Command::new("kill").args(["-TERM", &process]).status();
        assert!(asked.unwrap().success());
        self.wait_for_exit()
    }

    pub fn wait_for_exit(&mut self) -> bool {
        let mut process = self.process.take().unwrap();
        until("the program to end", 10., || process.try_wait().unwrap()).success()
    }

    pub fn try_run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// Runs a command that has to work and gives its answer.
    #[track_caller]
    pub fn run(&self, args: &[&str]) -> String {
        let out = self.try_run(args);
        assert!(
            out.status.success(),
            "{args:?} on {}: {}",
            self.name,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    #[track_caller]
    pub fn refuse(&self, args: &[&str]) -> String {
        let out = self.try_run(args);
        assert!(!out.status.success(), "{args:?} on {} worked", self.name);
        String::from_utf8(out.stderr).unwrap().trim().to_owned()
    }

    /// Speaks for a while.
    #[track_caller]
    pub fn dictate(&self, seconds: f64) {
        self.run(&["start"]);
        self.until_status("recording");
        wait(seconds);
        self.run(&["stop"]);
    }

    pub fn typed(&self) -> String {
        let typed = fs::read_to_string(self.root.join("typed.txt"));
        typed.unwrap_or_default().trim_end().to_owned()
    }

    #[track_caller]
    pub fn until_typed(&self, text: &str) {
        until(
            &format!("“{text}” on {}, not “{}”", self.name, self.typed()),
            20.,
            || (self.typed() == text).then_some(()),
        );
        self.until_ready();
    }

    #[track_caller]
    pub fn until_ready(&self) {
        self.until_status(": ready");
    }

    #[track_caller]
    pub fn until_status(&self, words: &str) {
        let what = format!("{words} on {}", self.name);
        until(&what, 20., || {
            self.run(&["status"]).contains(words).then_some(())
        });
    }

    pub fn history(&self) -> Vec<Entry> {
        History::look(&self.paths()).unwrap().list("", 100).unwrap()
    }

    pub fn log(&self) -> String {
        fs::read_to_string(self.root.join("log")).unwrap_or_default()
    }

    /// Every file of this computer that has these bytes in it.
    pub fn files_with(&self, words: &str) -> Vec<PathBuf> {
        fn look(dir: &Path, words: &[u8], found: &mut Vec<PathBuf>) {
            for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                let kind = entry.file_type().unwrap();
                if kind.is_dir() {
                    look(&path, words, found);
                } else if kind.is_file() && entry.metadata().unwrap().len() < 20_000_000 {
                    let mut bytes = Vec::new();
                    let _ = fs::File::open(&path).and_then(|mut f| f.read_to_end(&mut bytes));
                    if bytes.windows(words.len()).any(|w| w == words) {
                        found.push(path);
                    }
                }
            }
        }
        let mut found = Vec::new();
        look(&self.root, words.as_bytes(), &mut found);
        found
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        self.kill();
        if std::thread::panicking() {
            eprintln!("--- {} ---\n{}", self.name, self.log());
        } else {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}
