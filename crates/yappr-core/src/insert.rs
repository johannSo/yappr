//! Getting the text into the focused app.
//!
//! The text always travels through stdin. Command arguments can be read by
//! every other process.
//!
//! It's never inserted twice: another tool only gets a turn if the one before
//! certainly didn't run. After any other failure the text goes to the
//! clipboard.

mod clipboard;
mod lock;
pub mod script;
pub mod tools;

use crate::{
    desktop,
    gnome::{insert::Gnome, memory::Memory},
    settings::{Dictation, Insert, TypingTool},
    spoken::on_one_line,
    subprocess::{self, Output},
};
use clipboard::{Access, Board};
use serde_json::Value;
use std::{
    io,
    os::unix::fs::MetadataExt,
    process::Command,
    time::{Duration, Instant},
};
use tools::{Call, Job, Keys, Session};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The text is in the focused app.
    Inserted,
    /// It's on the clipboard, because that's where the user wants it.
    OnClipboard,
    /// That didn't work, and the text is on the clipboard.
    Copied,
    /// Neither worked. The text is still in the history.
    Failed,
}

/// What the user chose for getting text into apps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Way {
    pub insert: Insert,
    pub tool: TypingTool,
    pub script: Option<String>,
    /// Someone can say "new line", and that must never send or run anything.
    /// Without it, the few line breaks there are arrive as they always did.
    pub guards_lines: bool,
}

impl From<&Dictation> for Way {
    fn from(settings: &Dictation) -> Self {
        Self {
            insert: settings.insert,
            tool: settings.typing_tool,
            script: settings.script.clone(),
            guards_lines: settings.spoken_symbols,
        }
    }
}

pub trait Inserter: Send {
    fn insert(&mut self, text: &str, way: &Way) -> Outcome;
    /// Whether text could end up in the field for the password. `None` if
    /// nobody knows.
    fn is_locked(&mut self) -> Option<bool> {
        Some(false)
    }
    /// Which desktop to talk to from now on.
    fn set_environment(&mut self, _: Environment) {}
}

/// The variables that say which desktop to talk to. They change when a
/// graphical session appears after this process started.
pub type Environment = Vec<(String, String)>;

/// The tools and the clipboard of the desktop.
#[derive(Default)]
pub struct Desktop {
    environment: Environment,
    /// GNOME offers neither of the two for typing.
    gnome: Gnome,
    times: Times,
}

/// How long things may take.
struct Times {
    /// For a text of no length at all. Every letter adds to it.
    typing: Duration,
    pressing: Duration,
    script: Duration,
    /// The compositor needs a moment to offer the new clipboard to the app.
    before_paste: Duration,
    /// And the app needs a moment to read it before the old one comes back.
    before_restore: Duration,
}

impl Default for Times {
    fn default() -> Self {
        Self {
            typing: Duration::from_secs(10),
            pressing: Duration::from_secs(5),
            script: Duration::from_secs(30),
            before_paste: Duration::from_millis(100),
            before_restore: Duration::from_millis(400),
        }
    }
}

const CLIPBOARD_TIMEOUT: Duration = Duration::from_secs(5);
/// Nobody misses the selection much, and a frozen app would hold us up.
const SELECTION_TIMEOUT: Duration = Duration::from_millis(500);
/// Larger clipboards aren't carried around for a dictation.
const LARGEST_CLIPBOARD: usize = 16 * 1024 * 1024;

/// What gets the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focused {
    Terminal,
    Other,
    /// Only some compositors say it.
    Unknown,
}

/// Why a tool didn't do its part.
enum Trouble {
    /// It never ran, so another one may try.
    NotStarted(String),
    /// It ran, and nobody knows how far it got.
    Failed(String),
}

#[derive(Debug, PartialEq, Eq)]
enum Typed {
    All,
    /// Nothing was typed, because no tool can type this text. Pasting can
    /// still work.
    Impossible,
}

impl Desktop {
    pub fn new(environment: Environment) -> Self {
        Self {
            environment,
            gnome: Gnome::default(),
            times: Times::default(),
        }
    }

    /// Remembers what GNOME has been asked.
    pub fn remembering(mut self, memory: Memory) -> Self {
        self.gnome = Gnome::new(memory);
        self
    }

    /// A variable of the desktop, unless it's empty.
    fn variable(&self, name: &str) -> Option<String> {
        let set = self.environment.iter().find(|(n, _)| n == name);
        set.map(|(_, value)| value.clone())
            .or_else(|| std::env::var(name).ok())
            .filter(|value| !value.is_empty())
    }

