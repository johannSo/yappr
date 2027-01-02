//! A laptop with several computers that can transcribe for it. Whatever happens
//! to them, one of those that are left has the text, and only once.
//!
//! The computers are pretended, but the connections to them are real ones.

use std::{
    fs,
    net::{IpAddr, Ipv4Addr},
    path::Path,
    process::Command,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};
use tokio::sync::watch;
use yappr_core::{
    app::{App, Do, Parts},
    clean_up,
    engine::{CancelToken, EngineError},
    handy::Places,
    history::Entry,
    insert::{Inserter, Outcome, Way},
    ipc::{self, Command as Key, Listener},
    media::{Id, Players, Tell},
    net::{
        client::{Link, pair},
        identity::{Clients, Identity, Servers},
        protocol::{About, Inserted, Kind, Machine, Manage, Status},
        reach::Reach,
        server::{Host, InsertAnswer, Server},
    },
    order::Who,
    paths::Paths,
    recorder::{Microphone, OnAudio, OnLost},
    settings::{self, Settings},
    view::{FileStage, Notice, Phase},
    worker::{Answer, Engine, Job, Problem, fake::always},
};

/// Starting the app looks for an old autostart entry, so each test runs in a
/// process of its own that can't find the real one.
fn alone(test: &str, run: impl FnOnce(&Path)) {
    const FOLDER: &str = "YAPPR_TEST_ORDER_FOLDER";
    if let Some(folder) = std::env::var_os(FOLDER) {
        return run(Path::new(&folder));
    }
    let name = format!("yappr-order-{}-{test}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    fs::create_dir_all(&folder).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args([test, "--exact", "--nocapture"])
        .env_clear()
        .env("PATH", &folder)
        .env("HOME", &folder)
        .env(FOLDER, &folder)
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(&folder);
    let text = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{text}");
    let ran = String::from_utf8_lossy(&output.stdout).contains("1 passed");
    assert!(ran, "there is no test called {test}");
}

// --- The other computers ---

/// What one does with a recording.
#[derive(Clone, Copy, PartialEq)]
enum Does {
    Writes,
    TakesSeconds(u64),
    Fails,
    HasNoModel,
    IsFull,
    /// Says nothing until the test does it.
    GetsStuck,
}

struct Desk {
    name: &'static str,
    does: Mutex<Does>,
    /// How many seconds of sound came in, for each recording.
    asked: Mutex<Vec<f32>>,
    stuck: Mutex<Vec<Job>>,
}

impl Desk {
    fn words(&self) -> Answer {
        Ok(Some(self.name.to_owned()))
    }
}

impl Host for Desk {
    fn transcribe(&self, job: Job) {
        let length = job.pcm.len() as f32 / 16_000.;
        self.asked.lock().unwrap().push(length);
        let answer = match *self.does.lock().unwrap() {
            Does::Writes => self.words(),
            Does::Fails => Err(Problem::Failed),
            Does::HasNoModel => Err(Problem::NoModel),
            Does::IsFull => Err(Problem::Busy),
            Does::GetsStuck => return self.stuck.lock().unwrap().push(job),
            Does::TakesSeconds(seconds) => {
                let words = self.words();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(seconds));
                    (job.answer)(words);
                });
                return;
            }
        };
        (job.answer)(answer);
    }
    fn prepare(&self) {}
    fn manage(&self, _: Manage) {}
    fn insert(&self, _: String, answer: InsertAnswer) {
        answer(Inserted::Failed);
    }
    fn clients_changed(&self) {}
}

struct Computer {
    id: String,
    desk: Arc<Desk>,
    folder: std::path::PathBuf,
    runtime: tokio::runtime::Runtime,
    status: watch::Sender<Status>,
    server: Option<Server>,
    port: u16,
}

