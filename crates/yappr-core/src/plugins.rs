//! Programs of the user's own that change a text before it's inserted.
//!
//! A plugin is an executable file in the plugins folder. It gets the text on
//! its input and prints the changed one. `docs/plugins.md` describes that for
//! those who write one.
//!
//! None can lose a text: whatever goes wrong with a plugin, the text goes on
//! without it. They run on a thread of their own, one after another, and only
//! for texts of this computer's user.

mod run;

use crate::{
    engine::CancelToken,
    insert::Way,
    settings::{Insert, Settings},
    subprocess::is_executable,
};
pub use run::Context;
use std::{
    borrow::Cow,
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
    time::{Duration, Instant},
};

/// Why a plugin was given up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    Missing,
    NotExecutable,
    /// A script without a first line that says what runs it, for instance.
    CantStart,
    Slow,
    /// The ones before it used up the time.
    NoTurn,
    /// It crashed, or said itself that it failed.
    Failed,
    Nothing,
    /// No text, or not in UTF-8.
    Garbage,
    TooMuch,
    /// Nobody wants the text anymore. Not the plugin's fault.
    Stopped,
}

impl Problem {
    /// Follows the plugin's name: "shout.sh took too long".
    pub fn explain(self) -> &'static str {
        match self {
            Self::Missing => "is gone",
            Self::NotExecutable => "isn’t executable",
            Self::CantStart => "couldn’t start",
            Self::Slow => "took too long",
            Self::NoTurn => "had no time left",
            Self::Failed => "failed",
            Self::Nothing => "gave no text back",
            Self::Garbage => "gave back gibberish",
            Self::TooMuch => "gave back far too much",
            Self::Stopped => "was stopped",
        }
    }
}

/// A plugin that was given up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trouble {
    pub name: String,
    pub problem: Problem,
}

impl Trouble {
    /// "shout.sh took too long", or with `more` that failed as well,
    /// "shout.sh and 2 more failed". It has to fit into the pill.
    pub fn tell(&self, more: usize) -> String {
        const LONGEST: usize = 20;
        let mut name = self.name.clone();
        if name.chars().count() > LONGEST {
            name = name.chars().take(LONGEST - 1).collect::<String>() + "…";
        }
        match more {
            0 => format!("{name} {}", self.problem.explain()),
            _ => format!("{name} and {more} more failed"),
        }
    }
}

/// A file in the plugins folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub executable: bool,
}

/// What the window shows of them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Shown {
    pub folder: PathBuf,
    /// `None` until someone has looked.
    pub found: Option<Vec<Found>>,
    /// What went wrong the last time, for those it went wrong with.
    pub troubles: Vec<Trouble>,
}

/// Everything in the folder that is a plugin or was meant to be one.
pub fn list(folder: &Path) -> Vec<Found> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut found: Vec<Found> = files
        .filter_map(|file| {
            let name = file.file_name().into_string().ok()?;
            let path = locate(folder, &name)?;
            // An editor's backup would be the same plugin twice.
            if name.starts_with('.') || name.ends_with('~') || !path.is_file() {
                return None;
            }
            let executable = is_executable(&path);
            (executable || looks_like_a_program(&path)).then_some(Found { name, executable })
        })
        .collect();
    found.sort_by_cached_key(|f| (f.name.to_lowercase(), f.name.clone()));
    found
}

/// Someone may have forgotten to make it executable.
fn looks_like_a_program(file: &Path) -> bool {
    let mut start = Vec::new();
    fs::File::open(file).is_ok_and(|f| f.take(4).read_to_end(&mut start).is_ok())
        && (start.starts_with(b"#!") || start.starts_with(b"\x7fELF"))
}

/// Only what is right in the folder, whatever the settings say.
fn locate(folder: &Path, name: &str) -> Option<PathBuf> {
    let odd = name.is_empty() || name == "." || name == "..";
    let fine = !odd && !name.contains(|c: char| c == '/' || c.is_control());
    fine.then(|| folder.join(name))
}

