//! One plugin and one text: start it, listen to it, and leave nothing of it
//! behind if it's given up.

use super::Problem;
use crate::subprocess::feed;
use std::{
    fs,
    io::{self, Read},
    os::{
        fd::AsRawFd,
        unix::process::{CommandExt, ExitStatusExt},
    },
    path::Path,
    process::{Child, ChildStdout, Command, ExitStatus, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

/// Every version of Yappr that speaks to plugins the same way says the same.
const INTERFACE: &str = "1";
/// Marks everything a plugin starts, so it can be found again.
const MARK: &str = "YAPPR_PLUGIN_RUN";
/// An answer may always be this long, however short the text was.
const ALWAYS_ALLOWED: usize = 20_000;
/// How long the output may stay open after the plugin itself has ended. Bash
/// doesn't wait for everything a script starts.
const LAST_WORDS: Duration = Duration::from_millis(300);
/// How long a file that is just being saved is waited for.
const BEING_SAVED: Duration = Duration::from_millis(200);

/// What a plugin is told besides the text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Context {
    /// The languages spoken, best first.
    pub languages: Vec<String>,
}

/// Gives `text` to the plugin and returns its answer. `stop` is asked again
/// and again whether anyone still wants it.
///
/// The text goes in on stdin, and what the plugin complains about goes
/// nowhere: it could quote what was said.
pub fn run(
    file: &Path,
    text: &str,
    context: &Context,
    until: Instant,
    stop: &dyn Fn() -> bool,
) -> Result<String, Problem> {
    let mark = new_mark();
    let mut child = start(file, context, &mark)?;
    feed(&mut child, text.as_bytes());
    let at_most = ALWAYS_ALLOWED.max(text.len().saturating_mul(4));
    let answer = listen(&mut child, at_most, until, stop).and_then(|bytes| read(bytes, text));
    if answer.is_err() {
        // It hasn't been waited for, so the number is still its own.
        unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
        let _ = child.wait();
        stop_marked(&mark);
    } else {
        let _ = child.wait();
    }
    answer
}

fn new_mark() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    format!(
        "{}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed),
        now.unwrap_or_default().as_nanos()
    )
}

fn start(file: &Path, context: &Context, mark: &str) -> Result<Child, Problem> {
    let started = Instant::now();
    loop {
        let mut command = Command::new(file);
        command
            .env("YAPPR_PLUGIN", INTERFACE)
            .env("YAPPR_LANGUAGES", context.languages.join(" "))
            .env(MARK, mark)
            // A service may have been started without a locale. Python and
            // others take the text's encoding from it.
            .env("LC_ALL", "C.UTF-8")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0);
        if let Some(folder) = file.parent() {
            command.current_dir(folder);
        }
        return match command.spawn() {
            Ok(child) => Ok(child),
            Err(e)
                if e.kind() == io::ErrorKind::ExecutableFileBusy
                    && started.elapsed() < BEING_SAVED =>
            {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            Err(_) if !file.exists() => Err(Problem::Missing),
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Err(Problem::NotExecutable),
            Err(_) => Err(Problem::CantStart),
        };
    }
}

