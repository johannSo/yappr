//! The process in the background. One thread owns every decision; slow work
//! happens on others, which report back through the same queue.

mod clean_up;
mod files;
mod gnome;
mod handy;
mod order;
mod plugins;
mod updates;

use crate::{
    audio_file::{Contents, Unusable},
    catalog::{LanguagePlan, catalog},
    clean_up as model_for_clean_up,
    clock::ago,
    dictation::{Action, Id, Input, Machine as Dictation, SHORTEST},
    download::{self, DownloadError, Stop, Store},
    engine::{CancelToken, LocalEngine, Processor},
    handy::{Found, Outcome as FromHandy, Places},
    history::{self, History},
    insert::{Environment, Inserter, Outcome, Way},
    ipc::{self, Command},
    keeper::{self, News, Order, Said},
    live::Words,
    machine,
    media::{Media, Players},
    net::{
        client::{self, PairError, Remote},
        identity::{Clients, Identity, Server as Paired, Servers, now},
        protocol::{
            About, Download, DownloadProblem, Inserted, Manage, Status, Typing, UpdateProblem,
        },
        reach::Reach,
        server::{Host, InsertAnswer, Server},
    },
    order::{Round, Who},
    paths::Paths,
    plugins::for_the_cursor,
    recorder::{Levels, Microphone},
    recording::Recording,
    service,
    settings::{self, Origin, Refused, Settings},
    tray::Tray,
    update::Updater,
    view::{self, Keys, Notice, View},
    vocab,
    worker::{Answer, Engines, Follow, Job, Problem, Request, Speeds, Transcriber, Worker},
};
use clean_up::For;
pub use clean_up::{Get, Shown as CleanUp};

use anyhow::{Context, Result};
use order::Again;
use semver::Version;
use std::{
    collections::{HashMap, HashSet},
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, RwLock, Weak,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::{Duration, Instant},
};
use tokio::sync::watch;

/// The parts that need real hardware, so tests can bring their own.
pub struct Parts {
    /// How this computer introduces itself.
    pub about: About,
    pub paths: Paths,
    pub microphone: Box<dyn Microphone>,
    pub inserter: Box<dyn Inserter>,
    pub players: Box<dyn Players>,
    /// `None` is the real speech engine.
    pub engine: Option<Engines>,
    /// Cleans up texts, if the user wants that.
    pub clean_up: Box<dyn model_for_clean_up::Model>,
    pub model_host: String,
    /// `None` if something else takes care of new versions.
    pub updater: Option<Updater>,
    /// Where to look for Handy.
    pub handy: Places,
    /// Where other devices find this computer.
    pub reach: Reach,
}

type Change = Box<dyn FnOnce(&mut Settings) + Send>;
type PairAnswer = Box<dyn FnOnce(Result<(), PairError>) + Send>;

/// What the window asks for.
pub enum Do {
    Change(Change),
    /// Uses it as soon as it's there, if `take` is set.
    Download {
        model: String,
        take: bool,
    },
    StopDownload {
        model: String,
    },
    Use {
        model: String,
    },
    Delete {
        model: String,
    },
    /// The same on a paired computer.
    Manage {
        computer: String,
        what: Manage,
    },
    Pair {
        code: String,
        answer: PairAnswer,
    },
    /// Stops using a paired computer.
    Forget {
        computer: String,
    },
    /// Stops letting one use this computer.
    Revoke {
        client: String,
    },
    /// Whether a paired device may put text at this computer's cursor.
    LetType {
        client: String,
        may: bool,
    },
    /// Transcribes a failed recording into the history.
    Retry {
        entry: i64,
        here: bool,
    },
    /// The same, but the text goes to the cursor.
    RetryAndInsert {
        entry: i64,
    },
    /// Transcribes an audio file for the window, unless one is on its way.
    OpenFile(PathBuf),
    /// Goes on with it after a problem.
    TryFileAgain,
    /// Stops it, or forgets its text.
    CloseFile,
    /// Listens without recording, for the moving dots.
    Listen(bool),
    /// Keeps the text in the window instead of typing it.
    TryOut(bool),
    HistoryChanged,
    Autostart(bool),
    /// A desktop to type into has appeared or changed.
    Desktop(Environment),
    /// Asks GNOME for the key, or lets the user change it there.
    SetUpKey,
    /// Asks GNOME whether Yappr may press keys.
    AllowTyping,
    /// The user may have changed something in GNOME.
    LookAtGnome,
    /// Something may have changed in the plugins folder.
    LookAtPlugins,
    /// The window system can't show the pill.
    NoPill,
    /// The music goes on, even in the middle of a recording.
    LetPlay,
    /// Updates everything that still needs it.
    Update,
    UpdateLater,
    /// Everything about the clean-up model.
    CleanUp(Get),
    /// Takes over Handy's models, and its settings if asked to.
    TakeOver {
        settings: bool,
    },
    StopTakingOver,
    /// The window system is up, or there is none.
    Ready,
    /// Opens the window.
    Show,
    Dismiss,
    Quit,
}

enum Event {
    Do(Do),
    Command(Command, ipc::Answer),
    MicrophoneLost(Id),
    Captured(Id),
    Kept(News),
    Answered {
        id: Id,
        /// Tells which of those who were asked says it.
        token: CancelToken,
        answer: Answer,
    },
    /// What someone who is still speaking has said so far.
    Live(Id, Option<Words>),
    Inserted {
        id: Id,
        outcome: Outcome,
    },
    Retried {
        entry: i64,
        token: CancelToken,
        answer: Answer,
    },
    FileRead {
        id: u64,
        result: Result<Contents, Unusable>,
    },
    FileAnswered {
        id: u64,
        token: CancelToken,
        answer: Answer,
    },
    Progress {
        model: String,
        have: u64,
    },
    Downloaded {
        model: String,
        result: Result<(), DownloadError>,
    },
    Machine(crate::recommend::Machine),
    Measured,
    /// The newest version there is.
    Released(Result<Option<Version>, UpdateProblem>),
    Getting(u32),
    Got(Version, Result<(), UpdateProblem>),
    RemotesChanged,
    ClientsChanged,
    Managed(Manage),
    /// A paired phone has something for the cursor.
    InsertHere(String, InsertAnswer),
    InsertedHere,
    Paired(Result<Paired, PairError>, PairAnswer),
    Autostart(bool),
    OldApp(bool),
    CleanUp(clean_up::News),
    Gnome(crate::gnome::News),
    HandyFound(Option<Found>),
    /// In percent.
    MovingIn(u32),
    /// `None` if it was stopped.
    MovedIn(Option<Box<FromHandy>>),
    Plugins(plugins::News),
}

type Watcher = Box<dyn Fn() + Send + Sync>;

struct Outside {
    view: RwLock<Arc<View>>,
    watchers: RwLock<Vec<Watcher>>,
    server: Mutex<Option<Server>>,
}