/// How long plugins may take.
#[derive(Debug, Clone, Copy)]
pub struct Times {
    pub each: Duration,
    pub all: Duration,
    /// Counted from when the text was given in, so a long queue can't hold
    /// one up. A phone waits 45 seconds until its text is typed.
    pub latest: Duration,
}

impl Default for Times {
    fn default() -> Self {
        Self {
            each: Duration::from_secs(5),
            all: Duration::from_secs(10),
            latest: Duration::from_secs(25),
        }
    }
}

pub struct Task {
    pub text: String,
    /// The plugins' names, in their order.
    pub plugins: Vec<String>,
    pub context: Context,
    pub cancel: CancelToken,
    pub answer: Box<dyn FnOnce(Done) + Send>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Done {
    /// The text as it was given in.
    pub before: String,
    pub text: String,
    /// In the order they ran.
    pub worked: Vec<String>,
    pub troubles: Vec<Trouble>,
}

/// The thread that runs plugins.
pub struct Runner {
    line: Sender<(Task, Instant)>,
    quit: CancelToken,
    /// Ends with the thread.
    end: Receiver<()>,
}

impl Runner {
    pub fn start(folder: PathBuf, times: Times) -> Self {
        let (line, tasks) = channel::<(Task, Instant)>();
        let (alive, end) = channel();
        let quit = CancelToken::new();
        let quitting = quit.clone();
        std::thread::Builder::new()
            .name("plugins".into())
            .spawn(move || {
                let _alive: Sender<()> = alive;
                for (task, given) in tasks {
                    if quitting.is_cancelled() {
                        return;
                    }
                    let done = work(&folder, &task, given, times, &quitting);
                    (task.answer)(done);
                }
            })
            .expect("a thread can be started");
        Self { line, quit, end }
    }

    pub fn run(&self, task: Task) {
        let _ = self.line.send((task, Instant::now()));
    }

    /// Stops what is running and waits for a moment until it's gone.
    pub fn finish(&mut self) {
        self.quit.cancel();
        // Nobody else can give it anything, so the thread comes to its end.
        self.line = channel().0;
        let _ = self.end.recv_timeout(Duration::from_secs(1));
    }
}

fn work(folder: &Path, task: &Task, given: Instant, times: Times, quit: &CancelToken) -> Done {
    let stop = || quit.is_cancelled() || task.cancel.is_cancelled();
    let end = (Instant::now() + times.all).min(given + times.latest);
    let mut done = Done {
        before: task.text.clone(),
        text: task.text.clone(),
        ..Done::default()
    };
    for name in &task.plugins {
        if stop() {
            break;
        }
        let now = Instant::now();
        let result = match locate(folder, name) {
            _ if now >= end => Err(Problem::NoTurn),
            None => Err(Problem::Missing),
            Some(file) => {
                let until = (now + times.each).min(end);
                let result = run::run(&file, &done.text, &task.context, until, &stop);
                // Less time than it's promised isn't its own fault.
                let cut_short = until < now + times.each;
                match result {
                    Err(Problem::Slow) if cut_short => Err(Problem::NoTurn),
                    result => result,
                }
            }
        };
        match result {
            Ok(text) => {
                done.text = text;
                done.worked.push(name.clone());
            }
            Err(Problem::Stopped) => break,
            Err(problem) => {
                log::warn!("the plugin {name} {}", problem.explain());
                done.troubles.push(Trouble {
                    name: name.clone(),
                    problem,
                });
            }
        }
    }
    done
}

/// The languages spoken, best first, or the one that was chosen for good.
pub fn context(settings: &Settings) -> Context {
    Context {
        languages: match &settings.language {
            Some(language) => vec![language.clone()],
            None => settings.languages.clone(),
        },
    }
}

/// What a plugin made, ready for the cursor. A line break could send a message
/// before it's finished or run a command, and a tab leaves the field, so
/// nothing that presses keys gets one. The clipboard alone and the user's own
/// script do. Line breaks stay as well if they can be spoken, because then
/// whoever inserts the text takes care that they do no harm.
pub fn for_the_cursor<'a>(text: &'a str, way: &Way) -> Cow<'a, str> {
    match way.insert {
        Insert::None | Insert::Script => Cow::Borrowed(text),
        _ if way.guards_lines => {
            let lines: Vec<_> = text.split('\n').map(on_one_line).collect();
            Cow::Owned(lines.join("\n"))
        }
        _ => on_one_line(text),
    }
}

