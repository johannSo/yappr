//! Everything the phone app decides. The app, its keyboard, its bubble and its
//! tile run in one process and share one [`Phone`]: one connection to each paired
//! computer, one history. Android's part only records, types and draws.
//!
//! No text is ever logged.

pub mod history;
mod order;
pub mod shared;
pub mod taught;
pub mod tile;
pub mod typing;
pub mod voice;

use anyhow::{Context, Result};
use history::{Entry, History, Journal, SHORTEST, samples};
use serde::{Deserialize, Serialize};
use shared::{Incoming, LONGEST_SHARED, Refused, Shown, Sound};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use taught::{Taught, Word};
use typing::KeyboardSettings;
use yappr_link::{
    client::{self, Link, PairError, Put, Remote, View},
    files::write_private,
    levels::Levels,
    order::{Round, Who},
    paired::{Server, Servers},
    protocol::{About, Inserted, Kind, Refusal, Typing},
    recording::Recording,
    request::{Answer, CancelToken, Problem, Request, Transcriber},
};

/// As on the desktop.
pub const LONGEST: Duration = Duration::from_secs(300);
/// Text fields come and go. The connection waits this long for the next one.
const LINGER: Duration = Duration::from_secs(20);
/// Sharing something may start the app. It waits this long for a computer to
/// be found.
const FINDING: Duration = Duration::from_secs(10);

/// Where on the phone someone speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Place {
    App,
    Keyboard,
    Bubble,
    /// The one in Quick Settings, see [`tile`].
    Tile,
    /// Yappr Voice, which another keyboard changed to.
    VoiceMethod,
    /// The panel that another app asked for.
    VoiceRequest,
}

/// Where the text should go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum To {
    /// Whoever recorded gets it, and types or copies it.
    Phone,
    /// The cursor of the computer that is chosen when speaking starts.
    Computer,
    /// Only the history: a note, what another app shared, or when trying again.
    History,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub languages: Vec<String>,
    pub keep_history: bool,
    /// What the switch on the Dictation page was left at.
    pub to_computer: bool,
    /// The chosen computer's id, see [`Phone::choose`]. Without one, or if it's
    /// gone, it is the one paired first.
    pub computer: Option<String>,
    /// Who transcribes, see [`Phone::sort`]. `None` is from before there was an
    /// order.
    pub order: Option<Vec<Who>>,
    pub setup_done: bool,
    pub keyboard: KeyboardSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            languages: Vec::new(),
            keep_history: true,
            to_computer: true,
            computer: None,
            order: None,
            setup_done: false,
            keyboard: KeyboardSettings::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Connecting,
    Connected,
    Off,
    /// It doesn't know this phone any more.
    NotPaired,
    PhoneTooOld,
    ComputerTooOld,
    WrongComputer,
}

/// A paired computer as the screens show it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Computer {
    pub id: String,
    pub name: String,
    pub laptop: bool,
    pub link: State,
    pub version: Option<String>,
    pub typing: Typing,
    /// It is connected, but can't transcribe.
    pub no_model: bool,
}

impl Computer {
    fn new(server: Server, view: Option<View>) -> Self {
        let link = match view.as_ref().map(|v| v.link) {
            None | Some(Link::Connecting) => State::Connecting,
            Some(Link::Connected) => State::Connected,
            Some(Link::Off) => State::Off,
            Some(Link::WrongCertificate) => State::WrongComputer,
            Some(Link::Refused(Refusal::YouAreTooOld)) => State::PhoneTooOld,
            Some(Link::Refused(Refusal::IAmTooOld)) => State::ComputerTooOld,
            Some(Link::Refused(Refusal::NotPaired)) => State::NotPaired,
            Some(Link::Refused(_)) => State::Off,
        };
        let status = view
            .map(|v| v.status)
            .filter(|_| link == State::Connected)
            .unwrap_or_default();
        Self {
            id: server.id,
            name: server.name,
            laptop: server.kind == Kind::Laptop,
            link,
            typing: status.typing,
            // The version comes first, the rest a moment later.
            no_model: status.model.is_none() && status.machine != Default::default(),
            version: Some(status.version).filter(|v| !v.is_empty()),
        }
    }
}