/// A handle to the running app.
#[derive(Clone)]
pub struct App {
    events: Sender<Event>,
    outside: Arc<Outside>,
    history: Arc<Mutex<History>>,
    pub levels: Levels,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl App {
    pub fn start(parts: Parts) -> Result<Self> {
        parts.paths.create()?;
        let (settings, origin) = settings::load(&parts.paths)?;
        match &origin {
            Origin::Migrated(backup) => {
                log::info!(
                    "took over the old settings; they are backed up in {}",
                    backup.display()
                );
            }
            Origin::Damaged(kept) => {
                log::warn!("started with new settings; see {}", kept.display())
            }
            Origin::Loaded | Origin::New => {}
        }
        let history = History::open_or_away(&parts.paths)?;
        if !history.is_away() {
            keeper::pick_up(&history, &parts.paths, &[]);
        }
        let history = Arc::new(Mutex::new(history));
        let identity_dir = parts.paths.identity();
        let identity = Arc::new(Identity::load_or_create(&identity_dir)?);
        let clients = Arc::new(Clients::load(&identity_dir)?);
        let servers = Arc::new(Servers::load(&identity_dir)?);
        let runtime = crate::net::runtime().context("can't start the network threads")?;
        let (events, inbox) = channel();

        let known = lock(&history)
            .speeds()?
            .into_iter()
            .filter_map(|(model, processor, speed)| {
                let processor = match processor.as_str() {
                    "cpu" => Processor::Cpu,
                    "gpu" => Processor::Gpu,
                    _ => return None,
                };
                Some(((model, processor), speed))
            })
            .collect();
        let (saver, tell) = (history.clone(), events.clone());
        let speeds = Speeds::new(
            known,
            Box::new(move |model, processor, speed| {
                let processor = match processor {
                    Processor::Cpu => "cpu",
                    Processor::Gpu => "gpu",
                };
                if let Err(e) = lock(&saver).set_speed(model, processor, speed) {
                    log::warn!("{e:#}");
                }
                let _ = tell.send(Event::Measured);
            }),
        );
        let store = Store::new(parts.paths.models(), &parts.model_host);
        let real = parts.engine.is_none();
        let engine = parts.engine.unwrap_or_else(|| {
            let cache = parts.paths.data.join("vad");
            let (store, speeds) = (store.clone(), speeds.clone());
            Box::new(move |stuck| {
                let engine = LocalEngine::new(store.clone(), cache.clone(), speeds.clone());
                Box::new(if stuck > 0 {
                    engine.without_gpu()
                } else {
                    engine
                })
            })
        });
        let unload = unload_after(&settings);
        let worker = Worker::start(engine, settings.model.clone(), unload);
        let clean_up =
            clean_up::CleanUp::start(parts.clean_up, store.dir(), &parts.model_host, unload)?;

        let levels = Levels::default();
        let tell = events.clone();
        let keeper = keeper::start(history.clone(), &parts.paths, move |news| {
            let _ = tell.send(Event::Kept(news));
        });
        let microphone = microphone_thread(
            parts.microphone,
            levels.clone(),
            events.clone(),
            keeper.clone(),
        );
        let inserter = insert_thread(parts.inserter, events.clone());
        let media = Media::start(parts.players);
        let tell = events.clone();
        let tray = Tray::start(move || {
            let _ = tell.send(Event::Do(Do::Show));
        });

        let plugins = plugins::Plugins::start(&parts.paths);

        let view = View {
            about: parts.about,
            phase: view::Phase::Idle,
            notice: None,
            installed: Vec::new(),
            downloads: Vec::new(),
            machine: None,
            remotes: Vec::new(),
            clients: Vec::new(),
            sharing_problem: None,
            history: 0,
            retrying: HashSet::new(),
            file: None,
            keys: Keys::default(),
            show: 0,
            tried: None,
            live: None,
            autostart: false,
            old_app: false,
            gnome: None,
            clean_up: Default::default(),
            updates: Default::default(),
            handy: Default::default(),
            plugins: plugins.shown(),
            quitting: false,
            restarting: false,
            settings,
        };
        let outside = Arc::new(Outside {
            view: RwLock::new(Arc::new(view.clone())),
            watchers: RwLock::default(),
            server: Mutex::default(),
        });
        let app = Self {
            events: events.clone(),
            outside: outside.clone(),
            history: history.clone(),
            levels,
        };
        let updating = updates::Updating::load(parts.updater, &parts.paths);
        let mut hub = Hub {
            paths: parts.paths,
            dictation: Dictation::new(),
            jobs: HashMap::new(),
            again: None,
            agains: HashMap::new(),
            opened: None,
            files: 0,
            keeper,
            saving: 0,
            microphone,
            inserter,
            media,
            tray,
            hushed: None,
            worker,
            clean_up,
            speeds,
            store,
            agent: download::agent(),
            stops: HashMap::new(),
            followers: Vec::new(),
            taking: HashSet::new(),
            remotes: HashMap::new(),
            identity,
            clients,
            servers,
            status: watch::channel(Status::default()).0,
            runtime,
            history,
            updating,
            handy: parts.handy,
            reach: parts.reach,
            moving_in: None,
            plugins,
            listening: false,
            trying: false,
            notice_until: None,
            live: None,
            pill: true,
            gnome: None,
            real,
            last_use: Instant::now(),
            events,
            outside,
            view,
        };
        hub.begin();
        std::thread::Builder::new()
            .name("yappr".into())
            .spawn(move || hub.run(&inbox))?;
        Ok(app)
    }

    pub fn act(&self, what: Do) {
        let _ = self.events.send(Event::Do(what));
    }

    pub fn change(&self, f: impl FnOnce(&mut Settings) + Send + 'static) {
        self.act(Do::Change(Box::new(f)));
    }

    /// A command from the command line.
    pub fn command(&self, command: Command, answer: ipc::Answer) {
        let _ = self.events.send(Event::Command(command, answer));
    }

    pub fn view(&self) -> Arc<View> {
        self.outside
            .view
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Calls `f` after every change, from another thread.
    pub fn watch(&self, f: impl Fn() + Send + Sync + 'static) {
        self.outside
            .watchers
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Box::new(f));
    }

    /// Reads or changes the history. Never call this where drawing happens.
    pub fn history<R>(&self, f: impl FnOnce(&History) -> R) -> R {
        f(&lock(&self.history))
    }

    /// The current pairing code and how long it still works, while sharing and
    /// in a network.
    pub fn code(&self) -> Option<(String, Duration)> {
        let server = lock(&self.outside.server);
        let (code, left) = server.as_ref()?.code()?;
        Some((code.to_string(), left))
    }
}

fn unload_after(settings: &Settings) -> Duration {
    Duration::from_secs(settings.dictation.unload_model_after_seconds.max(5))
}

enum Hear {
    Record {
        id: Id,
        device: Option<String>,
        recording: Arc<Recording>,
    },
    /// Only for the moving dots.
    Meter {
        device: Option<String>,
    },
    Stop {
        id: Option<Id>,
    },
}

fn microphone_thread(
    mut microphone: Box<dyn Microphone>,
    levels: Levels,
    events: Sender<Event>,
    keeper: Sender<Order>,
) -> Sender<Hear> {
    let (tx, rx) = channel();
    let run = move || {
        for order in rx {
            match order {
                Hear::Record {
                    id,
                    device,
                    recording,
                } => {
                    levels.clear();
                    let (meter, lost) = (levels.clone(), events.clone());
                    let keeper = keeper.clone();
                    let hear = Box::new(move |pcm: &[f32]| {
                        meter.push(pcm);
                        recording.push(pcm);
                        let pcm = pcm.to_vec();
                        let _ = keeper.send(Order::Heard { id, pcm });
                    });
                    let lost = Box::new(move || {
                        let _ = lost.send(Event::MicrophoneLost(id));
                    });
                    let result = guarded(|| microphone.start(device.as_deref(), hear, lost));
                    if let Err(e) = result {
                        log::warn!("the microphone can't be opened: {e:#}");
                        let _ = events.send(Event::MicrophoneLost(id));
                    }
                }
                Hear::Meter { device } => {
                    levels.clear();
                    let meter = levels.clone();
                    let hear = Box::new(move |pcm: &[f32]| meter.push(pcm));
                    let lost = Box::new(|| {});
                    let result = guarded(|| microphone.start(device.as_deref(), hear, lost));
                    if let Err(e) = result {
                        log::warn!("the microphone can't be opened: {e:#}");
                    }
                }
                Hear::Stop { id } => {
                    let stopped = guarded(|| {
                        microphone.stop();
                        Ok(())
                    });
                    if let Err(e) = stopped {
                        log::warn!("the microphone can't be closed: {e:#}");
                    }
                    if let Some(id) = id {
                        let _ = events.send(Event::Captured(id));
                    }
                }
            }
        }
        microphone.stop();
    };
    spawn("microphone", run);
    tx
}

enum Put {
    Text {
        id: Id,
        text: String,
        way: Way,
    },
    /// From a phone. It waits in the same line, so texts never mix.
    FromPhone {
        text: String,
        way: Way,
        answer: InsertAnswer,
    },
    Desktop(Environment),
}

/// A crash is only an error. Otherwise it would end the thread that others
/// wait for.
fn guarded<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| Err(anyhow::anyhow!("it crashed")))
}

