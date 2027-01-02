use crate::{background, fakes, serving};
use anyhow::{Context, Result, bail};
use qrcode::{EcLevel, QrCode, render::unicode::Dense1x2};
use std::{
    io::{IsTerminal, Write},
    path::Path,
    process::ExitCode,
    time::{Duration, Instant},
};
use yappr_core::{
    audio_file::{self, Unusable},
    catalog::{self, catalog},
    clean_up,
    download::Store,
    engine::{self, CancelToken, LocalEngine, segments},
    ipc::{self, Command},
    net::reach,
    paths::Paths,
    service, settings,
    worker::{Engine as _, Problem, Speeds},
};

/// Prints a line. Whoever reads may stop early, as `head` does.
macro_rules! say {
    ($($words:tt)*) => {
        if writeln!(std::io::stdout(), $($words)*).is_err() {
            std::process::exit(0);
        }
    };
}

const HELP: &str = "\
Yappr turns what you say into text, on this computer or another one of yours.

yappr                    start, or show the window
yappr --background       start without a window
yappr start              start recording
yappr stop               stop and insert the text
yappr toggle             start or stop
yappr cancel             throw the recording away
yappr status             what Yappr is doing
  --shared               whether others can use this computer right now
yappr transcribe FILE    print what is said in an audio file
  --model ID             with this model
yappr models             the installed models
  list [--all]           the installed models, or every one there is
  install ID             download one
  remove ID              delete one
  use ID                 transcribe with this one
yappr serve              let your other computers use this one
  --foreground           and do nothing else, until it is stopped
yappr pair               print a code for another computer
  --qr                   and as a picture, for a phone
yappr pair CODE          use the computer this code comes from; with - instead
                         of the code, it is read from the input
yappr clients            the computers that may use this one
  list
  revoke NAME            stop letting one in
  typing NAME on|off     whether what is said there can be typed here
yappr update             install a new version that is ready
yappr quit               stop Yappr
";

pub fn run(args: &[String]) -> ExitCode {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match dispatch(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("yappr: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn dispatch(args: &[&str]) -> Result<()> {
    let model = |id: &str| id.to_owned();
    match args {
        [] => background::run(true),
        ["--background"] => background::run(false),
        // The old app's names keep working in people's key bindings.
        ["start"] => tell(&Command::Start),
        ["stop"] => tell(&Command::Stop),
        ["toggle" | "--toggle"] => tell(&Command::Toggle),
        ["cancel" | "--cancel"] => tell(&Command::Cancel),
        ["status"] => tell(&Command::Status),
        ["status", "--shared"] => tell(&Command::Shared),
        ["update"] => tell(&Command::Update),
        ["quit"] => tell(&Command::Quit),
        ["transcribe", file] => transcribe(Path::new(file), None),
        ["transcribe", file, "--model", id] | ["transcribe", "--model", id, file] => {
            transcribe(Path::new(file), Some(id))
        }
        ["models"] | ["models", "list"] => {
            if let Some(answer) = ask(&Command::Models)? {
                show(&answer);
            } else {
                let store = store(&Paths::from_env()?);
                let installed = store.installed(catalog());
                installed.iter().for_each(|m| say!("{}", m.id));
                if installed.is_empty() {
                    say!("No models are installed.");
                }
            }
            Ok(())
        }
        ["models", "list", "--all"] => {
            for m in catalog().speech_models() {
                let languages = match m.language_count() {
                    1 => "1 language".to_owned(),
                    n => format!("{n} languages"),
                };
                let limited = if m.non_commercial() {
                    ", not for paid work"
                } else {
                    ""
                };
                let size = catalog::size(m.file().size);
                say!("{:<42} {}, {languages}, {size}{limited}", m.id, m.name);
            }
            Ok(())
        }
        ["models", "install", id] => tell_running(&Command::Install { model: model(id) }),
        ["models", "remove", id] => tell_running(&Command::Remove { model: model(id) }),
        ["models", "use", id] => tell_running(&Command::Use { model: model(id) }),
        ["serve"] => tell_running(&Command::Serve),
        ["serve", "--foreground"] => serving::run(),
        ["pair"] => tell_running(&Command::Pair),
        ["pair", "--qr"] => {
            let answer = ask_running(&Command::Pair)?;
            if let Some(picture) = answer.lines().next().and_then(picture) {
                say!("{picture}");
            }
            say!("{answer}");
            Ok(())
        }
        // Without showing the code to everyone who can list processes.
        ["pair", "-"] => {
            let mut code = String::new();
            std::io::stdin().read_line(&mut code)?;
            let code = code.trim().to_owned();
            tell_running(&Command::Join { code })
        }
        ["pair", code] => tell_running(&Command::Join { code: model(code) }),
        ["clients"] | ["clients", "list"] => tell_running(&Command::Clients),
        ["clients", "revoke", client] => tell_running(&Command::Revoke {
            client: model(client),
        }),
        ["clients", "typing", client, may @ ("on" | "off")] => tell_running(&Command::LetType {
            client: model(client),
            may: *may == "on",
        }),
        // Not for people: the app starts itself with it, see `clean_up`.
        [clean_up::COMMAND, model] => clean_up::help(Path::new(model)),
        ["help" | "--help" | "-h"] => {
            say!("{}", HELP.trim_end());
            Ok(())
        }
        ["--version" | "-V" | "version"] => {
            say!("yappr {}", yappr_core::version());
            Ok(())
        }
        _ => bail!("that isn't a command; see: yappr help"),
    }
}

/// Sends a command. `None` if Yappr isn't running.
fn ask(command: &Command) -> Result<Option<String>> {
    let live = std::io::stderr().is_terminal();
    let answer = ipc::send(&Paths::from_env()?, command, |progress| {
        if live {
            eprint!("\r{progress}   ");
            let _ = std::io::stderr().flush();
        }
    });
    if live && matches!(command, Command::Install { .. }) {
        eprintln!();
    }
    answer
}

fn show(answer: &str) {
    if !answer.is_empty() {
        say!("{answer}");
    }
}

fn tell(command: &Command) -> Result<()> {
    if let Some(answer) = ask(command)? {
        show(&answer);
        return Ok(());
    }
    if std::os::unix::net::UnixStream::connect(Paths::from_env()?.old_socket()).is_ok() {
        bail!("the old Yappr is still running; quit it from its tray icon, then start the new one");
    }
    bail!("Yappr isn't running; start it with: yappr")
}

/// The same for commands that are worth starting Yappr for.
fn tell_running(command: &Command) -> Result<()> {
    show(&ask_running(command)?);
    Ok(())
}

fn ask_running(command: &Command) -> Result<String> {
    if let Some(answer) = ask(command)? {
        return Ok(answer);
    }
    // In a container it is the first program, which is either about to answer
    // or not there at all.
    if !reach::in_container() && !service::start() {
        // During a trial only the launcher knows which version should run.
        let program = match fakes::installed(&Paths::from_env()?) {
            Some(installed) => installed.launcher(),
            None => std::env::current_exe()?,
        };
        std::process::Command::new(program)
            .arg("--background")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .context("Yappr can't start")?;
    }
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(100));
        if let Some(answer) = ask(command)? {
            return Ok(answer);
        }
    }
    bail!("Yappr didn't start")
}