/// Everything it prints until it ends.
fn listen(
    child: &mut Child,
    at_most: usize,
    until: Instant,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<u8>, Problem> {
    let mut output = child.stdout.take();
    let mut said = Vec::new();
    let mut ended = None;
    loop {
        match &mut output {
            Some(pipe) if has_news(pipe) => {
                let mut chunk = [0; 8192];
                match pipe.read(&mut chunk) {
                    Ok(n @ 1..) => said.extend_from_slice(&chunk[..n]),
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Ok(_) | Err(_) => output = None,
                }
                if said.len() > at_most {
                    return Err(Problem::TooMuch);
                }
            }
            // Nothing new has come for a moment.
            Some(_) => {}
            None if ended.is_none() => std::thread::sleep(Duration::from_millis(1)),
            None => {}
        }
        if ended.is_none() {
            ended = how_it_ended(child).map(|status| (status, Instant::now()));
        }
        match ended {
            Some((status, _)) if !status.success() => return Err(Problem::Failed),
            // What it printed is in the pipe by now, but maybe not all read.
            Some((_, at)) if output.is_none() || at.elapsed() >= LAST_WORDS => return Ok(said),
            Some(_) => {}
            None if Instant::now() >= until => return Err(Problem::Slow),
            None => {}
        }
        if stop() {
            return Err(Problem::Stopped);
        }
    }
}

/// Waits a few milliseconds for something to read, or for the end.
fn has_news(pipe: &ChildStdout) -> bool {
    let mut asked = libc::pollfd {
        fd: pipe.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    unsafe { libc::poll(&mut asked, 1, 5) > 0 }
}

/// Looks without waiting for it, which would give its number away: it's still
/// needed for stopping what the plugin started.
fn how_it_ended(child: &Child) -> Option<ExitStatus> {
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let options = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
    let asked = unsafe { libc::waitid(libc::P_PID, child.id(), &mut info, options) };
    let (process, status) = unsafe { (info.si_pid(), info.si_status()) };
    if asked != 0 || process == 0 {
        return None;
    }
    Some(ExitStatus::from_raw(match info.si_code {
        libc::CLD_EXITED => (status & 0xff) << 8,
        // A signal ended it.
        _ => status.max(1),
    }))
}

/// A process can leave its group, but it takes its variables along.
fn stop_marked(mark: &str) {
    let mark = format!("{MARK}={mark}");
    // Some may start others while the list is being read.
    for _ in 0..20 {
        let marked = marked(mark.as_bytes());
        if marked.is_empty() {
            return;
        }
        for process in marked {
            unsafe { libc::kill(process, libc::SIGKILL) };
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    log::warn!("a plugin's processes can't be stopped");
}

fn marked(mark: &[u8]) -> Vec<i32> {
    let processes = fs::read_dir("/proc").into_iter().flatten().flatten();
    processes
        .filter_map(|p| p.file_name().to_str()?.parse().ok())
        .filter(|process: &i32| {
            // Ended ones have no variables, and those of others can't be read.
            fs::read(format!("/proc/{process}/environ"))
                .is_ok_and(|all| all.split(|b| *b == 0).any(|variable| variable == mark))
        })
        .collect()
}

/// Makes a text of what the plugin printed. Most tools end it with a line
/// break of their own, so it ends the way `given` did.
fn read(answer: Vec<u8>, given: &str) -> Result<String, Problem> {
    let answer = String::from_utf8(answer).map_err(|_| Problem::Garbage)?;
    let answer = answer
        .replace("\r\n", "\n")
        .replace(['\r', '\u{85}', '\u{2028}', '\u{2029}'], "\n");
    if answer
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err(Problem::Garbage);
    }
    if answer.trim().is_empty() {
        return Err(Problem::Nothing);
    }
    let end = &given[given.trim_end_matches('\n').len()..];
    Ok(answer.trim_end_matches('\n').to_owned() + end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::testing::Temp;
    use std::{os::unix::fs::PermissionsExt, path::PathBuf};

    fn plugin(temp: &Temp, script: &str) -> PathBuf {
        let file = temp.0.join("plugin");
        fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        file
    }

    fn soon(milliseconds: u64) -> Instant {
        Instant::now() + Duration::from_millis(milliseconds)
    }

    fn ask(script: &str, text: &str) -> Result<String, Problem> {
        let temp = Temp::new();
        let file = plugin(&temp, script);
        run(&file, text, &Context::default(), soon(10_000), &|| false)
    }

    /// Runs a script that hangs, and returns the processes that wrote their
    /// numbers into the file `$1` stands for.
    fn numbers(file: &Path) -> Vec<i32> {
        let all = fs::read_to_string(file).unwrap_or_default();
        all.lines().filter_map(|l| l.trim().parse().ok()).collect()
    }

    fn is_alive(process: i32) -> bool {
        // One that ended may still be waited for by nobody.
        fs::read_to_string(format!("/proc/{process}/stat"))
            .is_ok_and(|s| !s.rsplit(") ").next().unwrap_or("Z").starts_with('Z'))
    }

    fn assert_gone(processes: &[i32]) {
        let started = Instant::now();
        while processes.iter().any(|p| is_alive(*p)) {
            assert!(started.elapsed() < Duration::from_secs(5), "still there");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_text_comes_back_changed() {
        assert_eq!(ask("tr a-z A-Z", "hello you").unwrap(), "HELLO YOU");
        assert_eq!(ask("cat", "Grüße, 世界 👋").unwrap(), "Grüße, 世界 👋");
    }

    #[test]
    fn the_text_is_given_exactly_and_never_as_an_argument() {
        assert_eq!(ask("wc -c", "four").unwrap().trim(), "4");
        assert_eq!(ask("cat >/dev/null; echo $#", "four").unwrap(), "0");
    }

    #[test]
    fn a_plugin_knows_the_interface_and_the_languages() {
        let temp = Temp::new();
        let file = plugin(
            &temp,
            "echo \"$YAPPR_PLUGIN|$YAPPR_LANGUAGES|$LC_ALL|$(pwd -P)\"",
        );
        let context = Context {
            languages: vec!["de".into(), "en".into()],
        };
        let said = run(&file, "x", &context, soon(10_000), &|| false).unwrap();
        let folder = temp.0.canonicalize().unwrap();
        assert_eq!(said, format!("1|de en|C.UTF-8|{}", folder.display()));
    }

    #[test]
    fn a_line_break_at_the_end_is_the_tools_and_not_the_texts() {
        assert_eq!(ask("cat; echo", "one").unwrap(), "one");
        assert_eq!(ask("cat; echo; echo", "one\n").unwrap(), "one\n");
        assert_eq!(ask("cat", "one ").unwrap(), "one ");
        assert_eq!(
            ask("printf 'one\\r\\ntwo\\rthree\\n'", "x").unwrap(),
            "one\ntwo\nthree"
        );
    }

    #[test]
    fn a_long_text_goes_through_completely() {
        let long = "All of it. ".repeat(50_000);
        assert_eq!(ask("cat", &long).unwrap(), long);
        // One that doesn't read has nothing to wait for either.
        assert_eq!(ask("echo short", &long).unwrap(), "short");
    }

    #[test]
    fn a_plugin_that_prints_nothing_is_found_out() {
        assert_eq!(ask("cat >/dev/null", "x"), Err(Problem::Nothing));
        assert_eq!(ask("echo; echo '  '", "x"), Err(Problem::Nothing));
    }

    #[test]
    fn a_plugin_that_fails_is_found_out_whatever_it_printed() {
        assert_eq!(ask("cat; exit 3", "x"), Err(Problem::Failed));
        assert_eq!(ask("cat; kill -SEGV $$", "x"), Err(Problem::Failed));
    }

    #[test]
    fn garbage_is_found_out() {
        assert_eq!(ask("printf '\\377\\376'", "x"), Err(Problem::Garbage));
        assert_eq!(ask("printf 'a\\000b'", "x"), Err(Problem::Garbage));
        // Colours for a terminal.
        assert_eq!(ask("printf '\\033[1mx'", "x"), Err(Problem::Garbage));
        assert_eq!(ask("printf 'a\\tb'", "x").unwrap(), "a\tb");
    }

    #[test]
    fn far_too_much_is_cut_off_long_before_the_end() {
        let started = Instant::now();
        assert_eq!(ask("yes", "x"), Err(Problem::TooMuch));
        assert!(started.elapsed() < Duration::from_secs(5));
        // A long text may become longer.
        let long = "x".repeat(10_000);
        assert_eq!(
            ask("cat; yes | head -c 25000", &long).unwrap().len(),
            34_999
        );
        assert_eq!(ask("yes | head -c 40001", &long), Err(Problem::TooMuch));
    }

    #[test]
    fn a_file_that_cant_run_says_why() {
        let temp = Temp::new();
        let ask = |file: &Path| run(file, "x", &Context::default(), soon(5000), &|| false);
        assert_eq!(ask(&temp.0.join("plugin")), Err(Problem::Missing));
        let file = plugin(&temp, "cat");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(ask(&file), Err(Problem::NotExecutable));
        fs::write(&file, "#!/no/such/shell\n").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(ask(&file), Err(Problem::CantStart));
        fs::write(&file, "just words\n").unwrap();
        assert_eq!(ask(&file), Err(Problem::CantStart));
    }

    #[test]
    fn a_hanging_plugin_is_stopped_with_everything_it_started() {
        let temp = Temp::new();
        let list = temp.0.join("list");
        // The second one leaves the group, the third its parent as well.
        let file = plugin(
            &temp,
            "sleep 60 & echo $! >>list
             setsid sh -c 'echo $$ >>list; sleep 60' &
             (setsid sh -c 'echo $$ >>list; exec sleep 60' &) &
             echo $$ >>list
             while [ $(wc -l <list) -lt 4 ]; do sleep 0.01; done
             touch ready
             wait",
        );
        let ready = temp.0.join("ready");
        let started = Instant::now();
        let over = || started.elapsed() > Duration::from_secs(30);
        // A busy computer may need long to start them all.
        let stop = || ready.exists() || over();
        let result = run(&file, "x", &Context::default(), soon(60_000), &stop);
        assert_eq!(result, Err(Problem::Stopped));
        let processes = numbers(&list);
        assert_eq!(processes.len(), 4);
        assert_gone(&processes);
    }

    #[test]
    fn a_slow_plugin_is_given_up_in_time() {
        let temp = Temp::new();
        let file = plugin(&temp, "sleep 30; cat");
        let started = Instant::now();
        let result = run(&file, "x", &Context::default(), soon(100), &|| false);
        assert_eq!(result, Err(Problem::Slow));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_plugin_that_fails_leaves_nothing_running_either() {
        let temp = Temp::new();
        let file = plugin(&temp, "setsid sleep 60 & echo $! >list; exit 1");
        let result = run(&file, "x", &Context::default(), soon(10_000), &|| false);
        assert_eq!(result, Err(Problem::Failed));
        assert_gone(&numbers(&temp.0.join("list")));
    }

    #[test]
    fn a_plugin_that_answers_may_leave_something_running() {
        let temp = Temp::new();
        let file = plugin(&temp, "cat; sleep 60 & echo $! >list");
        let started = Instant::now();
        let result = run(&file, "x", &Context::default(), soon(10_000), &|| false);
        assert_eq!(result.unwrap(), "x");
        assert!(started.elapsed() < Duration::from_secs(5));
        let left = numbers(&temp.0.join("list"));
        assert!(is_alive(left[0]));
        unsafe { libc::kill(left[0], libc::SIGKILL) };
    }
}