fn insert_thread(mut inserter: Box<dyn Inserter>, events: Sender<Event>) -> Sender<Put> {
    let (tx, rx) = channel();
    let insert = move |inserter: &mut dyn Inserter, text: &str, way: &Way| {
        guarded(|| Ok(inserter.insert(text, way))).unwrap_or_else(|e| {
            log::error!("the text can't be inserted: {e:#}");
            Outcome::Failed
        })
    };
    spawn("insert", move || {
        for order in rx {
            match order {
                Put::Text { id, text, way } => {
                    let outcome = insert(&mut *inserter, &text, &way);
                    let _ = events.send(Event::Inserted { id, outcome });
                }
                Put::FromPhone { text, way, answer } => {
                    let outcome = if inserter.is_locked() == Some(false) {
                        match insert(&mut *inserter, &text, &way) {
                            Outcome::Inserted => Inserted::Typed,
                            Outcome::OnClipboard | Outcome::Copied => Inserted::Copied,
                            Outcome::Failed => Inserted::Failed,
                        }
                    } else {
                        Inserted::Locked
                    };
                    answer(outcome);
                    let _ = events.send(Event::InsertedHere);
                }
                Put::Desktop(environment) => inserter.set_environment(environment),
            }
        }
    });
    tx
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(f)
        .expect("a thread can be started");
}

/// One dictation while it's on its way.
struct Current {
    recording: Arc<Recording>,
    /// Who transcribes it.
    round: Round,
    /// Since when only the text is missing.
    waiting_since: Option<Instant>,
    started: i64,
    limit: Option<Instant>,
    since: Instant,
    /// How long it lasted, while the microphone is closing.
    lasted: Option<Duration>,
    /// How it ended, if that is certain before the recording is complete.
    early: Option<Input>,
    /// The entry this came from, when trying again.
    entry: Option<i64>,
    /// What was said, once that is known. Nobody has to transcribe it again,
    /// though it may still be cleaned up and go through plugins.
    heard: Option<String>,
    /// The text without plugins, from when they get it until it's saved.
    before: Option<String>,
    /// What the text would be without clean-up and plugins, if it's another one.
    original: Option<String>,
    /// The history has the text, or is about to.
    kept: bool,
    /// Ends live text.
    spoken: CancelToken,
}

impl Current {
    fn said(&self) -> Said {
        Said {
            created: self.started,
            pcm: self.recording.pcm(),
            entry: self.entry,
        }
    }

    /// When to stop waiting for the microphone.
    fn closed_by(&self) -> Option<Instant> {
        Some(self.since + self.lasted? + CLOSING)
    }
}

/// Lets clients use this computer.
struct Door {
    worker: Worker,
    events: Mutex<Sender<Event>>,
    /// It holds the server, which holds this.
    outside: Weak<Outside>,
}

impl Host for Door {
    fn transcribe(&self, job: Job) {
        self.worker.submit_for_others(job);
    }
    fn prepare(&self) {
        self.worker.prepare();
    }
    fn manage(&self, what: Manage) {
        let _ = lock(&self.events).send(Event::Managed(what));
    }
    fn spell(&self, text: String) -> String {
        let Some(outside) = self.outside.upgrade() else {
            return text;
        };
        let view = outside.view.read();
        let view = view.unwrap_or_else(PoisonError::into_inner).clone();
        vocab::apply_only_terms(&view.settings.vocabulary, text)
    }
    fn insert(&self, text: String, answer: InsertAnswer) {
        let _ = lock(&self.events).send(Event::InsertHere(text, answer));
    }
    fn clients_changed(&self) {
        let _ = lock(&self.events).send(Event::ClientsChanged);
    }
}

struct Hub {
    paths: Paths,
    dictation: Dictation,
    jobs: HashMap<Id, Current>,
    /// The entry the next `Input::Again` is about.
    again: Option<i64>,
    /// Entries of the history that are being transcribed again.
    agains: HashMap<i64, Again>,
    opened: Option<files::Opened>,
    /// Counts them.
    files: u64,
    keeper: Sender<Order>,
    /// How many dictations are being written to the history.
    saving: usize,
    microphone: Sender<Hear>,
    inserter: Sender<Put>,
    media: Media,
    tray: Tray,
    /// The recording that music and videos are paused for.
    hushed: Option<Id>,
    worker: Worker,
    clean_up: clean_up::CleanUp,
    speeds: Speeds,
    store: Store,
    agent: ureq::Agent,
    stops: HashMap<String, Stop>,
    /// Command lines waiting for a download.
    followers: Vec<(String, ipc::Answer)>,
    /// Models to use once they're here.
    taking: HashSet<String>,
    remotes: HashMap<String, Remote>,
    identity: Arc<Identity>,
    clients: Arc<Clients>,
    servers: Arc<Servers>,
    status: watch::Sender<Status>,
    runtime: tokio::runtime::Runtime,
    history: Arc<Mutex<History>>,
    updating: updates::Updating,
    handy: Places,
    reach: Reach,
    /// Stops taking over from Handy, while that runs.
    moving_in: Option<Stop>,
    plugins: plugins::Plugins,
    listening: bool,
    trying: bool,
    notice_until: Option<Instant>,
    /// Whose words are being shown.
    live: Option<Id>,
    /// Whether this desktop can show the overlay, as far as is known.
    pill: bool,
    gnome: Option<gnome::Gnome>,
    /// Whether the real speech engine is in use.
    real: bool,
    last_use: Instant,
    events: Sender<Event>,
    outside: Arc<Outside>,
    view: View,
}

const NOTICE: Duration = Duration::from_secs(4);
/// Long enough to reach for the mouse.
const NOTICE_WITH_BUTTON: Duration = Duration::from_secs(8);
/// Opening and closing a microphone gives up earlier than this by itself.
const CLOSING: Duration = Duration::from_secs(25);
/// Whoever holds the key this long said something. Some microphones need a
/// second to wake up.
const NOT_A_TAP: Duration = Duration::from_millis(1500);

impl Hub {
    fn begin(&mut self) {
        for server in self.servers.list() {
            self.connect(server);
        }
        self.list_models();
        self.find_clean_up_model();
        self.list_clients();
        if self.view.settings.computers.share {
            self.share(true);
        }
        let (events, models, measured, real) = (
            self.events.clone(),
            self.paths.models(),
            self.speeds.best(),
            self.real,
        );
        let old_socket = self.paths.old_socket();
        let (handy, store) = (self.handy.clone(), self.store.clone());
        spawn("look around", move || {
            crate::handy::clean_up(&store);
            let _ = events.send(Event::HandyFound(handy.look(catalog(), &store)));
            let _ = events.send(Event::OldApp(
                std::os::unix::net::UnixStream::connect(old_socket).is_ok(),
            ));
            service::replace_old_autostart();
            let _ = events.send(Event::Autostart(service::is_enabled()));
            let machine = if real {
                machine::detect(&models, measured)
            } else {
                Default::default()
            };
            let _ = events.send(Event::Machine(machine));
        });
        self.begin_updates();
        self.publish();
    }

