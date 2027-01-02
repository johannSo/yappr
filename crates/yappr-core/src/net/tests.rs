//! Two computers in one test process, over a real encrypted connection.

use super::{
    client::{Link, PairError, Put, Remote, pair},
    code::Code,
    identity::{Clients, Identity, Servers},
    protocol::{About, Inserted, Kind, Manage, Refusal, Status, Typing},
    reach::Reach,
    server::{Host, InsertAnswer, Server},
};
use crate::{
    engine::CancelToken,
    paths::testing::Temp,
    recording::Recording,
    worker::{
        Answer, Job, Problem, Request, Transcriber, Worker,
        fake::{Fixed, always},
    },
};
use std::{
    net::{IpAddr, Ipv4Addr},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};
use tokio::{
    io::copy_bidirectional,
    net::{TcpListener, TcpStream},
    sync::watch,
};

const HOME: &[IpAddr] = &[IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20))];

struct Desk {
    worker: Worker,
    managed: Mutex<Vec<Manage>>,
    typed: Mutex<Vec<String>>,
}

impl Host for Desk {
    fn transcribe(&self, job: Job) {
        self.worker.submit(job);
    }
    fn prepare(&self) {
        self.worker.prepare();
    }
    fn manage(&self, what: Manage) {
        self.managed.lock().unwrap().push(what);
    }
    fn insert(&self, text: String, answer: InsertAnswer) {
        self.typed.lock().unwrap().push(text);
        answer(Inserted::Typed);
    }
    fn clients_changed(&self) {}
}

struct Desktop {
    temp: Temp,
    runtime: tokio::runtime::Runtime,
    desk: Arc<Desk>,
    status: watch::Sender<Status>,
    server: Option<Server>,
    log: Arc<Mutex<Vec<String>>>,
    port: u16,
    reach: Reach,
}

fn about(name: &str) -> About {
    About {
        name: name.into(),
        kind: Kind::Laptop,
    }
}

impl Desktop {
    fn new(text: &str, takes: u64) -> Self {
        Self::at(Reach::default(), text, takes)
    }

    fn at(reach: Reach, text: &str, takes: u64) -> Self {
        let engine = Fixed::new(text, Duration::from_millis(takes));
        let log = engine.log.clone();
        let worker = Worker::start(always(engine), Some("m".into()), Duration::from_secs(60));
        let mut desktop = Self {
            temp: Temp::new(),
            runtime: super::runtime().unwrap(),
            desk: Arc::new(Desk {
                worker,
                managed: Mutex::default(),
                typed: Mutex::default(),
            }),
            status: watch::channel(Status::default()).0,
            server: None,
            log,
            port: 0,
            reach,
        };
        desktop.turn_on();
        desktop
    }

    fn turn_on(&mut self) {
        let identity = Arc::new(Identity::load_or_create(&self.temp.0).unwrap());
        let clients = Arc::new(Clients::load(&self.temp.0).unwrap());
        let server = self.runtime.block_on(Server::start(
            identity,
            clients,
            about("desktop"),
            self.port,
            self.reach.clone(),
            self.desk.clone(),
            self.status.subscribe(),
        ));
        let server = server.unwrap();
        self.port = server.port();
        self.server = Some(server);
    }

    fn turn_off(&mut self) {
        self.server = None;
        std::thread::sleep(Duration::from_millis(50));
    }

    fn server(&self) -> &Server {
        self.server.as_ref().unwrap()
    }

    /// A code that only has this computer's own address.
    fn code(&self, port: u16) -> String {
        let mut code = self.server().code_for(HOME).unwrap().0;
        code.addresses = vec![format!("127.0.0.1:{port}")];
        code.to_string()
    }

    fn pair(&self, port: u16) -> Result<super::identity::Server, PairError> {
        self.runtime
            .block_on(pair(&self.code(port), about("laptop")))
    }
}

