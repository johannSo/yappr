//! Running small helper programs without ever hanging on them.

use std::{
    ffi::OsStr,
    io::{self, Read, Write},
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub struct Output {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Output {
    /// What the program said about its failure. Some say it on stdout.
    pub fn complaint(&self) -> String {
        let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_owned();
        [text(&self.stderr), text(&self.stdout)]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("; ")
    }
}

/// Runs `command`, or kills it after `timeout`.
///
/// Returns when the program itself exits. `wl-copy` leaves a child behind
/// that holds its output open for as long as it owns the clipboard, so
/// waiting for the end of the output would block until the next copy.
pub fn run(mut command: Command, stdin: Option<&[u8]>, timeout: Duration) -> io::Result<Output> {
    let started = Instant::now();
    let mut child = command
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(bytes) = stdin {
        feed(&mut child, bytes);
    }
    let stdout = child.stdout.take().map(collect);
    let stderr = child.stderr.take().map(collect);
    loop {
        if let Some(status) = child.try_wait()? {
            // On a busy computer the rest of the output takes a moment. A
            // program that says nothing may have left a child behind.
            let ended = Instant::now();
            while !(is_done(&stdout) && is_done(&stderr)) {
                let quiet = is_empty(&stdout) && is_empty(&stderr);
                let patience = if quiet { 30 } else { 1000 };
                if ended.elapsed() >= Duration::from_millis(patience) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            let take = |buffer: Collected| {
                buffer.map_or_else(Vec::new, |b| {
                    b.lock().map(|b| b.clone()).unwrap_or_default()
                })
            };
            return Ok(Output {
                status,
                stdout: take(stdout),
                stderr: take(stderr),
            });
        }
        if started.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "it didn't finish in time",
            ));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Runs a script the user wrote.
///
/// Nobody reads what it prints: that could be what was said, and a program it
/// leaves behind may hold its output open. After `timeout` everything the
/// script started is stopped along with it.
pub fn run_script(mut command: Command, stdin: &[u8], timeout: Duration) -> io::Result<ExitStatus> {
    let started = Instant::now();
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    feed(&mut child, stdin);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if started.elapsed() >= timeout {
            // It hasn't been waited for, so the number is still its own.
            unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
            let _ = child.wait();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "it didn't finish in time",
            ));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// On a thread: a program that doesn't read must not block us. One that exits
/// early breaks the pipe, and its status says why.
pub(crate) fn feed(child: &mut Child, bytes: &[u8]) {
    if let Some(mut pipe) = child.stdin.take() {
        let bytes = bytes.to_vec();
        std::thread::spawn(move || {
            let _ = pipe.write_all(&bytes);
        });
    }
}

type Collected = Option<Arc<Mutex<Vec<u8>>>>;

/// The thread that fills it lets go of it at the end.
fn is_done(buffer: &Collected) -> bool {
    buffer.as_ref().is_none_or(|b| Arc::strong_count(b) == 1)
}

fn is_empty(buffer: &Collected) -> bool {
    buffer
        .as_ref()
        .is_none_or(|b| b.lock().is_ok_and(|b| b.is_empty()))
}

fn collect(mut pipe: impl Read + Send + 'static) -> Arc<Mutex<Vec<u8>>> {
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let filling = buffer.clone();
    std::thread::spawn(move || {
        let mut chunk = [0; 8192];
        while let Ok(n @ 1..) = pipe.read(&mut chunk) {
            if let Ok(mut buffer) = filling.lock() {
                buffer.extend_from_slice(&chunk[..n]);
            }
        }
    });
    buffer
}

/// Whether `program` is somewhere in `PATH`.
pub fn is_installed(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| is_in(program, &path))
}

/// The same for another `PATH` than our own.
pub fn is_in(program: &str, path: &OsStr) -> bool {
    std::env::split_paths(path).any(|dir| is_executable(&dir.join(program)))
}

pub fn is_executable(file: &Path) -> bool {
    std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn all_of_a_long_output_arrives() {
        for _ in 0..20 {
            let out = run(
                sh("head -c 3000000 /dev/zero"),
                None,
                Duration::from_secs(5),
            );
            assert_eq!(out.unwrap().stdout.len(), 3_000_000);
        }
    }

    #[test]
    fn input_goes_in_and_output_comes_back() {
        let out = run(
            sh("cat; echo no >&2; exit 3"),
            Some("grüße".as_bytes()),
            Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!(out.stdout, "grüße".as_bytes());
        assert_eq!(out.status.code(), Some(3));
        assert_eq!(out.complaint(), "no; grüße");
    }

    #[test]
    fn a_hanging_program_is_stopped() {
        let started = Instant::now();
        let result = run(sh("sleep 30"), None, Duration::from_millis(100));
        assert_eq!(
            result.err().map(|e| e.kind()),
            Some(io::ErrorKind::TimedOut)
        );
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_child_left_behind_does_not_block() {
        let started = Instant::now();
        assert!(
            run(sh("sleep 5 & exit 0"), None, Duration::from_secs(4))
                .unwrap()
                .status
                .success()
        );
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn a_program_that_ignores_its_input_does_not_block() {
        let big = vec![b'x'; 1 << 20];
        assert!(
            run(sh("exit 0"), Some(&big), Duration::from_secs(5))
                .unwrap()
                .status
                .success()
        );
    }

    #[test]
    fn installed_programs_are_found() {
        assert!(is_installed("sh"));
        assert!(!is_installed("yappr-no-such-program"));
    }

    #[test]
    fn a_script_can_leave_something_behind() {
        let started = Instant::now();
        let status = run_script(sh("sleep 5 & exit 0"), b"", Duration::from_secs(4));
        assert!(status.unwrap().success());
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn a_hanging_script_is_stopped_with_everything_it_started() {
        let temp = crate::paths::testing::Temp::new();
        let late = temp.0.join("late");
        let mut command = sh("(sleep 1; echo late > \"$LATE\") & wait");
        command.env("LATE", &late);
        let result = run_script(command, b"", Duration::from_millis(100));
        assert_eq!(
            result.err().map(|e| e.kind()),
            Some(io::ErrorKind::TimedOut)
        );
        std::thread::sleep(Duration::from_millis(1300));
        assert!(!late.exists());
    }
}