    fn run(mut self, inbox: &Receiver<Event>) {
        while !self.view.quitting {
            let event = match self.next_deadline() {
                None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(at) => inbox.recv_timeout(at.saturating_duration_since(Instant::now())),
            };
            match event {
                Ok(event) => self.event(event),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            self.deadlines();
            self.go_on_with_file();
            self.publish();
        }
        self.worker.quit();
        *lock(&self.outside.server) = None;
        self.remotes.clear();
        self.runtime.shutdown_timeout(Duration::from_secs(2));
    }

    fn next_deadline(&self) -> Option<Instant> {
        self.jobs
            .values()
            .flat_map(|j| [j.limit, j.closed_by()])
            .flatten()
            .chain(self.notice_until)
            .chain(self.next_late())
            .chain(self.clean_up.next_deadline())
            .chain(self.updating.next_look())
            .min()
    }

    fn deadlines(&mut self) {
        let now = Instant::now();
        if self.notice_until.is_some_and(|t| t <= now) {
            self.dismiss();
        }
        let over: Vec<Id> = self
            .jobs
            .iter()
            .filter(|(_, j)| j.limit.is_some_and(|t| t <= now))
            .map(|(id, _)| *id)
            .collect();
        for id in over {
            if let Some(job) = self.jobs.get_mut(&id) {
                job.limit = None;
            }
            self.input(Input::LimitReached(id));
        }
        let stuck: Vec<Id> = self
            .jobs
            .iter()
            .filter(|(_, j)| j.closed_by().is_some_and(|t| t <= now))
            .map(|(id, _)| *id)
            .collect();
        for id in stuck {
            log::error!("the microphone doesn't close; going on with what it heard");
            self.captured(id);
        }
        self.look_at_late();
        self.look_at_clean_up();
        self.look_at_updates();
    }

    /// A dictation isn't over before it's written down.
    fn phase(&self) -> view::Phase {
        match self.dictation.phase() {
            view::Phase::Idle if self.saving > 0 => view::Phase::Inserting,
            phase => phase,
        }
    }

    /// Shows the world what changed.
    fn publish(&mut self) {
        self.view.phase = self.phase();
        self.tray.show(self.view.phase);
        if self.live.is_some_and(|id| !self.jobs.contains_key(&id)) {
            self.show_live(None);
        }
        {
            let mut shown = self
                .outside
                .view
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            if **shown == self.view {
                return;
            }
            *shown = Arc::new(self.view.clone());
        }
        let v = &self.view;
        let status = Status {
            version: crate::version().to_owned(),
            machine: v.machine.clone().unwrap_or_default(),
            models: v.installed.clone(),
            model: v.settings.model.clone(),
            downloads: v.downloads.clone(),
            update: self.updating.tell(),
            // Each client is told whether that includes it.
            typing: Typing::Allowed,
            // Only phones get them.
            words: Some(v.settings.vocabulary.shared()),
        };
        self.status.send_if_modified(|s| {
            let changed = *s != status;
            *s = status;
            changed
        });
        let watchers = self
            .outside
            .watchers
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        watchers.iter().for_each(|w| w());
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Do(what) => self.act(what),
            Event::Command(command, answer) => self.command(command, answer),
            Event::MicrophoneLost(id) => self.input(Input::MicrophoneFailed(id)),
            Event::Captured(id) => self.captured(id),
            Event::Kept(news) => self.kept(news),
            Event::Answered { id, token, answer } => self.answered(id, &token, answer),
            Event::Live(id, words) => {
                if self.live == Some(id) {
                    self.view.live = words;
                }
            }
            Event::Inserted { id, outcome } => self.inserted(id, outcome),
            Event::Retried {
                entry,
                token,
                answer,
            } => self.retried(entry, &token, answer),
            Event::FileRead { id, result } => self.file_read(id, result),
            Event::FileAnswered { id, token, answer } => self.file_answered(id, &token, answer),
            Event::Progress { model, have } => self.progress(&model, have),
            Event::Downloaded { model, result } => self.downloaded(&model, result),
            Event::Machine(machine) => self.view.machine = Some(machine),
            Event::Measured => {
                if let Some(machine) = &mut self.view.machine {
                    machine.measured = self.speeds.best();
                }
            }
            Event::Released(result) => self.released(result),
            Event::Getting(percent) => self.updating.getting(percent),
            Event::Got(version, result) => self.got(&version, result),
            Event::RemotesChanged => self.list_remotes(),
            Event::ClientsChanged => self.list_clients(),
            Event::InsertHere(text, answer) => self.insert_here(text, answer),
            Event::InsertedHere => self.last_use = Instant::now(),
            Event::Managed(what) => self.managed(what),
            Event::Paired(result, answer) => self.paired(result, answer),
            Event::Autostart(on) => self.view.autostart = on,
            Event::OldApp(running) => {
                if running {
                    log::warn!("the old Yappr is still running; quit it from its tray icon");
                }
                self.view.old_app = running;
            }
            Event::CleanUp(news) => self.clean_up_news(news),
            Event::Gnome(news) => self.gnome_said(news),
            Event::HandyFound(found) => self.view.handy.found = found,
            Event::MovingIn(percent) => self.moving_in(percent),
            Event::MovedIn(outcome) => self.moved_in(outcome),
            Event::Plugins(news) => self.plugins_said(news),
        }
    }

    fn act(&mut self, what: Do) {
        match what {
            Do::Change(change) => self.change(change),
            Do::Download { model, take } => {
                if take {
                    self.taking.insert(model.clone());
                }
                self.download(&model);
            }
            Do::StopDownload { model } => self.stop_download(&model),
            Do::Use { model } => self.use_model(&model),
            Do::Delete { model } => {
                if let Err(e) = self.delete(&model) {
                    log::warn!("{e:#}");
                }
            }
            Do::Manage { computer, what } => {
                if let Some(remote) = self.remotes.get(&computer) {
                    remote.manage(what);
                }
            }
            Do::Pair { code, answer } => self.pair(code, answer),
            Do::Forget { computer } => self.forget(&computer),
            Do::Revoke { client } => {
                if let Err(e) = self.revoke(&client) {
                    log::warn!("{e:#}");
                }
            }
            Do::LetType { client, may } => self.let_type(&client, may),
            Do::Retry { entry, here } => self.retry(entry, here),
            Do::RetryAndInsert { entry } => {
                self.dismiss();
                self.again = Some(entry);
                self.input(Input::Again);
            }
            Do::OpenFile(path) => self.open_file(path),
            Do::TryFileAgain => self.try_file_again(),
            Do::CloseFile => self.close_file(),
            Do::Listen(on) => {
                if self.listening != on {
                    self.listening = on;
                    if self.dictation.phase() != view::Phase::Recording {
                        if on {
                            self.listen_again();
                        } else {
                            let _ = self.microphone.send(Hear::Stop { id: None });
                        }
                    }
                }
            }
            Do::TryOut(on) => {
                self.trying = on;
                self.view.tried = None;
            }
            Do::HistoryChanged => self.view.history += 1,
            Do::Autostart(on) => {
                self.view.autostart = on;
                let events = self.events.clone();
                spawn("autostart", move || {
                    if let Err(e) = service::set_enabled(on) {
                        log::warn!("{e:#}");
                    }
                    let _ = events.send(Event::Autostart(service::is_enabled()));
                });
            }
            Do::Desktop(environment) => {
                self.desktop_appeared(&environment);
                self.media.set_environment(environment.clone());
                self.tray.set_environment(&environment);
                let _ = self.inserter.send(Put::Desktop(environment));
            }
            Do::SetUpKey => self.set_up_key(),
            Do::AllowTyping => self.allow_typing(),
            Do::LookAtGnome => self.look_at_gnome(),
            Do::LookAtPlugins => self.look_at_plugins(),
            Do::NoPill => {
                self.pill = false;
                self.no_pill();
            }
            Do::LetPlay => self.let_play_now(),
            Do::Update => {
                let _ = self.update_everything();
            }
            Do::UpdateLater => self.updating.later(),
            Do::CleanUp(what) => self.get_clean_up(what),
            Do::TakeOver { settings } => self.take_over(settings),
            Do::StopTakingOver => self.stop_taking_over(),
            Do::Ready => self.updating.ready(),
            Do::Show => self.view.show += 1,
            Do::Dismiss => self.dismiss(),
            Do::Quit => self.quit(),
        }
    }

