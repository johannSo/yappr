//! Keeps the model in a process of its own. Whatever goes wrong in there, a
//! crash, no memory or no end, costs this process and not the app.

use super::{Model, Trouble};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{Receiver, RecvTimeoutError, channel},
    time::Instant,
};

/// The hidden command that turns this program into the helper.
pub const COMMAND: &str = "clean-up-model";

/// What the helper needs besides the model.
const MEMORY: u64 = 300 << 20;

/// A line from the helper. What it gets are texts, one JSON string in a line.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    /// The model is loaded.
    Ready,
    Text(String),
    Problem(String),
}

/// Starts the helper when it's needed.
pub struct Helper {
    program: PathBuf,
    running: Option<Running>,
}

struct Running {
    child: Child,
    input: ChildStdin,
    replies: Receiver<Reply>,
    ready: bool,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Helper {
    pub fn new(program: PathBuf) -> Self {
        Self {
            program,
            running: None,
        }
    }

    fn running(&mut self, model: &Path) -> Result<&mut Running, Trouble> {
        // It may have died while nobody was looking.
        let gone = |r: &mut Running| !matches!(r.child.try_wait(), Ok(None));
        if self.running.as_mut().is_some_and(gone) {
            self.running = None;
        }
        if self.running.is_none() {
            self.running = Some(self.start(model)?);
        }
        self.running.as_mut().ok_or(Trouble::Crashed)
    }

    fn start(&self, model: &Path) -> Result<Running, Trouble> {
        let size = fs::metadata(model)
            .map_err(|e| Trouble::Failed(format!("the model can't be read: {e}")))?
            .len();
        let memory = fs::read_to_string("/proc/meminfo").unwrap_or_default();
        if available(&memory).is_some_and(|free| free < size + MEMORY) {
            // It would only push everything else out.
            return Err(Trouble::NoMemory);
        }
        let failed = |e: std::io::Error| Trouble::Failed(format!("the helper can't start: {e}"));
        let mut child = Command::new(&self.program)
            .arg(COMMAND)
            .arg(model)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(failed)?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(Trouble::Crashed);
        };
        let (send, replies) = channel();
        std::thread::Builder::new()
            .name("clean-up-reader".into())
            .spawn(move || {
                // Ends with the process, or with the first line that isn't one.
                for line in BufReader::new(output).lines().map_while(Result::ok) {
                    let Ok(reply) = serde_json::from_str(&line) else {
                        break;
                    };
                    if send.send(reply).is_err() {
                        break;
                    }
                }
            })
            .map_err(failed)?;
        Ok(Running {
            child,
            input,
            replies,
            ready: false,
        })
    }
}

/// How much memory programs can still get, in bytes.
fn available(meminfo: &str) -> Option<u64> {
    let line = meminfo
        .lines()
        .find_map(|l| l.strip_prefix("MemAvailable:"))?;
    let kilobytes: u64 = line.trim().trim_end_matches("kB").trim().parse().ok()?;
    Some(kilobytes << 10)
}

impl Running {
    fn next(&self, until: Instant) -> Result<Reply, Trouble> {
        let left = until.saturating_duration_since(Instant::now());
        self.replies.recv_timeout(left).map_err(|e| match e {
            RecvTimeoutError::Timeout => Trouble::Slow,
            RecvTimeoutError::Disconnected => Trouble::Crashed,
        })
    }

    fn answer(&mut self, text: &str, until: Instant) -> Result<String, Trouble> {
        while !self.ready {
            match self.next(until)? {
                Reply::Ready => self.ready = true,
                Reply::Problem(e) => return Err(Trouble::Failed(e)),
                Reply::Text(_) => return Err(Trouble::Crashed),
            }
        }
        // Pieces are far smaller than what fits into a pipe, so this can't
        // block when nobody reads.
        let mut line = serde_json::to_vec(text).map_err(|_| Trouble::Crashed)?;
        line.push(b'\n');
        self.input.write_all(&line).map_err(|_| Trouble::Crashed)?;
        match self.next(until)? {
            Reply::Text(text) => Ok(text),
            Reply::Problem(e) => Err(Trouble::Refused(e)),
            Reply::Ready => Err(Trouble::Crashed),
        }
    }
}

impl Model for Helper {
    fn prepare(&mut self, model: &Path) {
        if let Err(e) = self.running(model) {
            log::warn!("clean-up: {e}");
        }
    }

    fn answer(&mut self, model: &Path, text: &str, until: Instant) -> Result<String, Trouble> {
        let result = self.running(model)?.answer(text, until);
        // Only after a proper reply is it known what the next one belongs to. One
        // that is still loading wasn't asked yet, and can go on for the next text.
        let loading = self.running.as_ref().is_some_and(|r| !r.ready);
        match result {
            Ok(_) | Err(Trouble::Refused(_)) => {}
            Err(Trouble::Slow) if loading => {}
            _ => self.running = None,
        }
        result
    }

