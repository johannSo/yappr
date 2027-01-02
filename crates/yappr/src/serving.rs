//! Only for other computers and phones: without a window and without waiting
//! for a desktop, until someone stops it. This is what runs in the container.

use crate::fakes;
use anyhow::{Context, Result, bail};
use std::{io, mem, ptr, sync::mpsc::channel, thread};
use yappr_core::{
    app::{App, Do},
    ipc::{self, Command, Listener},
    net::reach::Reach,
    paths::Paths,
};

pub fn run() -> Result<()> {
    let stop = Stop::hold()?;
    let reach = Reach::from_env()?;
    let paths = Paths::from_env()?;
    paths.create()?;
    let Some(listener) = Listener::bind(&paths)? else {
        bail!(
            "Yappr is already running with the files in {}",
            paths.data.display()
        );
    };
    let mut parts = fakes::parts(paths.clone());
    // Whoever started it here decides which version runs.
    parts.updater = None;
    parts.reach = reach.clone();
    let app = App::start(parts)?;
    let commands = app.clone();
    thread::spawn(move || listener.serve(|c, a| commands.command(c, a)));
    let stopping = app.clone();
    thread::spawn(move || {
        stop.wait();
        log::info!("stopping");
        stopping.act(Do::Quit);
    });
    // The way everyone else asks for it, because that says why it failed.
    ipc::send(&paths, &Command::Serve, |_| {}).context("sharing doesn't work")?;
    greet(&app, &reach);
    until_it_quits(&app);
    // Everything is saved by now. The usual way out would also tidy up the
    // engine, which crashes if it is in the middle of computing.
    // SAFETY: it only ends the process.
    unsafe { libc::_exit(0) }
}

/// Nobody sees a window, so the log says what is missing.
fn greet(app: &App, reach: &Reach) {
    let view = app.view();
    log::info!(
        "Yappr {} is ready for your other computers and phones on port {}; {} paired",
        yappr_core::version(),
        view.settings.computers.port,
        view.clients.len()
    );
    if view.settings.model.is_none() {
        log::warn!(
            "there is no model yet; see: yappr models list --all, then: yappr models install ID"
        );
    }
    if reach.addresses().is_empty() {
        log::warn!("there can't be a pairing code: {}", reach.problem());
    } else if view.clients.is_empty() {
        log::info!("get a pairing code with: yappr pair");
    }
}

fn until_it_quits(app: &App) {
    let (changed, changes) = channel();
    app.watch(move || _ = changed.send(()));
    while !app.view().quitting && changes.recv().is_ok() {}
}

/// Being asked to stop, by `docker stop` or Ctrl+C. The first process in a
/// container isn't stopped by either unless it listens for them.
struct Stop(libc::sigset_t);

impl Stop {
    /// Has to come before the first thread, because threads inherit it.
    fn hold() -> io::Result<Self> {
        // SAFETY: the set is valid from sigemptyset on, and only read after.
        let (set, error) = unsafe {
            let mut set = mem::zeroed();
            libc::sigemptyset(&raw mut set);
            libc::sigaddset(&raw mut set, libc::SIGTERM);
            libc::sigaddset(&raw mut set, libc::SIGINT);
            let error = libc::pthread_sigmask(libc::SIG_BLOCK, &raw const set, ptr::null_mut());
            (set, error)
        };
        match error {
            0 => Ok(Self(set)),
            error => Err(io::Error::from_raw_os_error(error)),
        }
    }

    fn wait(&self) {
        let mut which = 0;
        // SAFETY: both are valid. It only fails for a set that isn't.
        unsafe { libc::sigwait(&raw const self.0, &raw mut which) };
    }
}