    fn session(&self) -> Session {
        Session::of(|name| self.variable(name))
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command.envs(self.environment.iter().cloned());
        // wtype reads its input in the locale's encoding, and a service may
        // have been started without one.
        command.env("LC_ALL", "C.UTF-8");
        if program == "ydotool"
            && self.variable("YDOTOOL_SOCKET").is_none()
            && let Some(socket) = self.ydotool_socket()
        {
            command.env("YDOTOOL_SOCKET", socket);
        }
        command
    }

    /// Every distribution has another place for it.
    fn ydotool_socket(&self) -> Option<String> {
        let runtime = self.variable("XDG_RUNTIME_DIR").unwrap_or_default();
        let me = unsafe { libc::getuid() };
        [
            format!("{runtime}/.ydotool_socket"),
            "/tmp/.ydotool_socket".into(),
            "/run/ydotoold/socket".into(),
        ]
        .into_iter()
        // Anyone can put something into /tmp and read along.
        .find(|path| std::fs::metadata(path).is_ok_and(|m| m.uid() == 0 || m.uid() == me))
    }

    fn run(
        &self,
        program: &str,
        arguments: &[&str],
        stdin: Option<&[u8]>,
        timeout: Duration,
    ) -> Result<Output, String> {
        let mut command = self.command(program);
        command.args(arguments);
        match subprocess::run(command, stdin, timeout) {
            Ok(output) if output.status.success() => Ok(output),
            Ok(output) => Err(format!("{program} failed: {}", output.complaint())),
            Err(e) => Err(format!("{program} can't run: {e}")),
        }
    }

    fn call(&self, call: &Call, timeout: Duration) -> Result<Output, Trouble> {
        let program = call.program;
        let mut command = self.command(program);
        command.args(call.arguments);
        match subprocess::run(command, call.input.as_deref(), timeout) {
            Ok(output) if output.status.success() => Ok(output),
            Ok(output) if call.quotes_text => Err(Trouble::Failed(format!(
                "{program} failed: {}",
                output.status
            ))),
            Ok(output) => Err(Trouble::Failed(format!(
                "{program} failed: {}",
                output.complaint()
            ))),
            Err(e) => {
                let words = format!("{program} can't run: {e}");
                Err(match e.kind() {
                    io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied => {
                        Trouble::NotStarted(words)
                    }
                    _ => Trouble::Failed(words),
                })
            }
        }
    }

    /// The tools that are installed and suit this desktop, best first.
    fn tools(&self, chosen: TypingTool, job: Job) -> Vec<TypingTool> {
        let session = self.session();
        let path = self.variable("PATH").unwrap_or_default();
        let mut tools = tools::order(chosen, session, job);
        tools.retain(|t| subprocess::is_in(tools::name(*t), path.as_ref()));
        if tools.is_empty() {
            tools.push(session.last_resort());
        }
        tools
    }

    /// What a tool says about itself.
    fn help(&self, program: &str, arguments: &[&str]) -> String {
        let mut command = self.command(program);
        command.args(arguments);
        // Some versions call it a failure to be asked for help.
        subprocess::run(command, None, Duration::from_secs(2))
            .map(|output| output.complaint())
            .unwrap_or_default()
    }

    fn type_text(&self, text: &str, chosen: TypingTool) -> Result<Typed, String> {
        let letters = text.chars().count() as u32;
        let mut pasting_may_work = false;
        for tool in self.tools(chosen, Job::Type) {
            let calls = match tool {
                // What it can't read from stdin it would show to everyone.
                TypingTool::Kwtype if !self.help("kwtype", &["--help"]).contains("--stdin") => None,
                tool => tools::typing(tool, text),
            };
            let Some(calls) = calls else {
                if tool == chosen {
                    return Ok(Typed::Impossible);
                }
                pasting_may_work = true;
                continue;
            };
            // The others press each key for a while.
            let each = if tool == TypingTool::Wtype { 10 } else { 100 };
            let timeout = self.times.typing + Duration::from_millis(each) * letters;
            match self.type_with(tool, &calls, timeout) {
                Ok(()) => return Ok(Typed::All),
                Err(Trouble::NotStarted(e)) => log::warn!("{e}"),
                Err(Trouble::Failed(e)) => return Err(e),
            }
        }
        if pasting_may_work {
            Ok(Typed::Impossible)
        } else {
            Err("there is no tool that can type".into())
        }
    }