    fn quit(&mut self) {
        let _ = self.microphone.send(Hear::Stop { id: None });
        self.keep_waiting_texts();
        self.jobs.values().for_each(|j| {
            j.round.token().cancel();
            j.spoken.cancel();
        });
        self.agains.values().for_each(Again::cancel);
        self.opened = None;
        self.stops.values().for_each(Stop::stop);
        self.stop_taking_over();
        self.stop_plugins();
        // Nothing can be done about it once the program is gone.
        self.media.finish();
        self.view.quitting = true;
    }

    fn change(&mut self, change: Change) {
        let before = self.view.settings.clone();
        change(&mut self.view.settings);
        let after = self.view.settings.clone();
        if before == after {
            return;
        }
        self.save();
        self.plugins_changed(&after);
        if before.dictation.microphone != after.dictation.microphone {
            self.listen_again();
        }
        if !after.dictation.pause_media {
            self.let_play_now();
        }
        if before.computers.share != after.computers.share {
            self.share(after.computers.share);
        }
        if before.model != after.model {
            self.worker.use_model(after.model.clone());
        }
        let idle = |s: &Settings| s.dictation.unload_model_after_seconds;
        if idle(&before) != idle(&after) {
            self.worker.unload_after(unload_after(&after));
        }
        if before.listen_for() != after.listen_for() {
            self.get_detector();
        }
        self.clean_up_changed(&before, &after);
    }

    fn save(&self) {
        if let Err(e) = self.view.settings.save(&self.paths.settings()) {
            log::error!("the settings can't be saved: {e:#}");
        }
    }

    fn note(&mut self, notice: Notice, time: Option<Duration>) {
        self.notify(&notice);
        self.view.notice = Some(notice);
        self.notice_until = time.map(|t| Instant::now() + t);
    }

    fn dismiss(&mut self) {
        self.view.notice = None;
        self.notice_until = None;
    }

    // --- Dictating ---

    fn input(&mut self, input: Input) {
        let mut inputs = vec![input];
        while let Some(input) = inputs.pop() {
            for action in self.dictation.handle(input) {
                inputs.extend(self.carry_out(action));
            }
        }
    }

    fn carry_out(&mut self, action: Action) -> Option<Input> {
        match action {
            Action::Record(id) => {
                self.dismiss();
                self.last_use = Instant::now();
                let recording = Recording::new();
                let limit = Duration::from_secs(self.view.settings.dictation.max_seconds.into());
                let created = now();
                let _ = self.keeper.send(Order::Begin { id, created });
                self.hand_over(id, recording.clone(), Some(Instant::now() + limit), None);
                let device = self.view.settings.dictation.microphone.clone();
                let _ = self.microphone.send(Hear::Record {
                    id,
                    device,
                    recording,
                });
                if self.view.settings.dictation.pause_media {
                    self.hushed = Some(id);
                    self.media.hush();
                }
            }
            Action::FinishRecording(id) => {
                if let Some(job) = self.jobs.get_mut(&id) {
                    job.limit = None;
                    job.lasted = Some(job.since.elapsed());
                    // The engine is needed for the whole of it now.
                    job.spoken.cancel();
                }
                let _ = self.microphone.send(Hear::Stop { id: Some(id) });
            }
            Action::DiscardRecording(id) => {
                let _ = self.microphone.send(Hear::Stop { id: None });
                self.let_play(id);
                self.drop_job(id);
                self.listen_again();
            }
            Action::Transcribe(id) => {
                if let Some(entry) = self.again.take() {
                    match self.recording(entry) {
                        Ok(pcm) => self.hand_over(id, Recording::complete(pcm), None, Some(entry)),
                        Err(e) => {
                            log::warn!("{e:#}");
                            let reason = "The recording is gone".to_owned();
                            self.note(Notice::Failed { entry: 0, reason }, Some(NOTICE));
                            return Some(Input::Transcribed { id, text: None });
                        }
                    }
                }
                let early = self.jobs.get_mut(&id).and_then(|job| {
                    job.recording.finish();
                    job.waiting_since = Some(Instant::now());
                    job.early.take()
                });
                return match early {
                    Some(Input::TranscriptionFailed(_)) if self.look_once_more(id) => None,
                    early => {
                        if let Some(job) = self.jobs.get_mut(&id).filter(|_| early.is_some()) {
                            job.waiting_since = None;
                        }
                        early
                    }
                };
            }
            Action::CancelTranscription(id) | Action::Drop(id) => self.drop_job(id),
            Action::Insert { id, text } => return self.insert(id, text),
            Action::Fail(id) => self.fail(id),
            Action::ReportMicrophone(_) => self.note(Notice::Microphone, Some(NOTICE)),
        }
        None
    }

    /// This recording is over. Another one may have started since.
    fn let_play(&mut self, id: Id) {
        if self.hushed == Some(id) {
            self.let_play_now();
        }
    }

    fn let_play_now(&mut self) {
        if self.hushed.take().is_some() {
            self.media.go_on();
        }
    }

    fn drop_job(&mut self, id: Id) {
        if let Some(job) = self.jobs.remove(&id) {
            job.round.token().cancel();
            job.spoken.cancel();
            // Lets go of whoever still waits for the end.
            job.recording.finish();
            let _ = self.keeper.send(Order::Forget(id));
        }
        if matches!(self.view.notice, Some(Notice::Using(_))) {
            self.dismiss();
        }
    }

    /// Gives a recording to whoever transcribes, from its first moment.
    fn hand_over(
        &mut self,
        id: Id,
        recording: Arc<Recording>,
        limit: Option<Instant>,
        entry: Option<i64>,
    ) {
        let round = self.first_round();
        if let Some(who) = self.view.stepping_in() {
            self.say_who(&who);
        }
        let job = Current {
            recording,
            round,
            waiting_since: None,
            started: now(),
            limit,
            since: Instant::now(),
            lasted: None,
            early: None,
            entry,
            heard: None,
            before: None,
            original: None,
            kept: false,
            spoken: CancelToken::new(),
        };
        self.request(id, &job);
        self.prepare_clean_up();
        self.jobs.insert(id, job);
        self.show_live(None);
        self.write_along(id);
    }

    fn show_live(&mut self, id: Option<Id>) {
        self.live = id;
        self.view.live = None;
    }

    /// Shows what is being said while it is said, if this computer hears it.
    fn write_along(&mut self, id: Id) {
        let Some(job) = self.jobs.get(&id) else {
            return;
        };
        let dictation = &self.view.settings.dictation;
        let wanted = self.pill && dictation.overlay && dictation.live_text;
        let here = *job.round.who() == Who::Here;
        if !wanted || !here || !self.view.can_write_along() || job.recording.is_finished() {
            return;
        }
        let events = self.events.clone();
        self.worker.follow(Follow {
            recording: job.recording.clone(),
            languages: self.view.settings.listen_for(),
            cancel: job.spoken.clone(),
            tell: Arc::new(move |words| {
                let _ = events.send(Event::Live(id, words));
            }),
        });
        self.show_live(Some(id));
    }

