//! Computers a phone can pair with, and what the phone says about them.
#![allow(dead_code)]

use std::{
    fs,
    net::Ipv4Addr,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};
use yappr_core::{
    net::{
        code::Code,
        identity::{Clients, Identity},
        protocol::{About, Inserted, Kind, Manage, Status, Typing},
        reach::Reach,
        server::{Host, InsertAnswer, Server},
    },
    worker::{
        Job, Problem, Worker,
        fake::{Fixed, always},
    },
};
use yappr_phone::{Event, Phone};

pub struct Desk {
    worker: Worker,
    typed: Mutex<Vec<String>>,
    /// The languages of each recording.
    languages: Mutex<Vec<Vec<String>>>,
    /// How long typing takes.
    slow: Duration,
    /// Says that every recording was cancelled, though nobody did that.
    confused: AtomicBool,
}

impl Host for Desk {
    fn transcribe(&self, job: Job) {
        self.languages.lock().unwrap().push(job.languages.clone());
        if self.confused.load(Ordering::Relaxed) {
            return (job.answer)(Err(Problem::Cancelled));
        }
        self.worker.submit(job);
    }
    fn prepare(&self) {}
    fn manage(&self, _: Manage) {}
    fn insert(&self, text: String, answer: InsertAnswer) {
        self.typed.lock().unwrap().push(text);
        let slow = self.slow;
        std::thread::spawn(move || {
            std::thread::sleep(slow);
            answer(Inserted::Typed);
        });
    }
    fn clients_changed(&self) {}
}

pub struct Computer {
    desk: Arc<Desk>,
    clients: Arc<Clients>,
    server: Option<Server>,
    pub status: tokio::sync::watch::Sender<Status>,
    runtime: tokio::runtime::Runtime,
    dir: PathBuf,
    name: String,
    port: u16,
}

impl Computer {
    /// One that always hears `words`, with how many milliseconds that and
    /// typing take.
    pub fn new(dir: &Path, name: &str, words: &str, transcribing: u64, typing: u64) -> Self {
        let dir = dir.join(name);
        fs::create_dir_all(&dir).unwrap();
        let engine = Fixed::new(words, Duration::from_millis(transcribing));
        let worker = Worker::start(always(engine), Some("m".into()), Duration::from_secs(60));
        let desk = Arc::new(Desk {
            worker,
            typed: Mutex::default(),
            languages: Mutex::default(),
            slow: Duration::from_millis(typing),
            confused: AtomicBool::new(false),
        });
        let runtime = yappr_link::runtime().unwrap();
        let status = tokio::sync::watch::channel(Status {
            typing: Typing::Allowed,
            ..Status::default()
        })
        .0;
        let mut computer = Self {
            desk,
            clients: Arc::new(Clients::load(&dir).unwrap()),
            server: None,
            status,
            runtime,
            dir,
            name: name.into(),
            port: 0,
        };
        computer.turn_on();
        computer
    }

    /// At the same port as before.
    pub fn turn_on(&mut self) {
        let server = self.runtime.block_on(Server::start(
            Arc::new(Identity::load_or_create(&self.dir).unwrap()),
            self.clients.clone(),
            About {
                name: self.name.clone(),
                kind: Kind::Computer,
            },
            self.port,
            Reach::default(),
            self.desk.clone(),
            self.status.subscribe(),
        ));
        let server = server.unwrap();
        self.port = server.port();
        self.server = Some(server);
    }

    pub fn port(&self) -> u16 {
        self.server.as_ref().unwrap().port()
    }

    /// One that leads to this port, which may be that of a cable.
    pub fn code(&self, port: u16) -> String {
        let here = [Ipv4Addr::LOCALHOST.into()];
        let mut code: Code = self.server.as_ref().unwrap().code_for(&here).unwrap().0;
        code.addresses = vec![format!("127.0.0.1:{port}")];
        code.to_string()
    }

    pub fn let_phone_type(&self) {
        let phone = self.clients.list()[0].id.clone();
        self.clients.let_type(&phone, true).unwrap();
    }

    pub fn confuse(&self) {
        self.desk.confused.store(true, Ordering::Relaxed);
    }

    /// As if someone removed it in the window.
    pub fn forget_phone(&self) {
        let phone = self.clients.list()[0].id.clone();
        self.server.as_ref().unwrap().revoke(&phone).unwrap();
    }

    pub fn turn_off(&mut self) {
        self.server = None;
    }

    pub fn languages(&self) -> Vec<Vec<String>> {
        self.desk.languages.lock().unwrap().clone()
    }

    pub fn typed(&self) -> Vec<String> {
        self.desk.typed.lock().unwrap().clone()
    }
}

pub type Events = Arc<Mutex<Vec<Event>>>;

pub fn folder() -> PathBuf {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("yappr-phone-{}-{n}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn listening(dir: &Path) -> (Phone, Events) {
    let phone = Phone::open(&dir.join("phone"), "Pixel").unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    let seen = events.clone();
    phone.watch(move |e| seen.lock().unwrap().push(e.clone()));
    (phone, events)
}

#[track_caller]
pub fn until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(started.elapsed() < Duration::from_secs(20), "no {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// How the dictation with this number ended.
#[track_caller]
pub fn end(events: &Events, id: u64) -> Event {
    until("end", || {
        let events = events.lock().unwrap();
        let end = events.iter().find(|e| match e {
            Event::Text { id: i, .. }
            | Event::There { id: i, .. }
            | Event::Saved { id: i, .. }
            | Event::Nothing { id: i, .. }
            | Event::Failed { id: i, .. } => *i == id,
            _ => false,
        });
        end.cloned()
    })
}