/// Every line break or tab with the spaces around it becomes one space.
pub fn on_one_line(text: &str) -> Cow<'_, str> {
    let breaks = ['\n', '\t'];
    if !text.contains(breaks) {
        return Cow::Borrowed(text);
    }
    let last = text.split(breaks).count() - 1;
    let parts = text.split(breaks).enumerate().map(|(n, part)| {
        let part = if n > 0 { part.trim_start() } else { part };
        if n < last { part.trim_end() } else { part }
    });
    let parts: Vec<&str> = parts.filter(|part| !part.is_empty()).collect();
    Cow::Owned(parts.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::testing::Temp;
    use std::os::unix::fs::PermissionsExt;

    fn write(folder: &Path, name: &str, script: &str, mode: u32) {
        let file = folder.join(name);
        fs::write(&file, script).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
    }

    fn plugin(folder: &Path, name: &str, script: &str) {
        write(folder, name, &format!("#!/bin/sh\n{script}\n"), 0o755);
    }

    fn through(runner: &Runner, plugins: &[&str], text: &str) -> Done {
        let (tell, answer) = channel();
        runner.run(Task {
            text: text.into(),
            plugins: plugins.iter().map(|p| p.to_string()).collect(),
            context: Context::default(),
            cancel: CancelToken::new(),
            answer: Box::new(move |done| tell.send(done).unwrap()),
        });
        answer.recv_timeout(Duration::from_secs(30)).unwrap()
    }

    fn trouble(name: &str, problem: Problem) -> Trouble {
        let name = name.into();
        Trouble { name, problem }
    }

    #[test]
    fn plugins_run_in_the_order_they_are_in() {
        let temp = Temp::new();
        plugin(&temp.0, "a", "sed 's/$/a/'");
        plugin(&temp.0, "b", "sed 's/$/b/'");
        let runner = Runner::start(temp.0.clone(), Times::default());
        assert_eq!(through(&runner, &["a", "b"], "-").text, "-ab");
        let done = through(&runner, &["b", "a"], "-");
        assert_eq!(done.text, "-ba");
        assert_eq!(done.worked, ["b", "a"]);
        assert_eq!(done.troubles, []);
    }

    #[test]
    fn a_text_goes_on_without_the_plugins_that_fail() {
        let temp = Temp::new();
        plugin(&temp.0, "a", "sed 's/$/a/'");
        plugin(&temp.0, "bad", "echo lost; exit 1");
        plugin(&temp.0, "silent", "cat >/dev/null");
        let runner = Runner::start(temp.0.clone(), Times::default());
        let done = through(&runner, &["bad", "a", "gone", "silent", "../a", "a"], "-");
        assert_eq!(done.text, "-aa");
        assert_eq!(
            done.troubles,
            [
                trouble("bad", Problem::Failed),
                trouble("gone", Problem::Missing),
                trouble("silent", Problem::Nothing),
                trouble("../a", Problem::Missing),
            ]
        );
    }

    #[test]
    fn all_plugins_together_have_a_limit() {
        let temp = Temp::new();
        plugin(&temp.0, "slow", "sleep 30");
        plugin(&temp.0, "quick", "cat");
        let ms = Duration::from_millis;
        let times = Times {
            each: ms(300),
            all: ms(400),
            latest: ms(20_000),
        };
        let runner = Runner::start(temp.0.clone(), times);
        let started = Instant::now();
        let done = through(&runner, &["slow", "slow", "quick"], "-");
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(done.text, "-");
        assert_eq!(
            done.troubles,
            [
                trouble("slow", Problem::Slow),
                trouble("slow", Problem::NoTurn),
                trouble("quick", Problem::NoTurn),
            ]
        );
    }

    #[test]
    fn a_text_that_waited_too_long_is_let_through() {
        let temp = Temp::new();
        plugin(&temp.0, "a", "sed 's/$/a/'");
        let times = Times {
            latest: Duration::ZERO,
            ..Times::default()
        };
        let runner = Runner::start(temp.0.clone(), times);
        let done = through(&runner, &["a"], "-");
        assert_eq!(done.text, "-");
        assert_eq!(done.troubles, [trouble("a", Problem::NoTurn)]);
    }

    #[test]
    fn quitting_stops_what_is_running() {
        let temp = Temp::new();
        plugin(&temp.0, "slow", "echo $$ >number; exec sleep 60");
        let mut runner = Runner::start(temp.0.clone(), Times::default());
        runner.run(Task {
            text: "x".into(),
            plugins: vec!["slow".into()],
            context: Context::default(),
            cancel: CancelToken::new(),
            answer: Box::new(|_| {}),
        });
        let number = || {
            let number = fs::read_to_string(temp.0.join("number")).ok()?;
            number.trim().parse::<i32>().ok()
        };
        let started = Instant::now();
        while number().is_none() {
            assert!(started.elapsed() < Duration::from_secs(4));
            std::thread::sleep(Duration::from_millis(5));
        }
        runner.finish();
        assert_eq!(unsafe { libc::kill(number().unwrap(), 0) }, -1);
    }

    #[test]
    fn only_what_could_be_a_plugin_is_listed() {
        let temp = Temp::new();
        let folder = temp.0.as_path();
        plugin(folder, "Shout", "cat");
        plugin(folder, "beep.sh", "cat");
        plugin(folder, ".hidden", "cat");
        plugin(folder, "beep.sh~", "cat");
        write(folder, "forgotten.py", "#!/usr/bin/env python3\n", 0o644);
        write(folder, "words.txt", "one\ntwo\n", 0o644);
        fs::create_dir(folder.join("folder")).unwrap();
        std::os::unix::fs::symlink("/bin/cat", folder.join("link")).unwrap();
        std::os::unix::fs::symlink("/no/such/file", folder.join("broken")).unwrap();
        let found: Vec<_> = list(folder)
            .into_iter()
            .map(|f| (f.name, f.executable))
            .collect();
        let expected = [
            ("beep.sh", true),
            ("forgotten.py", false),
            ("link", true),
            ("Shout", true),
        ];
        assert_eq!(found, expected.map(|(name, on)| (name.to_owned(), on)));
        assert_eq!(list(&folder.join("missing")), []);
    }

    #[test]
    fn the_one_that_failed_is_named() {
        let slow = trouble("shout.sh", Problem::Slow);
        assert_eq!(slow.tell(0), "shout.sh took too long");
        assert_eq!(slow.tell(2), "shout.sh and 2 more failed");
        let long = trouble("a-name-without-any-end.sh", Problem::Failed);
        assert_eq!(long.tell(0), "a-name-without-any-… failed");
    }

    #[test]
    fn a_chosen_language_is_the_only_one_told() {
        let mut settings = Settings {
            languages: vec!["de".into(), "en".into()],
            ..Settings::default()
        };
        assert_eq!(context(&settings).languages, ["de", "en"]);
        settings.language = Some("en".into());
        assert_eq!(context(&settings).languages, ["en"]);
    }

    #[test]
    fn nothing_that_presses_keys_gets_a_line_break() {
        let way = |insert| Way {
            insert,
            tool: Default::default(),
            script: None,
            guards_lines: false,
        };
        let text = "one \n\n two\tthree\n";
        for insert in [
            Insert::Type,
            Insert::Paste,
            Insert::CtrlV,
            Insert::CtrlShiftV,
            Insert::ShiftInsert,
        ] {
            assert_eq!(for_the_cursor(text, &way(insert)), "one two three");
        }
        for insert in [Insert::None, Insert::Script] {
            assert_eq!(for_the_cursor(text, &way(insert)), text);
        }
        // They may have been spoken. Whoever inserts them looks after them.
        let guarded = Way {
            guards_lines: true,
            ..way(Insert::Type)
        };
        assert_eq!(for_the_cursor(text, &guarded), "one \n\n two three\n");
        assert_eq!(on_one_line(" as it was  said "), " as it was  said ");
        assert_eq!(on_one_line(" a\nb "), " a b ");
    }
}