    fn answered(&mut self, id: Id, token: &CancelToken, answer: Answer) {
        let current = self.jobs.get(&id);
        if !current.is_some_and(|j| j.round.is_waiting_for(token) && j.heard.is_none()) {
            // Someone who was given up on after all, but another one is
            // already on it or has the text.
            return;
        }
        // Also if it says that someone cancelled it: nobody did, or the job
        // would be gone.
        let end = match answer {
            Ok(Some(text)) if !text.trim().is_empty() => {
                let token = token.clone();
                if let Some(job) = self.jobs.get_mut(&id) {
                    job.waiting_since = None;
                    job.heard = Some(text.clone());
                }
                return self.clean_up(For::Dictation(id), text, &token);
            }
            Ok(_) => Input::Transcribed { id, text: None },
            // The questions say themselves that the model is on its way.
            Err(Problem::NoModel) if self.trying => Input::Transcribed { id, text: None },
            Err(problem) => {
                if self.ask_next(id, &problem) {
                    return;
                }
                Input::TranscriptionFailed(id)
            }
        };
        self.ended(id, end);
    }

    /// Nobody works on its text any more.
    fn ended(&mut self, id: Id, end: Input) {
        let Some(job) = self.jobs.get_mut(&id) else {
            return;
        };
        if job.recording.is_finished() {
            job.waiting_since = None;
            self.input(end);
        } else {
            // It won't be asked again, but someone is still speaking.
            job.early = Some(end);
        }
    }

    /// The microphone is closed, or never will be.
    fn captured(&mut self, id: Id) {
        // Not a moment earlier, or the music would be recorded.
        self.let_play(id);
        if let Some(job) = self.jobs.get_mut(&id) {
            let length = job.recording.length();
            let lasted = job.lasted.take();
            if length < SHORTEST
                && lasted.is_some_and(|l| l >= NOT_A_TAP)
                && self.view.notice != Some(Notice::Microphone)
            {
                self.note(Notice::Microphone, Some(NOTICE));
            }
            self.input(Input::Captured { id, length });
        }
        self.listen_again();
    }

    fn insert(&mut self, id: Id, text: String) -> Option<Input> {
        let job = self.jobs.get_mut(&id)?;
        let before = job.before.take();
        // Without a history the recording stays until the text has arrived.
        job.kept = self.view.settings.dictation.keep_history;
        if job.kept {
            let order = Order::Text {
                id,
                said: job.said(),
                text: text.clone(),
                original: job.original.take().or_else(|| before.clone()),
            };
            self.keep(order);
        }
        if self.trying {
            self.view.tried = Some(text);
            self.done(id);
            self.drop_job(id);
            return Some(Input::Inserted(id));
        }
        let way = Way::from(&self.view.settings.dictation);
        let text = match before {
            Some(_) => for_the_cursor(&text, &way).into_owned(),
            None => text,
        };
        let _ = self.inserter.send(Put::Text { id, text, way });
        None
    }

    /// The text is where it belongs.
    fn done(&mut self, id: Id) {
        let Some(job) = self.jobs.get(&id).filter(|j| !j.kept) else {
            return;
        };
        let _ = self.keeper.send(match job.entry {
            None => Order::Forget(id),
            Some(entry) => Order::Resolve {
                entry,
                text: String::new(),
                original: None,
                keep: false,
            },
        });
    }

    /// Has a dictation written to the history, and hears how that went.
    fn keep(&mut self, order: Order) {
        self.saving += 1;
        let _ = self.keeper.send(order);
    }

    fn kept(&mut self, news: News) {
        self.view.history += 1;
        let News::Saved { entry, reason } = news else {
            return;
        };
        self.saving = self.saving.saturating_sub(1);
        if let Some(reason) = reason {
            // Without an entry there is nothing to try again yet.
            let (entry, time) = match entry {
                Some(entry) => (entry, NOTICE_WITH_BUTTON),
                None => (0, NOTICE),
            };
            self.note(Notice::Failed { entry, reason }, Some(time));
        }
    }

    /// Doesn't wait for the history, which may be locked.
    fn recording(&self, entry: i64) -> Result<Vec<f32>> {
        history::read_recording(&self.paths.recordings(), entry)
    }

    fn inserted(&mut self, id: Id, outcome: Outcome) {
        self.last_use = Instant::now();
        // The first text may have led to a question.
        self.look_at_gnome();
        let using = matches!(self.view.notice, Some(Notice::Using(_)));
        match outcome {
            Outcome::Inserted => self.done(id),
            Outcome::OnClipboard => {
                self.done(id);
                self.note(Notice::OnClipboard, Some(NOTICE));
            }
            Outcome::Copied => {
                self.done(id);
                self.note(Notice::Copied, Some(NOTICE));
            }
            Outcome::Failed => {
                let reason = "Couldn’t type it".to_owned();
                match self.jobs.get(&id).filter(|j| !j.kept).map(Current::said) {
                    // Without a history this is the only place left for it.
                    Some(said) => self.keep(Order::Failed {
                        id,
                        said,
                        problem: "the text couldn’t be typed or copied".into(),
                        reason,
                    }),
                    None => self.note(Notice::Failed { entry: 0, reason }, Some(NOTICE)),
                }
            }
        }
        self.jobs.remove(&id);
        if using && self.jobs.is_empty() && matches!(self.view.notice, Some(Notice::Using(_))) {
            self.dismiss();
        }
        self.input(Input::Inserted(id));
    }

    fn fail(&mut self, id: Id) {
        let Some(job) = self.jobs.remove(&id) else {
            return;
        };
        let said = job.said();
        let problem = job.round.problem();
        let problem = problem.unwrap_or_else(|| "something went wrong".into());
        let order = self.view.order();
        let is_off = |w: &Who| self.view.computer(w).is_some_and(|r| !r.is_connected());
        let reason = if job.round.went_on() {
            "No computer could do it".to_owned()
        } else if order.len() > 1 && order.iter().all(is_off) {
            "Your computers are off".to_owned()
        } else if is_off(job.round.who()) {
            format!("{} is off", capital(&self.view.name(job.round.who())))
        } else {
            capital(&problem)
        };
        self.keep(Order::Failed {
            id,
            said,
            problem,
            reason,
        });
    }

    fn listen_again(&mut self) {
        if self.listening && self.dictation.phase() != view::Phase::Recording {
            let device = self.view.settings.dictation.microphone.clone();
            let _ = self.microphone.send(Hear::Meter { device });
        }
    }

    // --- Models on this computer ---

    fn list_models(&mut self) {
        self.view.installed = self
            .store
            .installed(catalog())
            .into_iter()
            .map(|m| m.id.clone())
            .collect();
        if let Some(machine) = &mut self.view.machine {
            machine.disk = download::free_space(self.store.dir());
        }
    }

    fn download(&mut self, id: &str) {
        let Some(model) = catalog().get(id) else {
            return;
        };
        if self.stops.contains_key(id) {
            return;
        }
        let mut parts = Vec::new();
        let detector = catalog().detector();
        if id != detector.id
            && model.needs_detector(&self.view.settings.listen_for())
            && !self.store.is_installed(detector)
        {
            parts.push(detector);
        }
        parts.push(model);
        let size = parts.iter().map(|m| m.file().size).sum();
        self.view.downloads.retain(|d| d.model != id);
        self.view.downloads.push(Download {
            model: id.to_owned(),
            have: 0,
            size,
            problem: None,
        });
        let stop = Stop::default();
        self.stops.insert(id.to_owned(), stop.clone());
        let (events, store, agent, id) = (
            self.events.clone(),
            self.store.clone(),
            self.agent.clone(),
            id.to_owned(),
        );
        spawn("download", move || {
            let mut before = 0;
            let mut result = Ok(());
            for part in parts {
                let mut told = Instant::now() - Duration::from_secs(1);
                let mut progress = |have| {
                    // Four times a second is plenty for a progress bar.
                    if told.elapsed() > Duration::from_millis(250) {
                        told = Instant::now();
                        let (model, have) = (id.clone(), before + have);
                        let _ = events.send(Event::Progress { model, have });
                    }
                };
                result = store.download(&agent, part, &stop, &mut progress);
                if result.is_err() {
                    break;
                }
                before += part.file().size;
            }
            let _ = events.send(Event::Downloaded { model: id, result });
        });
    }