    fn release(&mut self) {
        self.running = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::testing::Temp;
    use std::time::Duration;

    const READY: &str = "echo '\"ready\"'";
    const LOOP: &str = "while read -r text; do echo \"{\\\"text\\\":\\\"$$\\\"}\"; done";

    /// A shell script in the place of the helper, and a small file in the place
    /// of the model.
    fn pretend(folder: &Temp, script: &str) -> Helper {
        let (draft, program) = (folder.0.join("draft"), folder.0.join("helper"));
        fs::write(&draft, format!("#!/bin/sh\n{script}\n")).unwrap();
        // Copied by another process: this one could still have the file open
        // while another test starts something, and then it can't be run.
        let mut copy = Command::new("install");
        let copied = copy.arg("-m755").args([&draft, &program]).status();
        assert!(copied.unwrap().success());
        fs::write(folder.0.join("model"), "model").unwrap();
        Helper::new(program)
    }

    fn ask(helper: &mut Helper, folder: &Temp, time: Duration) -> Result<String, Trouble> {
        let until = Instant::now() + time;
        helper.answer(&folder.0.join("model"), "Some words.", until)
    }

    const LONG: Duration = Duration::from_secs(20);
    const SHORT: Duration = Duration::from_millis(300);

    fn is_alive(pid: &str) -> bool {
        Path::new("/proc").join(pid).exists()
    }

    #[test]
    fn one_process_answers_all_texts_until_it_is_released() {
        let folder = Temp::new();
        let mut helper = pretend(&folder, &format!("{READY}\n{LOOP}"));
        helper.prepare(&folder.0.join("model"));
        let pid = ask(&mut helper, &folder, LONG).unwrap();
        assert_eq!(ask(&mut helper, &folder, LONG).unwrap(), pid);
        assert!(is_alive(&pid));
        helper.release();
        assert!(!is_alive(&pid));
        assert_ne!(ask(&mut helper, &folder, LONG).unwrap(), pid);
    }

    #[test]
    fn a_stuck_helper_is_given_up() {
        let folder = Temp::new();
        let script = format!("{READY}\nread -r text\nexec sleep 60");
        let mut helper = pretend(&folder, &script);
        let started = Instant::now();
        assert_eq!(ask(&mut helper, &folder, SHORT), Err(Trouble::Slow));
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(
            helper.running.is_none(),
            "its late answer can't be mixed up"
        );
    }

    #[test]
    fn a_model_that_loads_for_long_is_there_for_the_next_text() {
        let folder = Temp::new();
        let mut helper = pretend(&folder, &format!("sleep 1\n{READY}\n{LOOP}"));
        assert_eq!(ask(&mut helper, &folder, SHORT), Err(Trouble::Slow));
        let pid = helper.running.as_ref().unwrap().child.id().to_string();
        assert_eq!(ask(&mut helper, &folder, LONG).unwrap(), pid);
        helper.release();
        assert!(!is_alive(&pid));
    }

    #[test]
    fn after_a_crash_the_next_text_gets_a_new_helper() {
        // The first one is killed, as it is when memory runs out.
        let folder = Temp::new();
        let script = format!(
            "{READY}\nif [ ! -e \"$0.was-here\" ]; then : > \"$0.was-here\"; read -r text; \
             kill -KILL $$; fi\n{LOOP}"
        );
        let mut helper = pretend(&folder, &script);
        assert_eq!(ask(&mut helper, &folder, LONG), Err(Trouble::Crashed));
        assert!(ask(&mut helper, &folder, LONG).is_ok());
    }

    #[test]
    fn a_helper_that_died_while_it_was_idle_is_replaced() {
        let folder = Temp::new();
        let mut helper = pretend(&folder, &format!("{READY}\n{LOOP}"));
        let pid = ask(&mut helper, &folder, LONG).unwrap();
        assert!(
            Command::new("kill")
                .args(["-KILL", &pid])
                .status()
                .unwrap()
                .success()
        );
        let running = helper.running.as_mut().unwrap();
        while running.child.try_wait().unwrap().is_none() {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_ne!(ask(&mut helper, &folder, LONG).unwrap(), pid);
    }

    #[test]
    fn nonsense_is_not_an_answer() {
        for script in [
            "echo hello".to_owned(),
            format!("{READY}\nread -r text\necho hello"),
            format!("{READY}\nread -r text\n{READY}"),
            LOOP.to_owned() + " & exit 0",
        ] {
            let folder = Temp::new();
            let mut helper = pretend(&folder, &script);
            let answer = ask(&mut helper, &folder, LONG);
            assert_eq!(answer, Err(Trouble::Crashed), "{script}");
        }
    }

    #[test]
    fn a_problem_is_told() {
        let folder = Temp::new();
        let problem = "echo '{\"problem\":\"why\"}'";
        let mut helper = pretend(&folder, problem);
        let failed = Err(Trouble::Failed("why".into()));
        assert_eq!(ask(&mut helper, &folder, LONG), failed);

        let mut helper = pretend(
            &folder,
            &format!("{READY}\nread -r text\n{problem}\n{LOOP}"),
        );
        let refused = Err(Trouble::Refused("why".into()));
        assert_eq!(ask(&mut helper, &folder, LONG), refused);
        assert!(helper.running.is_some(), "it can still do other texts");
        assert!(ask(&mut helper, &folder, LONG).is_ok());
    }

    #[test]
    fn a_missing_helper_or_model_is_trouble_too() {
        let folder = Temp::new();
        let mut helper = Helper::new(folder.0.join("nothing"));
        let failed = |answer| matches!(answer, Err(Trouble::Failed(_)));
        assert!(failed(ask(&mut helper, &folder, LONG)));
        fs::write(folder.0.join("model"), "model").unwrap();
        assert!(failed(ask(&mut helper, &folder, LONG)));
    }

    #[test]
    fn without_enough_memory_nothing_starts() {
        assert_eq!(
            available("MemTotal: 9 kB\nMemAvailable:   2 kB\n"),
            Some(2048)
        );
        assert_eq!(available("nothing"), None);
        let folder = Temp::new();
        let mut helper = pretend(&folder, &format!("{READY}\n{LOOP}"));
        let model = fs::File::create(folder.0.join("model")).unwrap();
        // It has nothing in it and takes no space. Some file systems allow no
        // more than 16 TB.
        model.set_len(1 << 43).unwrap();
        assert_eq!(ask(&mut helper, &folder, LONG), Err(Trouble::NoMemory));
    }
}