impl Computer {
    /// One that is on and paired with the laptop in `folder`.
    fn new(folder: &Path, name: &'static str) -> Self {
        let ready = Status {
            model: Some("m".into()),
            machine: Machine {
                cpu: 2.,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut computer = Self {
            id: String::new(),
            desk: Arc::new(Desk {
                name,
                does: Mutex::new(Does::Writes),
                asked: Mutex::default(),
                stuck: Mutex::default(),
            }),
            folder: folder.join(name),
            runtime: yappr_core::net::runtime().unwrap(),
            status: watch::channel(ready).0,
            server: None,
            port: 0,
        };
        fs::create_dir_all(&computer.folder).unwrap();
        computer.turn_on();
        let home = [IpAddr::V4(Ipv4Addr::LOCALHOST)];
        let code = computer.server.as_ref().unwrap().code_for(&home).unwrap().0;
        let about = About {
            name: "laptop".into(),
            kind: Kind::Laptop,
        };
        let paired = computer.runtime.block_on(pair(&code.to_string(), about));
        let paired = paired.unwrap();
        computer.id.clone_from(&paired.id);
        let identity = Paths::under(folder).identity();
        fs::create_dir_all(&identity).unwrap();
        Servers::load(&identity).unwrap().put(paired).unwrap();
        computer
    }

    fn turn_on(&mut self) {
        let server = self.runtime.block_on(Server::start(
            Arc::new(Identity::load_or_create(&self.folder).unwrap()),
            Arc::new(Clients::load(&self.folder).unwrap()),
            About {
                name: self.desk.name.into(),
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

    fn turn_off(&mut self) {
        self.server = None;
    }

    fn does(&self, what: Does) {
        *self.desk.does.lock().unwrap() = what;
    }

    fn who(&self) -> Who {
        Who::Computer(self.id.clone())
    }

    fn asked(&self) -> usize {
        self.desk.asked.lock().unwrap().len()
    }

    /// The stuck ones have their text after all.
    fn wakes_up(&self) {
        for job in self.desk.stuck.lock().unwrap().drain(..) {
            (job.answer)(self.desk.words());
        }
    }
}

// --- The laptop ---

struct Nothing;

impl Players for Nothing {
    fn start(&mut self, _: Tell) {}
    fn look(&mut self) {}
    fn ask(&mut self, _: &Id) {}
    fn pause(&mut self, _: &Id) {}
    fn play(&mut self, _: &Id) {}
}

/// A microphone that hears a tone.
#[derive(Default)]
struct Tone(Option<(Sender<()>, std::thread::JoinHandle<()>)>);

impl Microphone for Tone {
    fn start(&mut self, _: Option<&str>, mut on_audio: OnAudio, _: OnLost) -> anyhow::Result<()> {
        self.stop();
        let (stop, stopped) = channel::<()>();
        let thread = std::thread::spawn(move || {
            use std::sync::mpsc::RecvTimeoutError::Timeout;
            while stopped.recv_timeout(Duration::from_millis(30)) == Err(Timeout) {
                on_audio(&[0.1; 480]);
            }
        });
        self.0 = Some((stop, thread));
        Ok(())
    }

    fn stop(&mut self) {
        if let Some((stop, thread)) = self.0.take() {
            drop(stop);
            let _ = thread.join();
        }
    }
}

struct Cursor(Sender<String>);

impl Inserter for Cursor {
    fn insert(&mut self, text: &str, _: &Way) -> Outcome {
        self.0.send(text.to_owned()).unwrap();
        Outcome::Inserted
    }
}

/// The laptop's own model, which says "laptop" unless it should fail.
#[derive(Clone)]
struct Own(bool);

impl Engine for Own {
    fn load(&mut self, _: &str) -> Result<(), EngineError> {
        Ok(())
    }
    fn transcribe(
        &mut self,
        _: &str,
        _: &[f32],
        _: &[String],
        _: &CancelToken,
    ) -> Result<Option<String>, EngineError> {
        if self.0 {
            Ok(Some("laptop".into()))
        } else {
            Err(EngineError::Failed("as asked".into()))
        }
    }
    fn unload(&mut self) {}
    fn measure(&mut self, _: &str, _: &CancelToken) -> Result<(), EngineError> {
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Model {
    Works,
    Fails,
    None,
}

struct Laptop {
    app: App,
    paths: Paths,
    typed: Receiver<String>,
}

const SOON: u64 = 8;
/// Whoever is stuck gets twenty seconds, and four for each second of this
/// short recording.
const STUCK: u64 = 30;

impl Laptop {
    fn new(folder: &Path, order: &[Who], model: Model) -> Self {
        let paths = Paths::under(folder);
        paths.create().unwrap();
        fs::create_dir_all(&paths.runtime).unwrap();
        const MODEL: &str = "whisper-tiny.en";
        if model != Model::None {
            let models = paths.models();
            fs::create_dir_all(&models).unwrap();
            let file = fs::File::create(models.join("whisper-tiny.en-Q8_0.gguf")).unwrap();
            let entry = yappr_core::catalog::catalog().get(MODEL).unwrap();
            file.set_len(entry.file().size).unwrap();
        }
        let mut settings = Settings {
            setup_done: true,
            model: (model != Model::None).then(|| MODEL.into()),
            ..Default::default()
        };
        settings.computers.order = order.to_vec();
        settings.save(&paths.settings()).unwrap();
        let (tx, typed) = channel();
        let app = App::start(Parts {
            about: About {
                name: "laptop".into(),
                kind: Kind::Laptop,
            },
            paths: paths.clone(),
            microphone: Box::new(Tone::default()),
            inserter: Box::new(Cursor(tx)),
            players: Box::new(Nothing),
            engine: Some(always(Own(model == Model::Works))),
            clean_up: Box::new(clean_up::Helper::new("no-helper".into())),
            model_host: "http://127.0.0.1:1".into(),
            updater: None,
            handy: Places::from_env(),
            reach: Reach::default(),
        })
        .unwrap();
        let listener = Listener::bind(&paths).unwrap().unwrap();
        let commands = app.clone();
        std::thread::spawn(move || listener.serve(|c, a| commands.command(c, a)));
        Self { app, paths, typed }
    }

    /// The laptop is there once it knows everything about these.
    fn knows(self, computers: &[&Computer]) -> Self {
        for computer in computers {
            self.until_connected(computer);
        }
        self
    }

    fn link(&self, computer: &Computer) -> (Link, bool) {
        let view = self.app.view();
        let remote = view.remotes.iter().find(|r| r.id == computer.id).unwrap();
        (remote.link, remote.status.machine != Machine::default())
    }

    fn until_connected(&self, computer: &Computer) {
        self.until("the connection", SOON, || {
            (self.link(computer) == (Link::Connected, true)).then_some(())
        });
    }

    fn until_gone(&self, computer: &Computer) {
        self.until("the end of the connection", SOON, || {
            (self.link(computer).0 == Link::Off).then_some(())
        });
    }

    fn press(&self, key: &Key) {
        ipc::send(&self.paths, key, |_| {}).unwrap();
    }

    fn dictate(&self) {
        self.press(&Key::Start);
        wait(500);
        self.press(&Key::Stop);
    }

    #[track_caller]
    fn until<T>(&self, what: &str, seconds: u64, mut check: impl FnMut() -> Option<T>) -> T {
        let started = Instant::now();
        loop {
            if let Some(found) = check() {
                return found;
            }
            let view = self.app.view();
            assert!(
                started.elapsed().as_secs() < seconds,
                "waited for {what}: {:?}, {:?}",
                view.phase,
                view.notice
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Who wrote the text that is typed next.
    #[track_caller]
    fn writer(&self, seconds: u64) -> String {
        let text = self.typed.recv_timeout(Duration::from_secs(seconds));
        let view = self.app.view();
        text.unwrap_or_else(|_| panic!("no text: {:?}, {:?}", view.phase, view.notice))
    }

    /// Waits for the name on the pill of whoever has stepped in.
    #[track_caller]
    fn until_using(&self, name: Option<&str>, seconds: u64) {
        let notice = Notice::Using(name.map(str::to_owned));
        self.until("the name on the pill", seconds, || {
            (self.app.view().notice.as_ref() == Some(&notice)).then_some(())
        });
    }

    fn kept(&self) -> Vec<Entry> {
        self.app.history(|h| h.list("", 100).unwrap())
    }

    /// Every text was typed once, and nothing else is on its way.
    #[track_caller]
    fn is_done(&self, entries: usize) {
        self.until("the end", SOON, || {
            (self.app.view().phase == Phase::Idle).then_some(())
        });
        wait(500);
        assert!(self.typed.try_recv().is_err(), "something was typed twice");
        assert_eq!(self.kept().len(), entries);
    }

    /// The dictation failed, and its recording is in the history.
    fn until_failed(&self, seconds: u64) -> i64 {
        let entry = self.until("the notice", seconds, || match self.app.view().notice {
            Some(Notice::Failed { entry, .. }) => Some(entry),
            _ => None,
        });
        let kept = self.kept();
        assert_eq!(kept.len(), 1);
        assert!(kept[0].has_recording && kept[0].text.is_none());
        entry
    }

    fn change(&self, order: Vec<Who>) {
        let change = Box::new(|s: &mut Settings| s.computers.order = order);
        self.app.act(Do::Change(change));
    }
}

fn wait(milliseconds: u64) {
    std::thread::sleep(Duration::from_millis(milliseconds));
}

/// A laptop with a desktop and a mini PC, in this order and itself last.
fn three(folder: &Path, model: Model) -> (Computer, Computer, Laptop) {
    let desktop = Computer::new(folder, "desktop");
    let mini = Computer::new(folder, "mini");
    let order = [desktop.who(), mini.who(), Who::Here];
    let laptop = Laptop::new(folder, &order, model).knows(&[&desktop, &mini]);
    (desktop, mini, laptop)
}

macro_rules! test {
    ($name:ident, $folder:ident, $body:block) => {
        #[test]
        fn $name() {
            alone(stringify!($name), |$folder| $body);
        }
    };
}

test!(whoever_is_off_is_skipped_at_once, folder, {
    let (mut desktop, mut mini, laptop) = three(folder, Model::Works);
    laptop.dictate();
    assert_eq!(laptop.writer(SOON), "desktop");
    laptop.is_done(1);
    desktop.turn_off();
    laptop.until_gone(&desktop);
    laptop.press(&Key::Start);
    // It says so before a word is lost.
    laptop.until_using(Some("mini"), 1);
    wait(500);
    laptop.press(&Key::Stop);
    // No time went by with looking for the one that's off.
    assert_eq!(laptop.writer(1), "mini");
    laptop.is_done(2);
    mini.turn_off();
    laptop.until_gone(&mini);
    laptop.press(&Key::Start);
    laptop.until_using(None, 1);
    wait(500);
    laptop.press(&Key::Stop);
    assert_eq!(laptop.writer(1), "laptop");
    laptop.is_done(3);
    // Back again, and first again.
    mini.turn_on();
    desktop.turn_on();
    laptop.until_connected(&desktop);
    laptop.dictate();
    assert_eq!(laptop.writer(SOON), "desktop");
    assert_eq!((desktop.asked(), mini.asked()), (2, 1));
    laptop.is_done(4);
});

test!(the_next_one_gets_what_was_said_from_the_start, folder, {
    let (mut desktop, mini, laptop) = three(folder, Model::Works);
    laptop.press(&Key::Start);
    wait(1_000);
    desktop.turn_off();
    laptop.until_using(Some("mini"), SOON);
    wait(500);
    laptop.press(&Key::Stop);
    assert_eq!(laptop.writer(SOON), "mini");
    let length = mini.desk.asked.lock().unwrap()[0];
    assert!(length > 1.2, "only {length} s arrived");
    laptop.is_done(1);
});

test!(an_audio_file_goes_down_the_order_too, folder, {
    let (mut desktop, mini, laptop) = three(folder, Model::Works);
    let open = || {
        let speech = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/speech/jfk.wav");
        laptop.app.act(Do::CloseFile);
        laptop.until("room for it", SOON, || {
            laptop.app.view().file.is_none().then_some(())
        });
        laptop.app.act(Do::OpenFile(speech.into()));
    };
    let text = || {
        laptop.until("the text", SOON, || {
            match &laptop.app.view().file.as_ref()?.stage {
                FileStage::Done { text, .. } => Some(text.to_string()),
                _ => None,
            }
        })
    };
    open();
    assert_eq!(text(), "desktop");
    desktop.does(Does::Fails);
    open();
    assert_eq!(text(), "mini");
    // One that goes away in the middle of it is replaced as well.
    desktop.does(Does::GetsStuck);
    open();
    laptop.until("the recording", SOON, || {
        (desktop.asked() == 3).then_some(())
    });
    desktop.turn_off();
    assert_eq!(text(), "mini");
    assert_eq!((desktop.asked(), mini.asked()), (3, 2));
    laptop.is_done(0);
});

test!(whoever_goes_off_while_writing_is_replaced, folder, {
    let (mut desktop, mut mini, laptop) = three(folder, Model::Works);
    desktop.does(Does::GetsStuck);
    mini.does(Does::GetsStuck);
    laptop.dictate();
    laptop.until("the recording", SOON, || {
        (desktop.asked() > 0).then_some(())
    });
    desktop.turn_off();
    laptop.until_using(Some("mini"), SOON);
    laptop.until("the recording", SOON, || (mini.asked() > 0).then_some(()));
    mini.turn_off();
    assert_eq!(laptop.writer(SOON), "laptop");
    laptop.is_done(1);
});

test!(whoever_cannot_do_it_is_replaced, folder, {
    let (desktop, mini, laptop) = three(folder, Model::Works);
    let mut entries = 0;
    for does in [Does::Fails, Does::HasNoModel, Does::IsFull] {
        desktop.does(does);
        mini.does(Does::Writes);
        laptop.dictate();
        assert_eq!(laptop.writer(SOON), "mini");
        laptop.is_done(entries + 1);
        mini.does(does);
        laptop.dictate();
        assert_eq!(laptop.writer(SOON), "laptop");
        entries += 2;
        laptop.is_done(entries);
    }
    // Each was asked once each time.
    assert_eq!((desktop.asked(), mini.asked()), (6, 6));
});

test!(whoever_says_that_it_has_no_model_is_not_asked, folder, {
    let (desktop, _mini, laptop) = three(folder, Model::Works);
    desktop.status.send_modify(|s| s.model = None);
    laptop.until("the news", SOON, || {
        let view = laptop.app.view();
        let remote = view.remotes.iter().find(|r| r.id == desktop.id).unwrap();
        remote.status.model.is_none().then_some(())
    });
    laptop.dictate();
    assert_eq!(laptop.writer(SOON), "mini");
    assert_eq!(desktop.asked(), 0);
    laptop.is_done(1);
});

test!(
    a_stuck_one_is_given_up_and_its_late_text_is_ignored,
    folder,
    {
        let (desktop, mini, laptop) = three(folder, Model::Works);
        desktop.does(Does::GetsStuck);
        laptop.press(&Key::Start);
        let asked = Instant::now();
        wait(500);
        laptop.press(&Key::Stop);
        mini.does(Does::TakesSeconds(1));
        laptop.until_using(Some("mini"), STUCK);
        let waited = asked.elapsed().as_secs();
        assert!((20..STUCK).contains(&waited), "after {waited} s");
        // It's faster than the one that has it now, and still too late.
        desktop.wakes_up();
        assert_eq!(laptop.writer(SOON), "mini");
        desktop.wakes_up();
        laptop.is_done(1);
        assert_eq!((desktop.asked(), mini.asked()), (1, 1));
    }
);

test!(a_slow_one_that_works_is_not_given_up, folder, {
    let (desktop, mini, laptop) = three(folder, Model::Works);
    desktop.does(Does::TakesSeconds(15));
    laptop.dictate();
    assert_eq!(laptop.writer(STUCK), "desktop");
    assert_eq!(mini.asked(), 0);
    laptop.is_done(1);
});

test!(the_only_one_gets_more_time, folder, {
    let desktop = Computer::new(folder, "desktop");
    let order = [desktop.who(), Who::Here];
    let laptop = Laptop::new(folder, &order, Model::None).knows(&[&desktop]);
    desktop.does(Does::TakesSeconds(27));
    laptop.dictate();
    assert_eq!(laptop.writer(40), "desktop");
    laptop.is_done(1);
});

test!(if_all_of_them_fail_it_can_be_tried_again, folder, {
    let (desktop, mini, laptop) = three(folder, Model::Fails);
    desktop.does(Does::Fails);
    mini.does(Does::Fails);
    laptop.dictate();
    let entry = laptop.until_failed(SOON);
    laptop.is_done(1);
    assert_eq!((desktop.asked(), mini.asked()), (1, 1));
    // In the same order, and it ends again.
    laptop.app.act(Do::Retry { entry, here: false });
    laptop.until("the second try", SOON, || {
        (mini.asked() == 2 && laptop.app.view().retrying.is_empty()).then_some(())
    });
    assert_eq!(desktop.asked(), 2);
    assert!(laptop.kept()[0].text.is_none());
    mini.does(Does::Writes);
    laptop.app.act(Do::Retry { entry, here: false });
    let text = laptop.until("the text", SOON, || laptop.kept().pop()?.text);
    assert_eq!(text, "mini");
    assert_eq!((desktop.asked(), mini.asked()), (3, 3));
    laptop.is_done(1);
});

test!(trying_again_can_put_the_text_at_the_cursor, folder, {
    let (desktop, mini, laptop) = three(folder, Model::Fails);
    desktop.does(Does::Fails);
    mini.does(Does::Fails);
    laptop.dictate();
    let entry = laptop.until_failed(SOON);
    mini.does(Does::Writes);
    laptop.app.act(Do::RetryAndInsert { entry });
    assert_eq!(laptop.writer(SOON), "mini");
    laptop.is_done(1);
    assert_eq!(laptop.kept()[0].text.as_deref(), Some("mini"));
});

test!(cancelling_stops_all_of_it, folder, {
    let (desktop, mini, laptop) = three(folder, Model::Works);
    desktop.does(Does::Fails);
    mini.does(Does::GetsStuck);
    laptop.dictate();
    laptop.until("the recording", SOON, || (mini.asked() > 0).then_some(()));
    laptop.press(&Key::Cancel);
    laptop.until("the end", SOON, || {
        (laptop.app.view().phase == Phase::Idle).then_some(())
    });
    laptop.until("the news", SOON, || {
        let stuck = mini.desk.stuck.lock().unwrap();
        stuck[0].cancel.is_cancelled().then_some(())
    });
    mini.wakes_up();
    laptop.is_done(0);
    assert_eq!(laptop.app.view().notice, None);
});

test!(a_new_order_counts_for_what_is_being_said, folder, {
    let (mut desktop, mini, laptop) = three(folder, Model::Works);
    laptop.press(&Key::Start);
    wait(300);
    laptop.change(vec![desktop.who(), Who::Here, mini.who()]);
    wait(100);
    desktop.turn_off();
    laptop.until_using(None, SOON);
    laptop.press(&Key::Stop);
    assert_eq!(laptop.writer(SOON), "laptop");
    assert_eq!(mini.asked(), 0);
    laptop.is_done(1);
    // Whoever has it already keeps it.
    laptop.press(&Key::Start);
    wait(300);
    laptop.change(vec![mini.who()]);
    wait(300);
    laptop.press(&Key::Stop);
    assert_eq!(laptop.writer(SOON), "laptop");
    laptop.is_done(2);
    laptop.dictate();
    assert_eq!(laptop.writer(SOON), "mini");
    laptop.is_done(3);
});

test!(whoever_is_left_out_is_never_asked, folder, {
    let desktop = Computer::new(folder, "desktop");
    let mini = Computer::new(folder, "mini");
    let laptop = Laptop::new(folder, &[desktop.who()], Model::Works).knows(&[&desktop, &mini]);
    desktop.does(Does::Fails);
    laptop.dictate();
    laptop.until_failed(SOON);
    laptop.is_done(1);
    assert_eq!(mini.asked(), 0);
});

test!(a_computer_can_be_forgotten_at_any_time, folder, {
    let (desktop, mini, laptop) = three(folder, Model::Works);
    laptop.press(&Key::Start);
    wait(300);
    // The one that would be next, and then the one that has it.
    let computer = mini.id.clone();
    laptop.app.act(Do::Forget { computer });
    wait(200);
    let computer = desktop.id.clone();
    laptop.app.act(Do::Forget { computer });
    laptop.until_using(None, SOON);
    laptop.press(&Key::Stop);
    assert_eq!(laptop.writer(SOON), "laptop");
    laptop.is_done(1);
    assert_eq!(laptop.app.view().settings.computers.order, [Who::Here]);
    let (saved, _) = settings::load(&laptop.paths).unwrap();
    assert_eq!(saved.computers.order, [Who::Here]);
});

test!(an_id_that_nobody_has_is_no_problem, folder, {
    let desktop = Computer::new(folder, "desktop");
    let gone = Who::Computer("0123".into());
    let order = [gone, desktop.who(), Who::Here];
    let laptop = Laptop::new(folder, &order, Model::Works).knows(&[&desktop]);
    laptop.dictate();
    assert_eq!(laptop.writer(SOON), "desktop");
    // Nobody stepped in for a computer that isn't there.
    assert_eq!(laptop.app.view().stepping_in(), None);
    laptop.is_done(1);
});