/// Everything the screens show about the computers and the settings.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Snapshot {
    /// The one paired first comes first.
    pub computers: Vec<Computer>,
    /// The id of the one whose cursor is meant. Only that one ever types.
    pub chosen: Option<String>,
    /// Who transcribes, the first choice first.
    pub order: Vec<Who>,
    /// The id of the one that would transcribe right now: the first one that
    /// can.
    pub transcriber: Option<String>,
    /// The id of the one that has what is being said or written, if it was
    /// passed on.
    pub stepped_in: Option<String>,
    pub settings: Settings,
    pub phone: String,
}

impl Snapshot {
    fn find(&self, id: Option<&str>) -> Option<&Computer> {
        self.computers.iter().find(|c| Some(c.id.as_str()) == id)
    }

    pub fn chosen(&self) -> Option<&Computer> {
        self.find(self.chosen.as_deref())
    }

    pub fn transcriber(&self) -> Option<&Computer> {
        self.find(self.transcriber.as_deref())
    }
}

/// How a text for the computer's cursor ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ended {
    Typed,
    /// On the computer's clipboard.
    CopiedThere,
    Failed,
    NotAllowed,
    Locked,
    NotSent,
    /// It may be there or not.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Event {
    Link(Box<Snapshot>),
    /// The microphone has to stop: the longest recording was reached.
    Stopped {
        id: u64,
        place: Place,
    },
    /// Type this, or copy it, and say so with [`Phone::typed`].
    Text {
        id: u64,
        place: Place,
        text: String,
    },
    /// What became of it on the computer. With a text, it has to be copied
    /// here, because it isn't certain to be there.
    There {
        id: u64,
        place: Place,
        computer: String,
        how: Ended,
        text: Option<String>,
    },
    /// A note is in the history, which is all that was wanted.
    Saved {
        id: u64,
        place: Place,
    },
    /// Nobody spoke, or only for a moment.
    Nothing {
        id: u64,
        place: Place,
        short: bool,
    },
    /// The recording is in the history.
    Failed {
        id: u64,
        place: Place,
        problem: String,
    },
    /// Read it again.
    History,
    /// The same for [`Phone::shown`].
    Shared,
    /// The words someone added, see [`Phone::words`].
    Words,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Cant {
    /// There is no computer to send it to.
    Unpaired,
    /// Something is being recorded already.
    Recording,
    /// The phone has no space left.
    Storage,
}

struct Job {
    place: Place,
    to: To,
    /// Whose cursor it is for. Stays the same if someone chooses another one
    /// meanwhile.
    target: Option<Computer>,
    /// Who was asked for the text.
    round: Round,
    /// Since when only the text is missing.
    finished: Option<Instant>,
    /// Only what happens to the text is still open.
    answered: bool,
    /// Said into a field that nothing should be remembered of.
    private: bool,
    /// It was in the history before, and someone tries it again.
    again: bool,
    recording: Arc<Recording>,
    journal: Option<Journal>,
}

struct Inner {
    history: History,
    settings: Settings,
    /// The connections, by the computer's id. While someone is on the screen
    /// there is one to each, so that it's known who is there.
    remotes: HashMap<String, Arc<Remote>>,
    /// Who is on the screen.
    places: HashSet<Place>,
    /// Counts up when someone arrives, so that an old goodbye is ignored.
    arrivals: u64,
    jobs: HashMap<u64, Job>,
    recording: Option<u64>,
    /// The computers that said they don't know this phone any more. Being off
    /// afterwards doesn't change that.
    forgotten: HashSet<String>,
    /// When the tile last began or ended a note.
    noted: Option<Instant>,
    /// What another app shared, while its page is open.
    shown: Option<Shown>,
}

type Watcher = Box<dyn Fn(&Event) + Send + Sync>;

struct Shared {
    dir: PathBuf,
    about: About,
    servers: Arc<Servers>,
    runtime: tokio::runtime::Runtime,
    inner: Mutex<Inner>,
    /// Files from other apps while they're decoded, by their number in the
    /// history. Locked after `inner`, if both are.
    incoming: Mutex<HashMap<u64, Incoming>>,
    /// Locked after `inner`, if both are.
    taught: Mutex<Taught>,
    /// Held while their file is written.
    words_file: Mutex<()>,
    watchers: Mutex<Vec<Arc<Watcher>>>,
    levels: Levels,
}