/// Two squares in each character, black on white whatever the terminal looks
/// like, because not every phone reads it the other way round.
fn picture(code: &str) -> Option<String> {
    let code = QrCode::with_error_correction_level(code, EcLevel::L).ok()?;
    let squares = code.render::<Dense1x2>().build();
    let lines: Vec<_> = squares
        .lines()
        .map(|line| format!("\x1b[30;107m{line}\x1b[0m"))
        .collect();
    Some(lines.join("\n"))
}

fn store(paths: &Paths) -> Store {
    Store::new(paths.models(), &fakes::model_host())
}

fn transcribe(file: &Path, model: Option<&str>) -> Result<()> {
    let paths = Paths::from_env()?;
    paths.create()?;
    let store = store(&paths);
    let (settings, _) = settings::load(&paths)?;
    let id = model
        .map(str::to_owned)
        .or(settings.model.clone())
        .context("no model is in use; pick one with --model, or: yappr models list --all")?;
    let model = catalog()
        .speech_models()
        .find(|m| m.id == id)
        .with_context(|| format!("there is no model called {id}; see: yappr models list --all"))?;
    if !store.is_installed(model) {
        bail!("{id} isn't installed; run: yappr models install {id}");
    }
    let cancel = CancelToken::new();
    let contents = audio_file::read(file, None, &cancel)
        .map_err(|e| anyhow::anyhow!("{}: {e}. {}", file.display(), e.more()))?;
    if contents.damaged {
        eprintln!("Part of this file is damaged, so some of the text may be missing.");
    }
    for device in engine::describe_devices() {
        log::debug!("device: {device}");
    }
    let speeds = Speeds::new(std::collections::HashMap::new(), Box::new(|_, _, _| {}));
    let mut engine = LocalEngine::new(store, paths.data.join("vad"), speeds);
    engine.load(&id)?;
    let started = Instant::now();
    let mut texts = Vec::new();
    for pcm in (0..).map_while(|n| contents.piece(n)) {
        let text = engine
            .transcribe(&id, &pcm, &settings.listen_for(), &cancel)
            .map_err(|e| match Problem::from(e) {
                Problem::OutOfMemory => anyhow::anyhow!("there isn't enough memory for this model"),
                other => anyhow::anyhow!("the model failed: {other:?}"),
            })?;
        texts.extend(text);
    }
    log::debug!("took {:.2} s", started.elapsed().as_secs_f64());
    if texts.is_empty() {
        eprintln!("{}.", Unusable::Silent);
    } else {
        say!("{}", segments::join(&texts));
    }
    Ok(())
}
