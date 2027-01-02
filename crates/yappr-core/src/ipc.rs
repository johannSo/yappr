//! How `yappr start` and friends talk to the process in the background: one
//! line of JSON each way over a Unix socket only this user can open.

use crate::paths::{Paths, private_dir};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::PermissionsExt,
            net::{UnixListener, UnixStream},
        },
    },
    time::Duration,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "kebab-case")]
pub enum Command {
    Show,
    Start,
    Stop,
    Toggle,
    Cancel,
    Status,
    /// Whether others can use this computer right now.
    Shared,
    Models,
    Install {
        model: String,
    },
    Remove {
        model: String,
    },
    Use {
        model: String,
    },
    Serve,
    Pair,
    Clients,
    Revoke {
        client: String,
    },
    /// Whether a paired device may put text at this computer's cursor.
    LetType {
        client: String,
        may: bool,
    },
    /// Pairs with the computer this code came from.
    Join {
        code: String,
    },
    Update,
    Quit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reply {
    Ok(String),
    /// What is happening while a longer command runs. More follows.
    Progress(String),
    Error(String),
}

/// Requests are short. Anything longer isn't one.
const LONGEST: u64 = 16 << 10;

/// The one place in the runtime folder, held for as long as the app runs.
pub struct Listener {
    socket: UnixListener,
    path: std::path::PathBuf,
    _lock: fs::File,
}

impl Listener {
    /// `None` if Yappr is running already.
    pub fn bind(paths: &Paths) -> Result<Option<Self>> {
        if !paths.runtime.exists() {
            private_dir(&paths.runtime)?;
        }
        let lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(paths.lock())
            .with_context(|| format!("can't open {}", paths.lock().display()))?;
        // The kernel lets go of the lock however the process ends, so a
        // socket left behind by a crash can safely be replaced.
        // SAFETY: a valid, open file.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Ok(None);
        }
        let path = paths.socket();
        match fs::remove_file(&path) {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                return Err(e).with_context(|| format!("can't replace {}", path.display()));
            }
            _ => {}
        }
        let socket = UnixListener::bind(&path)
            .with_context(|| format!("can't create {}", path.display()))?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        Ok(Some(Self {
            socket,
            path,
            _lock: lock,
        }))
    }

    /// Hands every request to `handle`, one after the other, so commands keep
    /// their order. `handle` must not block.
    pub fn serve(&self, mut handle: impl FnMut(Command, Answer)) {
        for stream in self.socket.incoming() {
            let Ok(stream) = stream else { continue };
            match read(&stream) {
                Ok(command) => handle(command, Answer(Some(stream))),
                Err(e) => Answer(Some(stream)).finish(Reply::Error(format!("{e:#}"))),
            }
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn read(stream: &UnixStream) -> Result<Command> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut line = String::new();
    BufReader::new(stream.take(LONGEST)).read_line(&mut line)?;
    serde_json::from_str(&line).context("this Yappr doesn't know that command")
}

/// Where a reply goes. Dropping it says that something went wrong.
pub struct Answer(Option<UnixStream>);

impl Answer {
    /// For commands that didn't come from a command line.
    pub fn nobody() -> Self {
        Self(None)
    }

    fn write(&mut self, reply: &Reply) {
        if let Some(stream) = &mut self.0
            && let Ok(mut line) = serde_json::to_vec(reply)
        {
            line.push(b'\n');
            if stream.write_all(&line).is_err() {
                self.0 = None;
            }
        }
    }

    /// Whether anyone is still listening.
    pub fn progress(&mut self, text: String) -> bool {
        self.write(&Reply::Progress(text));
        self.0.is_some()
    }

    pub fn finish(mut self, reply: Reply) {
        self.write(&reply);
        self.0 = None;
    }

    pub fn ok(self, text: impl Into<String>) {
        self.finish(Reply::Ok(text.into()));
    }

    pub fn error(self, text: impl Into<String>) {
        self.finish(Reply::Error(text.into()));
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        self.write(&Reply::Error("Yappr stopped before it could answer".into()));
    }
}

/// Sends a command. `None` if Yappr isn't running.
pub fn send(
    paths: &Paths,
    command: &Command,
    mut progress: impl FnMut(&str),
) -> Result<Option<String>> {
    let mut stream = match UnixStream::connect(paths.socket()) {
        Ok(stream) => stream,
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
            return Ok(None);
        }
        Err(e) => return Err(e).context("can't reach Yappr"),
    };
    let mut line = serde_json::to_vec(command)?;
    line.push(b'\n');
    stream.write_all(&line)?;
    for line in BufReader::new(stream).lines() {
        match serde_json::from_str(&line?)? {
            Reply::Ok(text) => return Ok(Some(text)),
            Reply::Progress(text) => progress(&text),
            Reply::Error(text) => bail!(text),
        }
    }
    bail!("Yappr didn't answer")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::testing::Temp;

    #[test]
    fn commands_are_answered_in_order() {
        let temp = Temp::new();
        let paths = temp.paths();
        assert_eq!(send(&paths, &Command::Status, |_| {}).unwrap(), None);
        let listener = Listener::bind(&paths).unwrap().unwrap();
        assert!(Listener::bind(&paths).unwrap().is_none());
        std::thread::spawn(move || {
            listener.serve(|command, mut answer| match command {
                Command::Status => {
                    answer.progress("half".into());
                    answer.ok("idle");
                }
                Command::Start => answer.error("no"),
                _ => {}
            });
        });
        let mut seen = Vec::new();
        let reply = send(&paths, &Command::Status, |p| seen.push(p.to_owned())).unwrap();
        assert_eq!(
            (reply.as_deref(), seen),
            (Some("idle"), vec!["half".to_owned()])
        );
        let error = |c| send(&paths, &c, |_| {}).unwrap_err().to_string();
        assert_eq!(error(Command::Start), "no");
        assert!(error(Command::Stop).contains("stopped before"));
        let mode = fs::metadata(paths.socket()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_socket_left_behind_does_not_get_in_the_way() {
        let temp = Temp::new();
        let paths = temp.paths();
        private_dir(paths.socket().parent().unwrap()).unwrap();
        drop(UnixListener::bind(paths.socket()).unwrap());
        // A program that another test starts right now has it for a moment too.
        while UnixStream::connect(paths.socket()).is_ok() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(paths.socket().exists());
        assert_eq!(send(&paths, &Command::Status, |_| {}).unwrap(), None);
        assert!(Listener::bind(&paths).unwrap().is_some());
    }
}