    fn progress(&mut self, id: &str, have: u64) {
        let Some(download) = self.view.downloads.iter_mut().find(|d| d.model == id) else {
            return;
        };
        let before = download.percent();
        download.have = have;
        let percent = download.percent();
        if percent != before {
            self.followers.retain_mut(|(model, answer)| {
                model != id || answer.progress(format!("{percent} %"))
            });
        }
    }

    fn downloaded(&mut self, id: &str, result: Result<(), DownloadError>) {
        self.stops.remove(id);
        let followers = std::mem::take(&mut self.followers);
        let (mine, others) = followers.into_iter().partition(|(model, _)| model == id);
        self.followers = others;
        let reply = match &result {
            Ok(()) => ipc::Reply::Ok(format!("{} is installed", view::model_name(id))),
            Err(e) => ipc::Reply::Error(e.to_string()),
        };
        for (_, answer) in mine {
            answer.finish(reply.clone());
        }
        let problem = match result {
            Ok(()) => {
                self.view.downloads.retain(|d| d.model != id);
                self.list_models();
                if id != catalog().detector().id {
                    self.worker.measure(id.to_owned());
                    let usable = self.view.works_alone();
                    if self.taking.remove(id) || !usable {
                        self.use_model(id);
                    }
                }
                return;
            }
            Err(DownloadError::Cancelled) => {
                self.taking.remove(id);
                self.view.downloads.retain(|d| d.model != id);
                return;
            }
            Err(DownloadError::DiskFull) => DownloadProblem::DiskFull,
            Err(DownloadError::Connection(e)) => {
                log::warn!("downloading {id} failed: {e}");
                DownloadProblem::Connection
            }
            Err(e) => {
                log::warn!("downloading {id} failed: {e}");
                DownloadProblem::Failed
            }
        };
        if let Some(download) = self.view.downloads.iter_mut().find(|d| d.model == id) {
            download.problem = Some(problem);
        }
    }

    fn stop_download(&mut self, id: &str) {
        self.view.downloads.retain(|d| d.model != id);
        if let Some(stop) = self.stops.get(id) {
            stop.stop();
        }
    }

    fn use_model(&mut self, id: &str) {
        if self.view.installed.iter().any(|m| m == id) {
            let id = id.to_owned();
            self.change(Box::new(move |s| s.model = Some(id)));
            self.get_detector();
        }
    }

    /// Gets the language detector if the model in use has come to need it.
    fn get_detector(&mut self) {
        let Some(model) = self
            .view
            .settings
            .model
            .as_ref()
            .and_then(|m| catalog().get(m))
        else {
            return;
        };
        let detector = catalog().detector();
        if self.real
            && matches!(
                model.plan(&self.view.settings.listen_for()),
                LanguagePlan::Detector(_)
            )
            && self.store.is_installed(model)
            && !self.store.is_installed(detector)
        {
            self.download(&detector.id);
        }
    }

    fn delete(&mut self, id: &str) -> Result<()> {
        let model = catalog().get(id).context("there is no such model")?;
        self.worker.release();
        self.store
            .delete(model)
            .with_context(|| format!("{} can't be deleted", model.name))?;
        self.list_models();
        if self.view.settings.model.as_deref() == Some(id) {
            let next = self.view.installed.first().cloned();
            self.change(Box::new(move |s| s.model = next));
        }
        Ok(())
    }

    // --- Other computers ---

    fn connect(&mut self, server: Paired) {
        let id = server.id.clone();
        let events = Mutex::new(self.events.clone());
        let remote = Remote::start(
            self.runtime.handle(),
            server,
            self.servers.clone(),
            self.view.about.clone(),
            move || {
                let _ = lock(&events).send(Event::RemotesChanged);
            },
        );
        self.remotes.insert(id, remote);
        self.list_remotes();
    }

    fn list_remotes(&mut self) {
        self.view.remotes = self
            .servers
            .list()
            .iter()
            .filter_map(|s| Some(view::Remote::new(&s.id, self.remotes.get(&s.id)?.view())))
            .collect();
    }

    fn pair(&mut self, code: String, answer: PairAnswer) {
        let (events, about) = (self.events.clone(), self.view.about.clone());
        self.runtime.spawn(async move {
            let result = client::pair(&code, about).await;
            let _ = events.send(Event::Paired(result, answer));
        });
    }

    fn paired(&mut self, result: Result<Paired, PairError>, answer: PairAnswer) {
        let server = match result {
            Ok(server) => server,
            Err(e) => return answer(Err(e)),
        };
        if let Err(e) = self.servers.put(server.clone()) {
            log::error!("{e:#}");
        }
        let id = server.id.clone();
        self.connect(server);
        self.change(Box::new(move |s| s.computers.put_first(Who::Computer(id))));
        self.publish();
        answer(Ok(()));
    }

    fn forget(&mut self, id: &str) {
        if let Err(e) = self.servers.remove(id) {
            log::warn!("{e:#}");
        }
        self.remotes.remove(id);
        self.list_remotes();
        let id = id.to_owned();
        self.change(Box::new(move |s| s.computers.leave_out(&Who::Computer(id))));
    }

    fn share(&mut self, on: bool) {
        self.view.sharing_problem = None;
        *lock(&self.outside.server) = None;
        if on {
            let door = Arc::new(Door {
                worker: self.worker.clone(),
                events: Mutex::new(self.events.clone()),
                outside: Arc::downgrade(&self.outside),
            });
            let started = self.runtime.block_on(Server::start(
                self.identity.clone(),
                self.clients.clone(),
                self.view.about.clone(),
                self.view.settings.computers.port,
                self.reach.clone(),
                door,
                self.status.subscribe(),
            ));
            match started {
                Ok(server) => *lock(&self.outside.server) = Some(server),
                Err(e) => {
                    log::error!("sharing doesn't work: {e:#}");
                    self.view.sharing_problem = Some(format!("{e:#}"));
                }
            }
        }
        self.list_clients();
    }

    fn list_clients(&mut self) {
        let connected = lock(&self.outside.server)
            .as_ref()
            .map(Server::connected)
            .unwrap_or_default();
        let mut clients: Vec<_> = self
            .clients
            .list()
            .into_iter()
            .map(|c| view::Client {
                connected: connected.contains(&c.id),
                id: c.id,
                about: About {
                    name: c.name,
                    kind: c.kind,
                },
                last_used: c.last_used,
                may_type: c.may_type,
            })
            .collect();
        clients.sort_by_key(|c| (!c.connected, -c.last_used));
        self.view.clients = clients;
    }

    fn let_type(&mut self, client: &str, may: bool) {
        if let Err(e) = self.clients.let_type(client, may) {
            log::warn!("{e:#}");
        }
        self.list_clients();
        // Everyone gets the status again, and with it what they may do.
        self.status.send_modify(|_| {});
    }

    /// What someone said into their phone goes to this computer's cursor. It
    /// isn't logged and doesn't go into the history: that's on the phone.
    fn insert_here(&mut self, text: String, answer: InsertAnswer) {
        self.last_use = Instant::now();
        self.clean_up(For::Phone(answer), text, &CancelToken::new());
    }

    fn revoke(&mut self, client: &str) -> Result<bool> {
        let known = match lock(&self.outside.server).as_ref() {
            Some(server) => server.revoke(client),
            None => self.clients.remove(client),
        };
        self.list_clients();
        known
    }