struct Laptop {
    _temp: Temp,
    servers: Arc<Servers>,
    remote: Remote,
}

impl Laptop {
    fn new(desktop: &Desktop, server: super::identity::Server) -> Self {
        let temp = Temp::new();
        let servers = Arc::new(Servers::load(&temp.0).unwrap());
        servers.put(server.clone()).unwrap();
        let runtime = desktop.runtime.handle();
        let remote = Remote::start(runtime, server, servers.clone(), about("laptop"), || {});
        Self {
            _temp: temp,
            servers,
            remote,
        }
    }

    fn wait_for(&self, link: Link) {
        let started = Instant::now();
        while self.remote.view().link != link {
            let link = self.remote.view().link;
            assert!(started.elapsed() < Duration::from_secs(8), "still {link:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn dictate(&self, recording: &Arc<Recording>) -> (mpsc::Receiver<Answer>, CancelToken) {
        self.ask(recording, false)
    }

    fn ask(
        &self,
        recording: &Arc<Recording>,
        can_wait: bool,
    ) -> (mpsc::Receiver<Answer>, CancelToken) {
        let (tx, rx) = mpsc::channel();
        let cancel = CancelToken::new();
        self.remote.transcribe(Request {
            recording: recording.clone(),
            languages: vec!["en".into()],
            can_wait,
            cancel: cancel.clone(),
            answer: Box::new(move |a| tx.send(a).unwrap()),
        });
        (rx, cancel)
    }
}

fn together(text: &str, takes: u64) -> (Desktop, Laptop) {
    let desktop = Desktop::new(text, takes);
    let server = desktop.pair(desktop.port).unwrap();
    let laptop = Laptop::new(&desktop, server);
    laptop.wait_for(Link::Connected);
    (desktop, laptop)
}

const SOON: Duration = Duration::from_secs(8);

fn hi() -> Answer {
    Ok(Some("hi".into()))
}

fn speech() -> Vec<f32> {
    vec![0.1; 16_000]
}

/// A cable that can be pulled.
struct Cable {
    port: u16,
    pull: watch::Sender<bool>,
}

impl Cable {
    fn new(runtime: &tokio::runtime::Runtime, to: u16) -> Self {
        let (pull, pulled) = watch::channel(false);
        let listener = runtime.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
        let port = listener.local_addr().unwrap().port();
        runtime.spawn(async move {
            loop {
                let (mut a, _) = listener.accept().await.unwrap();
                let mut pulled = pulled.clone();
                if *pulled.borrow() {
                    continue;
                }
                tokio::spawn(async move {
                    let mut b = TcpStream::connect(("127.0.0.1", to)).await.unwrap();
                    tokio::select! {
                        _ = copy_bidirectional(&mut a, &mut b) => {}
                        _ = pulled.wait_for(|p| *p) => {}
                    }
                });
            }
        });
        Self { port, pull }
    }
}

#[test]
fn a_paired_laptop_gets_text_for_its_voice() {
    let (desktop, laptop) = together("hi", 10);
    let recording = Recording::new();
    let (answer, _) = laptop.dictate(&recording);
    for chunk in speech().chunks(480) {
        recording.push(chunk);
    }
    std::thread::sleep(Duration::from_millis(100));
    assert!(answer.try_recv().is_err());
    recording.finish();
    assert_eq!(answer.recv_timeout(SOON).unwrap(), hi());
    // It started loading before the end.
    assert_eq!(desktop.log.lock().unwrap()[0], "load m");
    assert_eq!(desktop.server().connected().len(), 1);
    assert_eq!(laptop.remote.view().about.name, "desktop");
}

#[test]
fn silence_and_problems_come_back_too() {
    let (_desktop, laptop) = together("fail", 0);
    let (answer, _) = laptop.dictate(&Recording::complete(speech()));
    assert_eq!(answer.recv_timeout(SOON).unwrap(), Err(Problem::Failed));
    let (_desktop, laptop) = together("hi", 0);
    let (answer, _) = laptop.dictate(&Recording::complete(vec![0.; 16_000]));
    assert_eq!(answer.recv_timeout(SOON).unwrap(), Ok(None));
}

#[test]
fn a_code_works_once_and_not_forever() {
    let desktop = Desktop::new("hi", 0);
    let code = desktop.code(desktop.port);
    let use_it = |code: &str| desktop.runtime.block_on(pair(code, about("laptop")));
    assert!(use_it(&code).is_ok());
    assert_eq!(use_it(&code), Err(PairError::Refused(Refusal::BadCode)));
    let code = desktop.code(desktop.port);
    desktop.server().expire_code();
    assert_eq!(use_it(&code), Err(PairError::Refused(Refusal::BadCode)));
    assert_eq!(use_it("yappr://nonsense"), Err(PairError::NotACode));
    // The next one is different, and works.
    let next = desktop.code(desktop.port);
    assert_ne!(code, next);
    assert!(use_it(&next).is_ok());
}

#[test]
fn a_code_has_the_addresses_of_the_network_it_is_in_now() {
    let desktop = Desktop::new("hi", 0);
    let at = |addresses: &[IpAddr]| desktop.server().code_for(addresses);
    let (home, _) = at(HOME).unwrap();
    assert_eq!(home.addresses, [format!("192.168.1.20:{}", desktop.port)]);
    let (work, _) = at(&["10.0.0.5".parse().unwrap()]).unwrap();
    assert_eq!(work.addresses, [format!("10.0.0.5:{}", desktop.port)]);
    assert_eq!(home.secret, work.secret, "it's still the same code");
    assert!(at(&[]).is_none());
    // Coming back doesn't make a new one either.
    assert_eq!(at(HOME).unwrap().0, home);
}

#[test]
fn behind_another_port_devices_learn_the_way_from_outside() {
    let reach = Reach::Told {
        addresses: HOME.to_vec(),
        port: Some(8000),
    };
    let desktop = Desktop::at(reach, "hi", 0);
    let (code, _) = desktop.server().code().unwrap();
    assert_eq!(code.addresses, ["192.168.1.20:8000"]);
    let known = desktop.pair(desktop.port).unwrap().addresses;
    assert!(known.contains(&"192.168.1.20:8000".to_owned()), "{known:?}");
    assert!(
        known.contains(&"desktop.local:8000".to_owned()),
        "{known:?}"
    );
    // Nothing from inside, except the way this test came.
    let inside = format!(":{}", desktop.port);
    let inside: Vec<_> = known.iter().filter(|a| a.ends_with(&inside)).collect();
    assert_eq!(inside, [&format!("127.0.0.1:{}", desktop.port)]);
}

#[test]
fn guessing_is_stopped() {
    let desktop = Desktop::new("hi", 0);
    let mut wrong = Code::parse(&desktop.code(desktop.port)).unwrap();
    let real = desktop.code(desktop.port);
    let mut last = None;
    for n in 0..9 {
        wrong.secret = [n; super::code::SECRET];
        last = desktop
            .runtime
            .block_on(pair(&wrong.to_string(), about("x")))
            .err();
    }
    assert_eq!(last, Some(PairError::Refused(Refusal::TooManyAttempts)));
    let result = desktop.runtime.block_on(pair(&real, about("x")));
    assert_eq!(result, Err(PairError::Refused(Refusal::TooManyAttempts)));
}

#[test]
fn a_removed_laptop_is_out_at_once() {
    let (desktop, laptop) = together("hi", 5_000);
    let recording = Recording::complete(speech());
    let (answer, _) = laptop.dictate(&recording);
    std::thread::sleep(Duration::from_millis(200));
    let id = desktop.server().connected()[0].clone();
    assert!(desktop.server().revoke(&id).unwrap());
    laptop.wait_for(Link::Refused(Refusal::NotPaired));
    assert_eq!(
        answer.recv_timeout(SOON).unwrap(),
        Err(Problem::Unreachable)
    );
    assert!(desktop.server().connected().is_empty());
}

#[test]
fn a_removed_laptop_can_be_paired_again() {
    let (desktop, laptop) = together("hi", 0);
    let id = desktop.server().connected()[0].clone();
    desktop.server().revoke(&id).unwrap();
    laptop.wait_for(Link::Refused(Refusal::NotPaired));
    // It keeps trying its old token, and that isn't guessing.
    for _ in 0..12 {
        let result = desktop.runtime.block_on(laptop.remote.sign_in_again());
        assert_eq!(result.err(), Some(PairError::Refused(Refusal::NotPaired)));
    }
    let code = desktop.code(desktop.port);
    let result = desktop.runtime.block_on(pair(&code, about("laptop")));
    assert!(result.is_ok());
}

#[test]
fn a_computer_has_two_connections_at_most() {
    let (desktop, laptop) = together("hi", 0);
    let sign_in = || desktop.runtime.block_on(laptop.remote.sign_in_again());
    let more: Vec<_> = (0..4).map(|_| sign_in()).collect();
    assert!(more.iter().all(Result::is_ok));
    let started = std::time::Instant::now();
    while desktop.server().connections() > 2 {
        assert!(started.elapsed() < SOON);
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn nobody_stays_connected_when_sharing_is_turned_off() {
    let (mut desktop, laptop) = together("hi", 0);
    // Off, and not "removed".
    desktop.turn_off();
    laptop.wait_for(Link::Off);
    // Some are still signing in when it happens.
    for pause in 0..12 {
        desktop.turn_on();
        let handle = desktop.runtime.handle().clone();
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| handle.block_on(laptop.remote.sign_in_again()).is_ok());
            }
            std::thread::sleep(Duration::from_millis(pause));
            desktop.turn_off();
        });
        let started = std::time::Instant::now();
        while Arc::strong_count(&desktop.desk) > 1 {
            assert!(started.elapsed() < SOON, "someone is still there");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[test]
fn a_different_certificate_is_refused() {
    let (mut desktop, laptop) = together("hi", 0);
    desktop.turn_off();
    std::fs::remove_file(desktop.temp.0.join("key.der")).unwrap();
    desktop.turn_on();
    laptop.wait_for(Link::WrongCertificate);
    let (answer, _) = laptop.dictate(&Recording::complete(speech()));
    assert_eq!(
        answer.recv_timeout(SOON).unwrap(),
        Err(Problem::Unreachable)
    );
}

#[test]
fn a_desktop_that_is_off_is_given_up_quickly_and_found_again() {
    let (mut desktop, laptop) = together("hi", 0);
    desktop.turn_off();
    laptop.wait_for(Link::Off);
    let started = Instant::now();
    let (answer, _) = laptop.dictate(&Recording::complete(speech()));
    assert_eq!(
        answer.recv_timeout(SOON).unwrap(),
        Err(Problem::Unreachable)
    );
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
    desktop.turn_on();
    laptop.wait_for(Link::Connected);
    let (answer, _) = laptop.dictate(&Recording::complete(speech()));
    assert_eq!(answer.recv_timeout(SOON).unwrap(), hi());
}

fn pulled_cable(when: Duration, record: Duration) {
    let desktop = Desktop::new("hi", 400);
    let cable = Cable::new(&desktop.runtime, desktop.port);
    let mut server = desktop.pair(cable.port).unwrap();
    server.addresses = vec![format!("127.0.0.1:{}", cable.port)];
    let laptop = Laptop::new(&desktop, server);
    laptop.wait_for(Link::Connected);
    let recording = Recording::new();
    let (answer, _) = laptop.dictate(&recording);
    let started = Instant::now();
    let mut pulled = false;
    while started.elapsed() < record || !pulled {
        if started.elapsed() < record {
            recording.push(&[0.1; 480]);
        } else {
            recording.finish();
        }
        if started.elapsed() > when && !pulled {
            pulled = true;
            cable.pull.send(true).unwrap();
            std::thread::sleep(Duration::from_millis(150));
            cable.pull.send(false).unwrap();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    recording.finish();
    assert_eq!(answer.recv_timeout(SOON).unwrap(), hi());
    // One answer, not two.
    assert!(answer.recv_timeout(Duration::from_millis(600)).is_err());
}

#[test]
fn a_connection_lost_while_recording_does_not_lose_anything() {
    pulled_cable(Duration::from_millis(200), Duration::from_millis(500));
}

#[test]
fn a_connection_lost_while_transcribing_does_not_lose_anything() {
    pulled_cable(Duration::from_millis(500), Duration::from_millis(300));
}

/// A recording that crashes the other computer would do so every time.
#[test]
fn a_connection_that_is_lost_again_and_again_is_given_up() {
    let (mut desktop, laptop) = together("hi", 60_000);
    let (answer, _) = laptop.dictate(&Recording::complete(speech()));
    let mut lost = 0;
    let given_up = loop {
        std::thread::sleep(Duration::from_millis(300));
        desktop.turn_off();
        lost += 1;
        desktop.turn_on();
        if let Ok(answer) = answer.recv_timeout(Duration::from_millis(200)) {
            break answer;
        }
        assert!(lost < 6, "it is still being sent");
        laptop.wait_for(Link::Connected);
    };
    assert_eq!((given_up, lost), (Err(Problem::Unreachable), 3));
}

#[test]
fn cancelling_reaches_the_desktop() {
    let (desktop, laptop) = together("hi", 5_000);
    let (answer, cancel) = laptop.dictate(&Recording::complete(speech()));
    let started = Instant::now();
    while !desktop
        .log
        .lock()
        .unwrap()
        .iter()
        .any(|l| l == "transcribe m")
    {
        assert!(started.elapsed() < SOON);
        std::thread::sleep(Duration::from_millis(5));
    }
    cancel.cancel();
    assert_eq!(answer.recv_timeout(SOON).unwrap(), Err(Problem::Cancelled));
    while desktop.desk.worker.is_busy() {
        assert!(started.elapsed() < Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn two_laptops_at_once_each_get_their_own_answer() {
    let (desktop, first) = together("hi", 100);
    let second = Laptop::new(&desktop, desktop.pair(desktop.port).unwrap());
    second.wait_for(Link::Connected);
    let (a, _) = first.dictate(&Recording::complete(speech()));
    let (b, _) = second.dictate(&Recording::complete(vec![0.; 16_000]));
    let (c, _) = first.dictate(&Recording::complete(speech()));
    assert_eq!(a.recv_timeout(SOON).unwrap(), hi());
    assert_eq!(b.recv_timeout(SOON).unwrap(), Ok(None));
    assert_eq!(c.recv_timeout(SOON).unwrap(), hi());
    assert_eq!(desktop.server().connected().len(), 2);
}

#[test]
fn a_file_from_one_laptop_waits_for_a_dictation_from_another() {
    let (desktop, first) = together("hi", 600);
    let second = Laptop::new(&desktop, desktop.pair(desktop.port).unwrap());
    second.wait_for(Link::Connected);
    let (file, _) = first.ask(&Recording::complete(speech()), true);
    let transcribed = || {
        let log = desktop.log.lock().unwrap();
        log.iter().filter(|l| *l == "transcribe m").count()
    };
    let started = Instant::now();
    while transcribed() == 0 {
        assert!(started.elapsed() < SOON);
        std::thread::sleep(Duration::from_millis(5));
    }
    let (dictation, _) = second.dictate(&Recording::complete(speech()));
    assert_eq!(dictation.recv_timeout(SOON).unwrap(), hi());
    assert!(file.try_recv().is_err());
    assert_eq!(file.recv_timeout(SOON).unwrap(), hi());
    assert_eq!(transcribed(), 3, "the file began twice");
}

#[test]
fn the_laptop_sees_and_changes_the_desktops_models() {
    let (desktop, laptop) = together("hi", 0);
    desktop
        .status
        .send_modify(|s| s.models = vec!["whisper-tiny".into()]);
    let started = Instant::now();
    while laptop.remote.view().status.models != ["whisper-tiny"] {
        assert!(started.elapsed() < SOON);
        std::thread::sleep(Duration::from_millis(5));
    }
    let order = Manage::Use {
        model: "whisper-tiny".into(),
    };
    laptop.remote.manage(order.clone());
    while desktop.desk.managed.lock().unwrap().is_empty() {
        assert!(started.elapsed() < SOON);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(*desktop.desk.managed.lock().unwrap(), [order]);
}

fn put(laptop: &Laptop, text: &str) -> Put {
    let (tx, rx) = mpsc::channel();
    let answer = Box::new(move |put| tx.send(put).unwrap());
    laptop.remote.insert(text.into(), answer);
    rx.recv_timeout(SOON).unwrap()
}

#[test]
fn only_who_is_allowed_to_types_here() {
    let (desktop, laptop) = together("hi", 0);
    desktop.status.send_modify(|s| s.typing = Typing::Allowed);
    let until = |typing| {
        let started = Instant::now();
        while laptop.remote.view().status.typing != typing {
            assert!(started.elapsed() < SOON);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    until(Typing::NotAllowed);
    assert_eq!(put(&laptop, "rm -rf"), Put::Answered(Inserted::NotAllowed));
    let id = desktop.server().connected()[0].clone();
    desktop.server().let_type(&id, true);
    desktop.status.send_modify(|_| {});
    until(Typing::Allowed);
    // Line breaks would run a command.
    assert_eq!(
        put(&laptop, " Grüße,\nTim\u{1b}[A "),
        Put::Answered(Inserted::Typed)
    );
    desktop.server().let_type(&id, false);
    assert_eq!(put(&laptop, "again"), Put::Answered(Inserted::NotAllowed));
    assert_eq!(*desktop.desk.typed.lock().unwrap(), ["Grüße, Tim [A"]);
}

#[test]
fn nothing_is_typed_later_when_the_desktop_is_off() {
    let (mut desktop, laptop) = together("hi", 0);
    desktop.turn_off();
    laptop.wait_for(Link::Off);
    assert_eq!(put(&laptop, "hello"), Put::NotSent);
    desktop.turn_on();
    laptop.wait_for(Link::Connected);
    std::thread::sleep(Duration::from_millis(100));
    assert!(desktop.desk.typed.lock().unwrap().is_empty());
}

#[test]
fn new_addresses_are_learned() {
    let (_desktop, laptop) = together("hi", 0);
    let known = &laptop.servers.list()[0].addresses;
    // Any of them may have answered first.
    assert!(
        known.iter().any(|a| a.starts_with("127.0.0.1:")),
        "{known:?}"
    );
    assert!(
        known.iter().any(|a| a.starts_with("desktop.local:")),
        "{known:?}"
    );
}

#[test]
fn strangers_get_nothing() {
    use std::io::{Read, Write};
    let desktop = Desktop::new("hi", 0);
    // Not even TLS.
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", desktop.port)).unwrap();
    stream.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    stream.set_read_timeout(Some(SOON)).unwrap();
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer);
    assert!(answer.len() < 32, "{answer:?}");
    // A token nobody gave out.
    let mut server = desktop.pair(desktop.port).unwrap();
    server.credentials.token = "00".repeat(32);
    let laptop = Laptop::new(&desktop, server);
    laptop.wait_for(Link::Refused(Refusal::NotPaired));
    assert!(desktop.log.lock().unwrap().is_empty());
}