    /// All of `calls` together get `timeout`.
    fn type_with(
        &self,
        tool: TypingTool,
        calls: &[Call],
        timeout: Duration,
    ) -> Result<(), Trouble> {
        let started = Instant::now();
        for (n, call) in calls.iter().enumerate() {
            let result = self.call(call, timeout.saturating_sub(started.elapsed()));
            if tool == TypingTool::Xdotool && !matches!(result, Err(Trouble::NotStarted(_))) {
                let _ = self.call(&tools::let_go(), self.times.pressing);
            }
            match result {
                Ok(output) if tools::left_something_out(tool, &output.complaint()) => {
                    let words = format!("{} can't type every character", call.program);
                    return Err(Trouble::Failed(words));
                }
                Ok(_) => {}
                // The parts before are typed already.
                Err(Trouble::NotStarted(e)) if n > 0 => return Err(Trouble::Failed(e)),
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn press(&self, keys: Keys, chosen: TypingTool) -> Result<(), String> {
        for tool in self.tools(chosen, Job::Press) {
            let old_ydotool = tool == TypingTool::Ydotool
                && tools::is_old_ydotool(&self.help("ydotool", &["key", "--help"]));
            let Some(call) = tools::pressing(tool, keys, old_ydotool) else {
                continue;
            };
            match self.call(&call, self.times.pressing) {
                Ok(_) => return Ok(()),
                Err(Trouble::NotStarted(e)) => log::warn!("{e}"),
                Err(Trouble::Failed(e)) => return Err(e),
            }
        }
        Err("there is no tool that can press keys".into())
    }

    /// `None` picks the keys that suit the focused app.
    fn paste(&self, text: &str, keys: Option<Keys>, tool: TypingTool) -> Outcome {
        let pasting = Pasting {
            desktop: self,
            keys,
            tool,
        };
        let times = &self.times;
        paste(&pasting, text, times.before_paste, times.before_restore)
    }

    fn run_script(&self, written: Option<&str>, text: &str) -> Result<(), String> {
        let file = written.and_then(script::locate);
        let mut command = Command::new(file.ok_or("no script is chosen")?);
        command.envs(self.environment.iter().cloned());
        match subprocess::run_script(command, text.as_bytes(), self.times.script) {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(format!("the script failed: {status}")),
            Err(e) => Err(format!("the script can't run: {e}")),
        }
    }

    /// If it didn't work, the text goes where the user can get it.
    fn or_copy(&self, result: Result<(), String>, text: &str) -> Outcome {
        let Err(e) = result else {
            return Outcome::Inserted;
        };
        log::warn!("{e}");
        match self.copy(text) {
            Ok(()) => Outcome::Copied,
            Err(e) => {
                log::warn!("{e}");
                Outcome::Failed
            }
        }
    }

    fn focused(&self) -> Focused {
        let ask = |program: &str, arguments: &[&str]| {
            let out = self.run(program, arguments, None, Duration::from_secs(1));
            serde_json::from_slice::<Value>(&out.ok()?.stdout).ok()
        };
        let class = ask("hyprctl", &["-j", "activewindow"])
            .and_then(|window| Some(window.get("class")?.as_str()?.to_owned()))
            .or_else(|| focused_in_sway(&ask("swaymsg", &["-r", "-t", "get_tree"])?));
        match class {
            Some(class) if is_terminal(&class) => Focused::Terminal,
            // The desktop itself has none.
            Some(class) if !class.is_empty() => Focused::Other,
            _ => Focused::Unknown,
        }
    }

    /// Inserts a text with line breaks without ever pressing Enter for them.
    /// That sends the message in most chats and runs the line in a terminal.
    /// Pasted, a line break is only a character, except in some terminals.
    fn insert_lines(&self, text: &str, way: &Way) -> Outcome {
        let (keys, tool) = (Keys::chosen(way.insert), way.tool);
        let types = way.insert == Insert::Type;
        let focused = self.focused();
        // Terminals don't paste with Ctrl+V, unless someone set them up to.
        let harmless = !types && keys.is_none_or(|k| k == Keys::CtrlV);
        if focused == Focused::Other || focused == Focused::Unknown && harmless {
            let outcome = self.paste(text, keys.or(Some(Keys::CtrlV)), tool);
            // Without a clipboard nothing has happened yet.
            if outcome != Outcome::Failed || !types {
                return outcome;
            }
        }
        let line = on_one_line(text);
        if line.is_empty() {
            return Outcome::Inserted;
        }
        if types {
            self.type_or_paste(&line, tool)
        } else {
            self.paste(&line, keys, tool)
        }
    }

    fn type_or_paste(&self, text: &str, tool: TypingTool) -> Outcome {
        match self.type_text(text, tool) {
            Ok(Typed::Impossible) => self.paste(text, None, tool),
            result => self.or_copy(result.map(drop), text),
        }
    }

    fn reach(&self, board: Board, access: Access, stdin: Option<&[u8]>) -> Result<Output, String> {
        let x11 = self.session() == Session::X11;
        let (program, arguments) = clipboard::command(x11, board, access);
        let timeout = match board {
            Board::Clipboard => CLIPBOARD_TIMEOUT,
            Board::Selection => SELECTION_TIMEOUT,
        };
        self.run(program, &arguments, stdin, timeout)
    }

    fn read(&self, board: Board) -> Option<Content> {
        let list = self.reach(board, Access::List, None).ok()?;
        let mime = clipboard::preferred_type(&String::from_utf8_lossy(&list.stdout))?;
        let bytes = self.reach(board, Access::Read(&mime), None).ok()?.stdout;
        (!bytes.is_empty() && bytes.len() <= LARGEST_CLIPBOARD).then_some(Content { mime, bytes })
    }

    fn write(&self, board: Board, content: &Content) -> Result<(), String> {
        self.reach(board, Access::Write(&content.mime), Some(&content.bytes))
            .map(drop)
    }

    fn copy_to(&self, board: Board, text: &str) -> Result<(), String> {
        let access = Access::Write(clipboard::TEXT);
        self.reach(board, access, Some(text.as_bytes())).map(drop)
    }

    fn copy(&self, text: &str) -> Result<(), String> {
        self.copy_to(Board::Clipboard, text)
    }
}

/// The class of the focused window somewhere in Sway's tree.
fn focused_in_sway(node: &Value) -> Option<String> {
    if node["focused"] == true {
        let class = node["app_id"].as_str();
        let class = class.or(node["window_properties"]["class"].as_str());
        return class.map(str::to_owned);
    }
    ["nodes", "floating_nodes"]
        .iter()
        .filter_map(|n| node[n].as_array())
        .flatten()
        .find_map(focused_in_sway)
}

const TERMINALS: [&str; 16] = [
    "alacritty",
    "kitty",
    "foot",
    "footclient",
    "wezterm",
    "org.wezfurlong.wezterm",
    "ghostty",
    "com.mitchellh.ghostty",
    "konsole",
    "org.kde.konsole",
    "org.gnome.terminal",
    "org.gnome.ptyxis",
    "xterm",
    "urxvt",
    "terminator",
    "tilix",
];

pub(crate) fn is_terminal(class: &str) -> bool {
    let class = class.to_lowercase();
    // Omarchy opens its terminal tools with classes such as "org.omarchy.btop".
    TERMINALS.contains(&class.as_str()) || class.starts_with("org.omarchy.")
}

/// What pasting needs from the clipboard. A trait because the order of the
/// steps is what matters, and that can be tested without a desktop.
trait Clipboard {
    fn save(&self) -> Option<Saved>;
    fn copy(&self, text: &str) -> Result<(), String>;
    fn paste(&self) -> Result<(), String>;
    fn restore(&self, saved: &Saved) -> Result<(), String>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Content {
    mime: String,
    bytes: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Saved {
    clipboard: Option<Content>,
    selection: Option<Content>,
}

/// One way of pasting on this desktop.
struct Pasting<'a> {
    desktop: &'a Desktop,
    keys: Option<Keys>,
    tool: TypingTool,
}

impl Pasting<'_> {
    /// Shift+Insert means the selection in many terminals and the clipboard
    /// everywhere else, so the text has to be in both.
    fn needs_selection(&self) -> bool {
        self.keys == Some(Keys::ShiftInsert)
    }
}

impl Clipboard for Pasting<'_> {
    fn save(&self) -> Option<Saved> {
        let clipboard = self.desktop.read(Board::Clipboard);
        if self.needs_selection() {
            // Even an empty selection has to be emptied again.
            let selection = self.desktop.read(Board::Selection);
            return Some(Saved {
                clipboard,
                selection,
            });
        }
        clipboard.map(|content| Saved {
            clipboard: Some(content),
            selection: None,
        })
    }

    fn copy(&self, text: &str) -> Result<(), String> {
        self.desktop.copy(text)?;
        if self.needs_selection()
            && let Err(e) = self.desktop.copy_to(Board::Selection, text)
        {
            log::warn!("the selection can't be used, so terminals may paste something else: {e}");
        }
        Ok(())
    }

    fn paste(&self) -> Result<(), String> {
        let keys = self.keys;
        let keys = keys.unwrap_or_else(|| Keys::usual(self.desktop.focused() == Focused::Terminal));
        self.desktop.press(keys, self.tool)
    }

    fn restore(&self, saved: &Saved) -> Result<(), String> {
        if self.needs_selection() {
            let restored = match &saved.selection {
                Some(content) => self.desktop.write(Board::Selection, content),
                None => {
                    let empty = self.desktop.reach(Board::Selection, Access::Clear, None);
                    empty.map(drop)
                }
            };
            if let Err(e) = restored {
                log::warn!("the previous selection couldn't be restored: {e}");
            }
        }
        match &saved.clipboard {
            Some(content) => self.desktop.write(Board::Clipboard, content),
            None => Ok(()),
        }
    }
}

fn paste(
    clipboard: &dyn Clipboard,
    text: &str,
    before_paste: Duration,
    before_restore: Duration,
) -> Outcome {
    let saved = clipboard.save();
    if let Err(e) = clipboard.copy(text) {
        log::warn!("{e}");
        return Outcome::Failed;
    }
    std::thread::sleep(before_paste);
    if let Err(e) = clipboard.paste() {
        log::warn!("{e}");
        // The text stays on the clipboard: that's where it is found now.
        return Outcome::Copied;
    }
    if let Some(saved) = saved {
        std::thread::sleep(before_restore);
        if let Err(e) = clipboard.restore(&saved) {
            log::warn!("the previous clipboard couldn't be restored: {e}");
        }
    }
    Outcome::Inserted
}

impl Inserter for Desktop {
    fn is_locked(&mut self) -> Option<bool> {
        lock::is_locked(&self.environment)
    }

    fn set_environment(&mut self, environment: Environment) {
        self.environment = environment;
    }

    fn insert(&mut self, text: &str, way: &Way) -> Outcome {
        let tool = way.tool;
        let keys = Keys::chosen(way.insert);
        let needs_keys = !matches!(way.insert, Insert::Script | Insert::None);
        // GNOME has ways of its own, unless someone chose a tool.
        if needs_keys && tool == TypingTool::Auto && desktop::is_gnome(&self.environment) {
            let mut gnome = std::mem::take(&mut self.gnome);
            let pasting = Pasting {
                desktop: self,
                keys,
                tool,
            };
            let copy = |text: &str| pasting.copy(text);
            let outcome = gnome.insert(&self.environment, text, way, &copy);
            self.gnome = gnome;
            return outcome;
        }
        if needs_keys && way.guards_lines && text.contains('\n') {
            return self.insert_lines(text, way);
        }
        match way.insert {
            Insert::Type => self.type_or_paste(text, tool),
            Insert::Paste | Insert::CtrlV | Insert::CtrlShiftV | Insert::ShiftInsert => {
                self.paste(text, keys, tool)
            }
            Insert::Script => self.or_copy(self.run_script(way.script.as_deref(), text), text),
            Insert::None => match self.copy(text) {
                Ok(()) => Outcome::OnClipboard,
                Err(e) => {
                    log::warn!("{e}");
                    Outcome::Failed
                }
            },
        }
    }
}

/// Copies text the user asked to have on the clipboard.
pub fn copy(environment: Environment, text: &str) -> Result<(), String> {
    Desktop::new(environment).copy(text)
}

/// The tools on this computer, whether they suit the desktop or not.
pub fn installed_tools() -> Vec<TypingTool> {
    let mut tools = tools::ALL.to_vec();
    tools.retain(|t| subprocess::is_installed(tools::name(*t)));
    tools
}

/// Whether one of them can type on this desktop.
pub fn can_type() -> bool {
    let session = Desktop::default().session();
    let suitable = tools::order(TypingTool::Auto, session, Job::Type);
    suitable
        .iter()
        .any(|t| subprocess::is_installed(tools::name(*t)))
}

#[cfg(test)]
mod tests;