    /// Something a paired computer asked for.
    fn managed(&mut self, what: Manage) {
        match what {
            Manage::Download { model } => self.download(&model),
            Manage::StopDownload { model } => self.stop_download(&model),
            Manage::Use { model } => self.use_model(&model),
            Manage::Delete { model } => {
                if let Err(e) = self.delete(&model) {
                    log::warn!("{e:#}");
                }
            }
            Manage::Teach { word } => {
                self.change(Box::new(move |s| {
                    if s.vocabulary.teach(&word) == Err(Refused::Full) {
                        log::warn!("there are too many words for another one");
                    }
                }));
            }
            Manage::Unteach { word } => {
                self.change(Box::new(move |s| s.vocabulary.unteach(&word)));
            }
            Manage::Update { version } => self.update_to(&version),
            Manage::Unknown => {}
        }
    }

    // --- The command line ---

    fn command(&mut self, command: Command, answer: ipc::Answer) {
        let keys = &mut self.view.keys;
        match command {
            Command::Show => {
                self.view.show += 1;
                answer.ok("");
            }
            Command::Start => {
                keys.start += 1;
                self.input(Input::Start);
                answer.ok("");
            }
            Command::Stop => {
                keys.stop += 1;
                self.input(Input::Stop);
                answer.ok("");
            }
            Command::Toggle => {
                keys.toggle += 1;
                self.input(Input::Toggle);
                answer.ok("");
            }
            Command::Cancel => {
                keys.cancel += 1;
                self.dismiss();
                self.input(Input::Cancel);
                answer.ok("");
            }
            Command::Status => answer.ok(self.describe()),
            Command::Shared => match (&self.view.sharing_problem, &*lock(&self.outside.server)) {
                (Some(problem), _) => answer.error(problem.clone()),
                (None, None) => answer.error("sharing is off; turn it on with: yappr serve"),
                (None, Some(server)) if server.is_open() => {
                    answer.ok("Your other computers can use this one.");
                }
                (None, Some(_)) => answer.error("nobody can connect any more; restart Yappr"),
            },
            Command::Models => answer.ok(self.describe_models()),
            Command::Install { model } => {
                if catalog().speech_models().all(|m| m.id != model) {
                    answer.error(format!(
                        "there is no model called {model}; see: yappr models list --all"
                    ));
                } else if self.view.installed.contains(&model) {
                    answer.ok(format!("{} is already installed", view::model_name(&model)));
                } else {
                    self.followers.push((model.clone(), answer));
                    self.download(&model);
                }
            }
            Command::Remove { model } => {
                if !self.view.installed.contains(&model) {
                    return answer.error(format!("{model} isn't installed"));
                }
                match self.delete(&model) {
                    Ok(()) => answer.ok(format!("{} is deleted", view::model_name(&model))),
                    Err(e) => answer.error(format!("{e:#}")),
                }
            }
            Command::Use { model } => {
                if self.view.installed.contains(&model) {
                    self.use_model(&model);
                    answer.ok(format!("{} is in use", view::model_name(&model)));
                } else {
                    answer.error(format!(
                        "{model} isn't installed; run: yappr models install {model}"
                    ));
                }
            }
            Command::Serve => {
                self.change(Box::new(|s| s.computers.share = true));
                match &self.view.sharing_problem {
                    Some(problem) => answer.error(problem.clone()),
                    None => answer
                        .ok("Your other computers can use this one. Get a code with: yappr pair"),
                }
            }
            Command::Pair => match lock(&self.outside.server).as_ref() {
                Some(server) => match server.code() {
                    Some((code, left)) => {
                        let minutes = left.as_secs().div_ceil(60);
                        answer.ok(format!("{code}\nIt works once, for {minutes} minutes."));
                    }
                    None => answer.error(self.reach.problem()),
                },
                None => answer.error("sharing is off; turn it on with: yappr serve"),
            },
            Command::Join { code } => {
                self.pair(
                    code,
                    Box::new(move |result| match result {
                        Ok(()) => answer.ok("Connected. This computer now uses the other one."),
                        Err(e) => answer.error(e.explain()),
                    }),
                );
            }
            Command::Clients => {
                let lines: Vec<String> = self
                    .view
                    .clients
                    .iter()
                    .map(|c| {
                        let last = if c.connected {
                            "connected".to_owned()
                        } else {
                            format!("last used {}", ago(c.last_used))
                        };
                        format!("{}  {}  {last}", c.id, c.about.name)
                    })
                    .collect();
                answer.ok(if lines.is_empty() {
                    "No computers are paired.".to_owned()
                } else {
                    lines.join("\n")
                });
            }
            Command::Revoke { client } => match self.find_client(&client) {
                Ok((id, name)) => match self.revoke(&id) {
                    Ok(_) => answer.ok(format!("{name} can't use this computer any more")),
                    Err(e) => answer.error(format!("{e:#}")),
                },
                Err(why) => answer.error(why),
            },
            Command::LetType { client, may } => match self.find_client(&client) {
                Ok((id, name)) => {
                    self.let_type(&id, may);
                    let can = if may { "can" } else { "can't" };
                    answer.ok(format!("{name} {can} type on this computer"));
                }
                Err(why) => answer.error(why),
            },
            Command::Update => match self.update_everything() {
                Ok(version) => answer.ok(format!("Updating to Yappr {version}")),
                Err(why) => answer.error(why),
            },
            Command::Quit => {
                answer.ok("");
                self.quit();
            }
        }
    }

    /// A paired device by its name or number.
    fn find_client(&self, client: &str) -> Result<(String, String), String> {
        let mut matching = self
            .view
            .clients
            .iter()
            .filter(|c| c.id == client || c.about.name == client);
        match (matching.next(), matching.next()) {
            (Some(c), None) => Ok((c.id.clone(), c.about.name.clone())),
            (None, _) => Err(format!("no paired computer is called {client}")),
            _ => Err(format!(
                "several are called {client}; use the number from: yappr clients list"
            )),
        }
    }

    fn describe(&self) -> String {
        let v = &self.view;
        let phase = match self.phase() {
            view::Phase::Idle => "ready",
            view::Phase::Recording => "recording",
            view::Phase::Transcribing => "transcribing",
            view::Phase::Inserting => "inserting",
        };
        let mut lines = vec![format!("Yappr {}: {phase}", crate::version())];
        let order: Vec<String> = v.order().iter().map(|w| self.describe_who(w)).collect();
        lines.push(format!("Transcribes on {}", order[0]));
        if order.len() > 1 {
            lines.push(format!("If that fails: {}", order[1..].join(", ")));
        }
        lines.push(match &v.settings.model {
            Some(model) => format!("Model here: {}", view::model_name(model)),
            None => "Model here: none".to_owned(),
        });
        if let Some(problem) = &v.sharing_problem {
            lines.push(format!("Sharing doesn't work: {problem}"));
        } else if v.settings.computers.share {
            lines.push(format!("Shared with {} paired", v.clients.len()));
        }
        lines.extend(self.describe_updates());
        if v.old_app {
            lines.push("The old Yappr is still running. Quit it from its tray icon.".into());
        }
        lines.join("\n")
    }

    fn describe_who(&self, who: &Who) -> String {
        let name = self.view.name(who);
        let Some(remote) = self.view.computer(who) else {
            return name;
        };
        let link = match remote.link {
            client::Link::Connected => "connected",
            client::Link::Connecting => "connecting",
            client::Link::Off => "off",
            client::Link::Refused(_) => "refuses this computer",
            client::Link::WrongCertificate => "has a different certificate; pair again",
        };
        format!("{name} ({link})")
    }

    fn describe_models(&self) -> String {
        let lines: Vec<String> = self
            .view
            .installed
            .iter()
            .map(|id| {
                let used = if self.view.settings.model.as_ref() == Some(id) {
                    "  in use"
                } else {
                    ""
                };
                format!("{id}{used}")
            })
            .collect();
        if lines.is_empty() {
            "No models are installed.".to_owned()
        } else {
            lines.join("\n")
        }
    }
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}