#[derive(Clone)]
pub struct Phone(Arc<Shared>);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn milliseconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// What can't be saved is at least said in the log.
fn saved(result: Result<()>) {
    if let Err(e) = result {
        log::error!("{e:#}");
    }
}

impl Phone {
    /// `name` is what the computer calls this phone.
    pub fn open(dir: &Path, name: &str) -> Result<Self> {
        let history = History::load(dir)?;
        let settings = fs::read(dir.join("settings.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let phone = Self(Arc::new(Shared {
            dir: dir.to_owned(),
            about: About {
                name: name.to_owned(),
                kind: Kind::Phone,
            }
            .cleaned(),
            servers: Arc::new(Servers::load(dir)?),
            runtime: yappr_link::runtime().context("can't start the network threads")?,
            inner: Mutex::new(Inner {
                history,
                settings,
                remotes: HashMap::new(),
                places: HashSet::new(),
                arrivals: 0,
                jobs: HashMap::new(),
                recording: None,
                forgotten: HashSet::new(),
                noted: None,
                shown: None,
            }),
            incoming: Mutex::default(),
            taught: Mutex::new(Taught::load(dir)),
            words_file: Mutex::default(),
            watchers: Mutex::default(),
            levels: Levels::default(),
        }));
        phone.settle_order();
        Ok(phone)
    }

    /// Calls `f` for everything that happens, from another thread.
    pub fn watch(&self, f: impl Fn(&Event) + Send + Sync + 'static) {
        lock(&self.0.watchers).push(Arc::new(Box::new(f)));
    }

    /// Never while `inner` is locked: watchers may ask for something.
    fn tell(&self, event: Event) {
        let watchers = lock(&self.0.watchers).clone();
        watchers.iter().for_each(|w| w(&event));
    }

    pub fn levels(&self) -> &Levels {
        &self.0.levels
    }

    // --- The connection ---

    /// Someone is on the screen and may want to speak.
    pub fn enter(&self, place: Place) {
        {
            let mut inner = lock(&self.0.inner);
            inner.places.insert(place);
            inner.arrivals += 1;
        }
        self.connect();
        self.tell_link();
    }

    /// The connections end a little later, unless someone else needs them.
    pub fn leave(&self, place: Place) {
        let arrivals = {
            let mut inner = lock(&self.0.inner);
            inner.places.remove(&place);
            inner.arrivals
        };
        let phone = self.clone();
        self.0.runtime.spawn(async move {
            loop {
                tokio::time::sleep(LINGER).await;
                if phone.hang_up(arrivals) {
                    return;
                }
            }
        });
    }

    /// Whether this is settled.
    fn hang_up(&self, arrivals: u64) -> bool {
        let mut inner = lock(&self.0.inner);
        if inner.arrivals != arrivals || !inner.places.is_empty() {
            return true;
        }
        if !inner.jobs.is_empty() || !lock(&self.0.incoming).is_empty() {
            return false;
        }
        inner.remotes.clear();
        true
    }

    /// To every computer there is no connection to yet.
    fn connect(&self) {
        let mut inner = lock(&self.0.inner);
        for server in self.0.servers.list() {
            inner.remotes.entry(server.id.clone()).or_insert_with(|| {
                let shared = Arc::downgrade(&self.0);
                Arc::new(Remote::start(
                    self.0.runtime.handle(),
                    server,
                    self.0.servers.clone(),
                    self.0.about.clone(),
                    move || {
                        if let Some(shared) = shared.upgrade() {
                            Phone(shared).tell_link();
                        }
                    },
                ))
            });
        }
    }

    /// Tries again now instead of at the next attempt.
    pub fn reconnect(&self) {
        {
            let mut inner = lock(&self.0.inner);
            if !inner.jobs.is_empty() {
                return;
            }
            let connected = |r: &Remote| r.view().link == Link::Connected;
            inner.remotes.retain(|_, remote| connected(remote));
        }
        self.connect();
        self.tell_link();
    }

    pub fn snapshot(&self) -> Snapshot {
        self.look(&lock(&self.0.inner))
    }

    fn look(&self, inner: &Inner) -> Snapshot {
        let computers: Vec<Computer> = self
            .0
            .servers
            .list()
            .into_iter()
            .map(|server| {
                let view = inner.remotes.get(&server.id).map(|r| r.view());
                let mut computer = Computer::new(server, view);
                if matches!(computer.link, State::Connecting | State::Off)
                    && inner.forgotten.contains(&computer.id)
                {
                    computer.link = State::NotPaired;
                }
                computer
            })
            .collect();
        let wanted = inner.settings.computer.as_ref();
        let chosen = computers
            .iter()
            .find(|c| Some(&c.id) == wanted)
            .or(computers.first())
            .map(|c| c.id.clone());
        let order = self.order(inner);
        let transcriber = yappr_link::order::first(&order, |w| inner.able(w));
        Snapshot {
            computers,
            chosen,
            transcriber: transcriber.and_then(Who::computer).map(str::to_owned),
            order,
            stepped_in: inner.stepped_in(),
            settings: inner.settings.clone(),
            phone: self.0.about.name.clone(),
        }
    }

    fn tell_link(&self) {
        self.remember_refusals();
        self.look_at_late();
        self.share_words();
        self.tell(Event::Link(Box::new(self.snapshot())));
    }

    fn remember_refusals(&self) {
        let mut inner = lock(&self.0.inner);
        let Inner {
            remotes, forgotten, ..
        } = &mut *inner;
        for (id, remote) in remotes {
            match remote.view().link {
                Link::Refused(Refusal::NotPaired) => forgotten.insert(id.clone()),
                Link::Connected => forgotten.remove(id),
                _ => false,
            };
        }
    }

    // --- Words ---

    /// Those that were added on purpose, here or on a computer.
    pub fn words(&self) -> Vec<Word> {
        lock(&self.0.taught).all()
    }

    /// False if it can't be one.
    pub fn teach(&self, word: &str) -> bool {
        let added = lock(&self.0.taught).add(word);
        if added {
            self.words_changed();
            self.share_words();
        }
        added
    }

    /// On all computers too, as soon as they're there.
    pub fn unteach(&self, word: &str) {
        let computers = self.0.servers.list().into_iter().map(|s| s.id);
        lock(&self.0.taught).delete(word, computers);
        self.words_changed();
        self.share_words();
    }

    fn words_changed(&self) {
        {
            let _file = lock(&self.0.words_file);
            let (file, bytes) = lock(&self.0.taught).to_save();
            saved(write_private(&file, &bytes));
        }
        self.tell(Event::Words);
    }

    /// Hears what the computers have, and tells them what they lack.
    fn share_words(&self) {
        let remotes = lock(&self.0.inner).remotes.clone();
        let mut new = false;
        for (id, remote) in remotes {
            let view = remote.view();
            let mut taught = lock(&self.0.taught);
            if view.link != Link::Connected {
                taught.lost(&id);
                continue;
            }
            let (tell, changed) = taught.heard(&id, &view.status);
            drop(taught);
            new |= changed;
            tell.into_iter().for_each(|what| remote.manage(what));
        }
        if new {
            self.words_changed();
        }
    }

    /// Pairs with the computer a code came from, next to those there are, and
    /// makes it the first choice for everything.
    pub fn pair(&self, code: &str) -> Result<(), PairError> {
        let paired = client::pair(code, self.0.about.clone());
        let server = self.0.runtime.block_on(paired)?;
        let id = server.id.clone();
        saved(self.0.servers.put(server));
        // If it was paired before, that connection has the old key.
        let old = {
            let mut inner = lock(&self.0.inner);
            inner.forgotten.remove(&id);
            inner.remotes.remove(&id)
        };
        drop(old);
        self.connect();
        let who = Who::Computer(id.clone());
        self.change_settings(|s| {
            s.computer = Some(id);
            let order = s.order.get_or_insert_default();
            order.retain(|w| *w != who);
            order.insert(0, who);
        });
        Ok(())
    }

    /// Forgets a computer. It keeps listing this phone until it's removed
    /// there.
    pub fn unpair(&self, id: &str) {
        let was_chosen = self.snapshot().chosen.as_deref() == Some(id);
        saved(self.0.servers.remove(id));
        // What is still waiting for it goes to another one or stays in the
        // history.
        let old = lock(&self.0.inner).remotes.remove(id);
        drop(old);
        let forgot = lock(&self.0.taught).forget(id);
        if forgot {
            self.words_changed();
        }
        let others = !self.0.servers.list().is_empty();
        self.change_settings(|s| {
            if let Some(order) = &mut s.order {
                order.retain(|w| w.computer() != Some(id));
            }
            if was_chosen {
                s.computer = None;
                // Nobody chose the cursor of the next one.
                s.to_computer &= !others;
            }
        });
    }

    /// Text goes to this computer's cursor from now on, whoever transcribes.
    pub fn choose(&self, id: &str) {
        self.change_settings(|s| {
            s.computer = Some(id.to_owned());
            s.to_computer = true;
        });
    }

    pub fn change_settings(&self, f: impl FnOnce(&mut Settings)) {
        let bytes = {
            let mut inner = lock(&self.0.inner);
            f(&mut inner.settings);
            serde_json::to_vec_pretty(&inner.settings)
        };
        if let Ok(bytes) = bytes {
            saved(write_private(&self.0.dir.join("settings.json"), &bytes));
        }
        self.tell_link();
    }

    // --- Dictating ---

    /// Begins a recording. It works without a connection too: a computer may be
    /// back before the end, and otherwise the recording is kept.
    pub fn start(&self, place: Place, to: To, private: bool) -> Result<u64, Cant> {
        // Nobody chose a cursor for a note, whatever is asked for.
        let to = if place == Place::Tile {
            To::History
        } else {
            to
        };
        self.connect();
        let id = {
            let mut inner = lock(&self.0.inner);
            let now = self.look(&inner);
            let round = self.first_round(&inner).ok_or(Cant::Unpaired)?;
            if inner.recording.is_some() {
                return Err(Cant::Recording);
            }
            let (id, journal) = inner.history.begin(milliseconds()).map_err(|e| {
                log::error!("{e:#}");
                Cant::Storage
            })?;
            inner.recording = Some(id);
            if place == Place::Tile {
                inner.noted = Some(Instant::now());
            }
            inner.jobs.insert(
                id,
                Job {
                    place,
                    to,
                    target: now.chosen().filter(|_| to == To::Computer).cloned(),
                    round,
                    finished: None,
                    answered: false,
                    private,
                    again: false,
                    recording: Recording::new(),
                    journal: Some(journal),
                },
            );
            id
        };
        self.0.levels.clear();
        self.ask(id);
        self.tell(Event::History);
        Ok(id)
    }

    /// Asks the computer whose turn it is for the text. Never while `inner` is
    /// locked: the answer may come at once.
    fn ask(&self, id: u64) {
        let (remote, request) = {
            let inner = lock(&self.0.inner);
            let Some(job) = inner.jobs.get(&id) else {
                return;
            };
            let settings = &inner.settings;
            let languages = match job.place {
                Place::Keyboard => settings.keyboard.spoken(&settings.languages),
                _ => typing::listen_for(&settings.languages),
            };
            let (phone, token) = (self.clone(), job.round.token().clone());
            let request = Request {
                recording: job.recording.clone(),
                languages,
                can_wait: false,
                cancel: token.clone(),
                answer: Box::new(move |answer| phone.answered(id, &token, answer)),
            };
            let remote = job.round.who().computer();
            let remote = remote.and_then(|id| inner.remotes.get(id));
            (remote.cloned(), request)
        };
        match remote {
            Some(remote) => remote.transcribe(request),
            None => (request.answer)(Err(Problem::Unreachable)),
        }
    }

    /// What the microphone heard: 16 kHz, one channel, 16 bits.
    pub fn audio(&self, id: u64, pcm: &[u8]) {
        let heard = samples(pcm);
        let (place, full) = {
            let mut inner = lock(&self.0.inner);
            if inner.recording != Some(id) {
                return;
            }
            let Some(job) = inner.jobs.get_mut(&id) else {
                return;
            };
            if let Some(journal) = &mut job.journal
                && let Err(e) = journal.add(pcm)
            {
                // It goes on in memory.
                log::error!("the recording can't be saved: {e}");
                job.journal = None;
            }
            job.recording.push(&heard);
            (job.place, job.recording.length() >= LONGEST)
        };
        self.0.levels.push(&heard);
        if full {
            self.tell(Event::Stopped { id, place });
            self.stop(id);
        }
    }

    /// That was all. The text comes as an event.
    pub fn stop(&self, id: u64) {
        let (recording, place) = {
            let mut inner = lock(&self.0.inner);
            if inner.recording != Some(id) {
                return;
            }
            inner.recording = None;
            let Some(job) = inner.jobs.get_mut(&id) else {
                return;
            };
            job.journal = None;
            job.finished = Some(Instant::now());
            let (recording, place) = (job.recording.clone(), job.place);
            if place == Place::Tile {
                inner.noted = Some(Instant::now());
            }
            saved(inner.history.complete(id, &recording));
            (recording, place)
        };
        if recording.length().as_secs_f64() < SHORTEST {
            self.cancel(id);
            self.tell(Event::Nothing {
                id,
                place,
                short: true,
            });
        } else {
            recording.finish();
            self.mind(id);
        }
    }

    /// Throws a recording away, or stops waiting for its text.
    pub fn cancel(&self, id: u64) {
        let job = {
            let mut inner = lock(&self.0.inner);
            inner.recording.take_if(|r| *r == id);
            let Some(job) = inner.jobs.remove(&id) else {
                return;
            };
            if job.again {
                saved(inner.history.change(id, |e| e.busy = false));
            } else {
                saved(inner.history.remove(id));
            }
            job
        };
        job.round.token().cancel();
        job.recording.finish();
        self.tell(Event::History);
    }

    /// Only the first answer counts, and only from whoever has it now.
    fn answered(&self, id: u64, token: &CancelToken, answer: Answer) {
        if self.has_answer(id, token, answer) {
            self.tell_link();
        }
    }

    /// Whether the screens may show someone else at work now.
    fn has_answer(&self, id: u64, token: &CancelToken, answer: Answer) -> bool {
        let mut inner = lock(&self.0.inner);
        let current = |j: &Job| !j.answered && j.round.is_waiting_for(token);
        if !inner.jobs.get(&id).is_some_and(current) {
            return false;
        }
        let Some(mut job) = inner.jobs.remove(&id) else {
            return false;
        };
        // Also if it says that someone cancelled it: nobody did, or the job
        // would be gone.
        if let Err(problem) = &answer {
            let now = self.look(&inner);
            let asked = now.find(job.round.who().computer());
            let name = asked.map_or("the computer", |c| c.name.as_str());
            let why = match asked {
                Some(c) if c.link == State::NotPaired => {
                    format!("{name} doesn’t know this phone any more")
                }
                _ => problem.explain(name),
            };
            job.round.failed_because(problem, why);
            // The recording is complete here, or still growing, so the next one
            // gets all of it.
            if let Some(next) = job.round.next(&now.order, |w| inner.able(w)) {
                job.round.pass_on(next);
                inner.jobs.insert(id, job);
                drop(inner);
                self.ask(id);
                self.mind(id);
                return true;
            }
        }
        // If it gave up before the end, for example because the recording is
        // too long for it, the microphone has nothing left to do.
        inner.recording.take_if(|r| *r == id);
        let (place, went_on) = (job.place, job.round.went_on());
        let stopped = !job.recording.is_finished();
        job.journal = None;
        let mut events = Vec::new();
        if stopped {
            events.push(Event::Stopped { id, place });
        }
        let text = match answer {
            Ok(text) => text.filter(|t| !t.trim().is_empty()),
            Err(_) => {
                let problem = job.round.problem().unwrap_or_default();
                // There may be space by now.
                saved(inner.history.complete(id, &job.recording));
                saved(inner.history.change(id, |e| {
                    e.problem = Some(problem.clone());
                    e.busy = false;
                }));
                drop(inner);
                events.push(Event::Failed { id, place, problem });
                events.push(Event::History);
                events.into_iter().for_each(|e| self.tell(e));
                return went_on;
            }
        };
        let Some(text) = text else {
            saved(inner.history.remove(id));
            let page = inner.shown.as_mut().filter(|s| s.id == id);
            events.push(match page {
                Some(page) => {
                    page.refused = Some(Refused::Silent);
                    Event::Shared
                }
                None => Event::Nothing {
                    id,
                    place,
                    short: false,
                },
            });
            drop(inner);
            events.push(Event::History);
            events.into_iter().for_each(|e| self.tell(e));
            return went_on;
        };
        let text = text.trim().to_owned();
        let forget = job.private || !inner.settings.keep_history;
        // Saved first: whatever happens next, the text isn't lost.
        saved(inner.history.change(id, |e| {
            e.text = Some(text.clone());
            e.problem = None;
            e.busy = false;
            // The other app still has it.
            e.passing = e.shared && forget;
        }));
        // Only the one it was meant for, whoever transcribed it.
        let target = job.target.clone();
        let remote = target.as_ref().and_then(|t| inner.remotes.get(&t.id));
        let remote = remote.cloned();
        // Still a job, so that the connection stays and `typed` knows it.
        let (to, again) = (job.to, job.again);
        job.private = forget;
        job.answered = true;
        if to != To::History {
            inner.jobs.insert(id, job);
        }
        drop(inner);
        events.push(Event::History);
        events.into_iter().for_each(|e| self.tell(e));
        match to {
            // Kept even without a history: the text is nowhere else.
            To::History if again => {}
            To::History => self.tell(Event::Saved { id, place }),
            To::Phone => self.tell(Event::Text { id, place, text }),
            To::Computer => {
                let computer = target.map_or_else(|| "the computer".to_owned(), |t| t.name);
                let phone = self.clone();
                let kept = text.clone();
                let put = move |put| phone.put(id, place, computer, kept, put);
                match remote {
                    Some(remote) => remote.insert(text, Box::new(put)),
                    None => put(Put::NotSent),
                }
            }
        }
        went_on
    }

    /// The text is at the phone's cursor or on its clipboard.
    pub fn typed(&self, id: u64) {
        self.finish(id, None);
    }

    fn put(&self, id: u64, place: Place, computer: String, text: String, put: Put) {
        let how = match put {
            Put::Answered(Inserted::Typed) => Ended::Typed,
            Put::Answered(Inserted::Copied) => Ended::CopiedThere,
            Put::Answered(Inserted::NotAllowed) => Ended::NotAllowed,
            Put::Answered(Inserted::Locked) => Ended::Locked,
            Put::Answered(Inserted::Failed) => Ended::Failed,
            Put::NotSent => Ended::NotSent,
            Put::Unknown => Ended::Unknown,
        };
        let there = matches!(how, Ended::Typed | Ended::CopiedThere);
        if there {
            self.finish(id, Some(&computer));
        }
        self.tell(Event::There {
            id,
            place,
            computer,
            how,
            text: (!there).then_some(text),
        });
    }

    fn finish(&self, id: u64, typed_on: Option<&str>) {
        {
            let mut inner = lock(&self.0.inner);
            let Some(job) = inner.jobs.remove(&id) else {
                return;
            };
            if job.private {
                saved(inner.history.remove(id));
            } else if let Some(name) = typed_on {
                saved(
                    inner
                        .history
                        .change(id, |e| e.typed_on = Some(name.to_owned())),
                );
            }
        }
        self.tell(Event::History);
    }

    // --- The history ---

    /// Newest first.
    pub fn history(&self) -> Vec<Entry> {
        lock(&self.0.inner).history.list().to_vec()
    }

    /// Transcribes a recording that failed. The text goes into the history,
    /// because by now the cursor is somewhere else.
    pub fn again(&self, id: u64) -> Result<(), Cant> {
        self.connect();
        let file = lock(&self.0.inner).history.file(id);
        let pcm = history::read(&file).map_err(|_| Cant::Recording)?;
        {
            let mut inner = lock(&self.0.inner);
            let round = self.first_round(&inner).ok_or(Cant::Unpaired)?;
            let gone = inner.history.get(id).is_none_or(|e| e.text.is_some());
            if gone || inner.jobs.contains_key(&id) {
                return Err(Cant::Recording);
            }
            inner.jobs.insert(
                id,
                Job {
                    place: Place::App,
                    to: To::History,
                    target: None,
                    round,
                    finished: Some(Instant::now()),
                    answered: false,
                    private: false,
                    again: true,
                    recording: Recording::complete(pcm),
                    journal: None,
                },
            );
            saved(inner.history.change(id, |e| e.busy = true));
        }
        self.ask(id);
        self.mind(id);
        self.tell(Event::History);
        Ok(())
    }

    pub fn delete(&self, id: u64) {
        {
            let mut inner = lock(&self.0.inner);
            if inner.history.get(id).is_none_or(|e| e.busy) || inner.jobs.contains_key(&id) {
                return;
            }
            saved(inner.history.remove(id));
        }
        self.tell(Event::History);
    }

    pub fn clear_history(&self) {
        saved(lock(&self.0.inner).history.clear());
        self.tell(Event::History);
    }

    // --- Shared from other apps ---

    /// Someone shares a recording from another app. Its sound comes next, then
    /// [`Phone::shared`]. The text only ever goes into the history and onto the
    /// page for it, because nobody chose a cursor. Without a number there is
    /// nothing to do any more.
    pub fn share(&self) -> Option<u64> {
        self.connect();
        let id = {
            let mut inner = lock(&self.0.inner);
            let (id, refused) = match inner.history.receive(milliseconds()) {
                Ok((id, file)) => {
                    lock(&self.0.incoming).insert(id, Incoming::new(file));
                    (id, None)
                }
                Err(e) => {
                    log::error!("{e:#}");
                    (0, Some(Refused::Storage))
                }
            };
            inner.shown = Some(Shown { id, refused });
            refused.is_none().then_some(id)
        };
        self.tell(Event::History);
        self.tell(Event::Shared);
        id
    }

    /// How long the file says it is, if it does, so that nobody waits for a no.
    /// False if the rest isn't needed.
    pub fn shared_length(&self, id: u64, length: Duration) -> bool {
        let fits = length <= LONGEST_SHARED;
        if !fits && lock(&self.0.incoming).contains_key(&id) {
            self.refuse(id, Refused::TooLong);
        }
        fits
    }

    /// The next piece of its sound. False if the rest isn't needed.
    pub fn shared_sound(&self, id: u64, sound: Sound, bytes: &[u8]) -> bool {
        let added = match lock(&self.0.incoming).get_mut(&id) {
            Some(incoming) => incoming.add(sound, bytes),
            None => return false,
        };
        added.map_err(|why| self.refuse(id, why)).is_ok()
    }

    /// That was all of it, or all that could be decoded. This may take a while.
    pub fn shared(&self, id: u64, whole: bool) {
        let ended = match lock(&self.0.incoming).get_mut(&id) {
            Some(incoming) => incoming.end(whole),
            None => return,
        };
        if let Err(why) = ended {
            return self.refuse(id, why);
        }
        self.wait_for_a_computer();
        if self.again(id) == Err(Cant::Unpaired) {
            // It can be tried again after pairing one.
            let problem = "no computer is paired yet".to_owned();
            saved(lock(&self.0.inner).history.change(id, |e| {
                e.problem = Some(problem.clone());
                e.busy = false;
            }));
            let place = Place::App;
            self.tell(Event::Failed { id, place, problem });
            self.tell(Event::History);
        }
        // Until now it kept the connections.
        lock(&self.0.incoming).remove(&id);
    }

    /// Nothing of it is kept, since the other app still has it.
    fn refuse(&self, id: u64, why: Refused) {
        {
            let mut inner = lock(&self.0.inner);
            lock(&self.0.incoming).remove(&id);
            saved(inner.history.remove(id));
            if let Some(page) = inner.shown.as_mut().filter(|s| s.id == id) {
                page.refused = Some(why);
            }
        }
        self.tell(Event::History);
        self.tell(Event::Shared);
    }

    /// Until then a recording would be given up at once, because it's complete
    /// and nobody is there.
    fn wait_for_a_computer(&self) {
        let until = Instant::now() + FINDING;
        while Instant::now() < until {
            let now = self.snapshot();
            let ready = |c: &Computer| c.link == State::Connected && !c.no_model;
            let found = now.transcriber().is_some_and(ready);
            if found || now.computers.iter().all(|c| c.link != State::Connecting) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// What was shared last, until [`Phone::close_shown`].
    pub fn shown(&self) -> Option<Shown> {
        lock(&self.0.inner).shown
    }

    /// Someone closed its page.
    pub fn close_shown(&self, id: u64) {
        {
            let mut inner = lock(&self.0.inner);
            if inner.shown.take_if(|s| s.id == id).is_none() {
                return;
            }
            if inner.history.get(id).is_some_and(|e| e.passing) {
                saved(inner.history.remove(id));
            }
        }
        self.tell(Event::History);
        self.tell(Event::Shared);
    }
}
