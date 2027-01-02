//! Letting paired computers transcribe here.
//!
//! Their audio and text only ever exist in memory, and nothing about them is
//! logged beyond how long they were.

use super::{
    client::socket_config,
    code::{Code, SECRET},
    identity::{Clients, Identity, random},
    protocol::{
        About, Credentials, Inserted, Manage, PROTOCOL, Refusal, Status, ToClient, ToServer,
        Typing, compatible, decode_audio,
    },
    reach::Reach,
    tls,
};
use crate::{
    audio,
    engine::CancelToken,
    worker::{Answer, Job, Problem},
};
use anyhow::{Context, Result, bail};
use futures_util::{SinkExt, StreamExt};
use std::{
    collections::{HashMap, VecDeque},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{Notify, OwnedSemaphorePermit, Semaphore, mpsc, watch},
    time::timeout,
};
use tokio_rustls::{TlsAcceptor, server::TlsStream};
use tokio_tungstenite::{WebSocketStream, tungstenite::Message};

pub type InsertAnswer = Box<dyn FnOnce(Inserted) + Send>;

/// What the rest of the app does for clients.
pub trait Host: Send + Sync + 'static {
    fn transcribe(&self, job: Job);
    /// Audio is coming in, so load the model.
    fn prepare(&self);
    fn manage(&self, what: Manage);
    /// Spells a text for a phone the way this computer's words are. Another
    /// computer does that itself, with its own.
    fn spell(&self, text: String) -> String {
        text
    }
    /// Puts text at the cursor, for a client that may do that.
    fn insert(&self, text: String, answer: InsertAnswer);
    /// Someone paired, connected or left.
    fn clients_changed(&self);
}

pub const CODE_LIFETIME: Duration = Duration::from_secs(600);
/// Nobody dictates longer than this in one go.
pub const LONGEST_RECORDING: Duration = Duration::from_secs(1800);
const SIGN_IN_TIME: Duration = Duration::from_secs(10);
/// Callers that haven't said who they are, in total and per address. They have
/// places of their own, so strangers can't keep paired computers out for long.
const MOST_STRANGERS: usize = 32;
const STRANGERS_EACH: usize = 8;
/// One in use, and one left over from before the network changed.
const CONNECTIONS_EACH: usize = 2;
/// Recordings and transcriptions per connection at the same time, and how
/// much sound they may hold together.
const MOST_AT_ONCE: usize = 8;
const MOST_SOUND: Duration = Duration::from_secs(2 * LONGEST_RECORDING.as_secs());
/// How many texts are remembered, so that none is typed twice.
const TYPED_KEPT: usize = 256;
/// Wrong codes, per address and in total, in `ATTEMPT_WINDOW`. Tokens are too
/// long to guess, and a computer that was removed keeps trying its old one.
const ATTEMPTS_EACH: usize = 8;
const ATTEMPTS_ALL: usize = 40;
const ATTEMPT_WINDOW: Duration = Duration::from_secs(300);
/// Clients say something every few seconds.
const SILENCE: Duration = Duration::from_secs(30);

type Socket = WebSocketStream<TlsStream<TcpStream>>;

struct OpenCode {
    code: Code,
    expires: Instant,
}

struct Shared {
    identity: Arc<Identity>,
    clients: Arc<Clients>,
    about: About,
    port: u16,
    reach: Reach,
    host: Arc<dyn Host>,
    status: watch::Receiver<Status>,
    code: Mutex<Option<OpenCode>>,
    /// Open connections by client.
    connected: Mutex<HashMap<u64, (String, Arc<Bye>)>>,
    /// Nobody may stay or come in any more.
    closed: AtomicBool,
    strangers: Mutex<HashMap<IpAddr, usize>>,
    failures: Mutex<Vec<(IpAddr, Instant)>>,
    /// What was typed lately, by client. Everything is typed once, whatever a
    /// client sends.
    typed: Mutex<VecDeque<(String, u64)>>,
    /// Held by every connection that sends audio or waits for its text.
    working: Arc<()>,
}

/// Tells a connection to end.
#[derive(Default)]
struct Bye {
    notify: Notify,
    /// Its computer isn't paired any more.
    removed: AtomicBool,
}

/// A place for someone who hasn't signed in yet.
struct Stranger {
    shared: Arc<Shared>,
    ip: IpAddr,
    _place: OwnedSemaphorePermit,
}

impl Stranger {
    fn arrive(shared: &Arc<Shared>, places: &Arc<Semaphore>, ip: IpAddr) -> Option<Self> {
        let place = places.clone().try_acquire_owned().ok()?;
        let mut strangers = lock(&shared.strangers);
        let here = strangers.entry(ip).or_default();
        if *here >= STRANGERS_EACH {
            return None;
        }
        *here += 1;
        Some(Self {
            shared: shared.clone(),
            ip,
            _place: place,
        })
    }
}

impl Drop for Stranger {
    fn drop(&mut self) {
        let mut strangers = lock(&self.shared.strangers);
        if let Some(here) = strangers.get_mut(&self.ip) {
            *here -= 1;
            if *here == 0 {
                strangers.remove(&self.ip);
            }
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Accepts connections until it is dropped.
pub struct Server {
    shared: Arc<Shared>,
    accepting: tokio::task::JoinHandle<()>,
}

impl Server {
    pub async fn start(
        identity: Arc<Identity>,
        clients: Arc<Clients>,
        about: About,
        port: u16,
        reach: Reach,
        host: Arc<dyn Host>,
        status: watch::Receiver<Status>,
    ) -> Result<Self> {
        let v6 = SocketAddr::from((Ipv6Addr::UNSPECIFIED, port));
        let v4 = SocketAddr::from((Ipv4Addr::UNSPECIFIED, port));
        let listener = match TcpListener::bind(v6).await {
            Ok(listener) => listener,
            Err(_) => TcpListener::bind(v4)
                .await
                .with_context(|| format!("port {port} can't be used"))?,
        };
        let acceptor = TlsAcceptor::from(tls::server(&identity.certificate, &identity.key)?);
        let shared = Arc::new(Shared {
            identity,
            clients,
            about,
            port: listener.local_addr()?.port(),
            reach,
            host,
            status,
            code: Mutex::default(),
            connected: Mutex::default(),
            closed: AtomicBool::new(false),
            strangers: Mutex::default(),
            failures: Mutex::default(),
            typed: Mutex::default(),
            working: Arc::default(),
        });
        let accepting = tokio::spawn(accept(listener, acceptor, shared.clone()));
        Ok(Self { shared, accepting })
    }

    pub fn port(&self) -> u16 {
        self.shared.port
    }

    /// Whether it still answers when someone calls.
    pub fn is_open(&self) -> bool {
        !self.accepting.is_finished()
    }

    /// Whether a client is in the middle of a dictation.
    pub fn is_busy(&self) -> bool {
        Arc::strong_count(&self.shared.working) > 1
    }

    /// The current pairing code and the time it has left. Makes a new one if
    /// the last one was used or is too old. There is none without a network.
    pub fn code(&self) -> Option<(Code, Duration)> {
        self.code_for(&self.shared.reach.addresses())
    }

    /// The same with these addresses instead of those this computer has.
    pub fn code_for(&self, addresses: &[IpAddr]) -> Option<(Code, Duration)> {
        let mut open = lock(&self.shared.code);
        let now = Instant::now();
        let still = open.as_ref().filter(|c| c.expires > now);
        let (secret, expires) = still.map_or_else(
            || (random::<SECRET>(), now + CODE_LIFETIME),
            |c| (c.code.secret, c.expires),
        );
        // Made again each time: this computer may be in another network by now,
        // and the old addresses would lead nowhere.
        let fingerprint = self.shared.identity.fingerprint();
        let port = self.shared.reach.port(self.shared.port);
        let code = Code::new(addresses, port, &fingerprint, secret)?;
        *open = Some(OpenCode {
            code: code.clone(),
            expires,
        });
        Some((code, expires - now))
    }

    pub fn connected(&self) -> Vec<String> {
        let mut ids: Vec<_> = lock(&self.shared.connected)
            .values()
            .map(|c| c.0.clone())
            .collect();
        ids.sort();
        ids.dedup();
        ids
    }

    /// Takes a client's access away, including a connection it has open.
    pub fn revoke(&self, client: &str) -> Result<bool> {
        let known = self.shared.clients.remove(client)?;
        for (id, bye) in lock(&self.shared.connected).values() {
            if id == client {
                bye.removed.store(true, Ordering::Relaxed);
                bye.notify.notify_one();
            }
        }
        self.shared.host.clients_changed();
        Ok(known)
    }

    #[cfg(test)]
    pub fn let_type(&self, client: &str, may: bool) {
        self.shared.clients.let_type(client, may).unwrap();
    }

    #[cfg(test)]
    pub fn connections(&self) -> usize {
        lock(&self.shared.connected).len()
    }

    #[cfg(test)]
    pub fn expire_code(&self) {
        if let Some(open) = &mut *lock(&self.shared.code) {
            open.expires = Instant::now();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.accepting.abort();
        // Before looking at the list: whoever joins it later sees this.
        self.shared.closed.store(true, Ordering::SeqCst);
        for (_, bye) in lock(&self.shared.connected).values() {
            bye.notify.notify_one();
        }
    }
}

async fn accept(listener: TcpListener, acceptor: TlsAcceptor, shared: Arc<Shared>) {
    let places = Arc::new(Semaphore::new(MOST_STRANGERS));
    let mut number = 0;
    loop {
        number += 1;
        let (stream, address) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(e) => {
                log::warn!("a connection couldn't be accepted: {e}");
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
        };
        let ip = address.ip().to_canonical();
        let Some(stranger) = Stranger::arrive(&shared, &places, ip) else {
            continue;
        };
        let (acceptor, shared) = (acceptor.clone(), shared.clone());
        tokio::spawn(async move {
            if let Err(e) = connection(stream, stranger, acceptor, &shared, number).await {
                log::debug!("connection {number} ended: {e:#}");
            }
            if lock(&shared.connected).remove(&number).is_some() {
                shared.host.clients_changed();
            }
        });
    }
}

async fn send(socket: &mut Socket, message: &ToClient) -> Result<()> {
    let text = serde_json::to_string(message)?;
    timeout(SIGN_IN_TIME, socket.send(Message::text(text))).await??;
    Ok(())
}

/// The next message that isn't just a sign of life.
async fn receive(socket: &mut Socket) -> Result<ToServer> {
    loop {
        match socket.next().await.context("it hung up")?? {
            Message::Text(text) => return Ok(serde_json::from_str(&text)?),
            Message::Ping(_) | Message::Pong(_) => {}
            _ => bail!("it sent something else before signing in"),
        }
    }
}

async fn connection(
    stream: TcpStream,
    stranger: Stranger,
    acceptor: TlsAcceptor,
    shared: &Arc<Shared>,
    number: u64,
) -> Result<()> {
    stream.set_nodelay(true)?;
    let signing_in = async {
        let stream = acceptor.accept(stream).await?;
        let mut socket =
            tokio_tungstenite::accept_async_with_config(stream, Some(socket_config())).await?;
        let client = sign_in(&mut socket, stranger.ip, shared).await?;
        anyhow::Ok((socket, client))
    };
    let (socket, client) = timeout(SIGN_IN_TIME, signing_in).await??;
    drop(stranger);
    let bye = Arc::new(Bye::default());
    {
        let mut connected = lock(&shared.connected);
        connected.insert(number, (client.clone(), bye.clone()));
        let mut mine: Vec<_> = connected.iter().filter(|(_, c)| c.0 == client).collect();
        mine.sort_by_key(|(number, _)| **number);
        for (_, (_, old)) in mine.iter().rev().skip(CONNECTIONS_EACH) {
            old.notify.notify_one();
        }
    }
    if shared.closed.load(Ordering::SeqCst) {
        bail!("not shared any more");
    }
    // Removed while signing in.
    if !shared.clients.list().iter().any(|c| c.id == client) {
        bail!("removed");
    }
    shared.host.clients_changed();
    let mut session = Session {
        shared: shared.clone(),
        client,
        recordings: HashMap::new(),
        jobs: HashMap::new(),
        inserting: 0,
        working: None,
    };
    let result = session.run(socket, &bye).await;
    // Nobody is left to read the text.
    session.jobs.values().for_each(|(job, _)| job.cancel());
    result
}

/// Finds out who is calling. Audio isn't accepted before this is done.
async fn sign_in(socket: &mut Socket, ip: IpAddr, shared: &Shared) -> Result<String> {
    let ToServer::Hello { protocol, .. } = receive(socket).await? else {
        bail!("it didn't say hello");
    };
    let hello = ToClient::Hello {
        protocol: PROTOCOL,
        version: crate::version().to_owned(),
    };
    send(socket, &hello).await?;
    if let Err(reason) = compatible(protocol) {
        // Not the version it says it has: a stranger could write anything.
        log::debug!("the versions are too far apart");
        return refuse(socket, reason).await;
    }
    let (client, credentials) = match receive(socket).await? {
        ToServer::Pair { secret, about } => {
            if too_many_failures(shared, ip) {
                return refuse(socket, Refusal::TooManyAttempts).await;
            }
            if !use_code(shared, &secret) {
                lock(&shared.failures).push((ip, Instant::now()));
                return refuse(socket, Refusal::BadCode).await;
            }
            let credentials = shared.clients.add(about)?;
            log::info!("paired with a new computer");
            (credentials.client.clone(), Some(credentials))
        }
        ToServer::SignIn {
            client,
            token,
            about,
        } => {
            let given = Credentials { client, token };
            if !shared.clients.check(&given) {
                return refuse(socket, Refusal::NotPaired).await;
            }
            shared.clients.used(&given.client, Some(about));
            (given.client, None)
        }
        _ => return refuse(socket, Refusal::NotPaired).await,
    };
    // Pairing only needs addresses. Afterwards the name helps to find this
    // computer again when the router gave it another one.
    let addresses = shared.reach.addresses();
    let hosts = [format!("{}.local", shared.about.name)]
        .into_iter()
        .chain(addresses.iter().map(IpAddr::to_string));
    let port = shared.reach.port(shared.port);
    let welcome = ToClient::Welcome {
        server: shared.identity.id.clone(),
        about: shared.about.clone(),
        addresses: hosts.map(|h| super::code::address(&h, port)).collect(),
        credentials,
    };
    send(socket, &welcome).await?;
    Ok(client)
}

async fn refuse<T>(socket: &mut Socket, reason: Refusal) -> Result<T> {
    send(socket, &ToClient::Refused { reason }).await?;
    let _ = socket.close(None).await;
    bail!("refused: {reason:?}")
}

fn too_many_failures(shared: &Shared, ip: IpAddr) -> bool {
    let mut failures = lock(&shared.failures);
    failures.retain(|(_, at)| at.elapsed() < ATTEMPT_WINDOW);
    failures.len() >= ATTEMPTS_ALL || failures.iter().filter(|f| f.0 == ip).count() >= ATTEMPTS_EACH
}

/// Takes the code away if `secret` fits, so it can't be used again.
fn use_code(shared: &Shared, secret: &str) -> bool {
    let mut open = lock(&shared.code);
    let fits = open.as_ref().is_some_and(|c| {
        let expected = crate::hex(&c.code.secret);
        // Same time wherever the difference is.
        let same = expected.len() == secret.len()
            && expected
                .bytes()
                .zip(secret.bytes())
                .fold(0, |d, (a, b)| d | (a ^ b))
                == 0;
        c.expires > Instant::now() && same
    });
    if fits {
        *open = None;
    }
    fits
}

/// Only words. A line break would run a command in a terminal, and other
/// control characters can do worse.
fn clean(text: &str) -> String {
    let words = text.split(|c: char| c.is_control() || c.is_whitespace());
    words
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

struct Incoming {
    pcm: Vec<f32>,
    languages: Vec<String>,
    can_wait: bool,
}

struct Session {
    shared: Arc<Shared>,
    client: String,
    recordings: HashMap<u64, Incoming>,
    /// With the number of samples.
    jobs: HashMap<u64, (CancelToken, usize)>,
    /// Texts on their way to the cursor.
    inserting: usize,
    working: Option<Arc<()>>,
}

impl Session {
    async fn run(&mut self, mut socket: Socket, bye: &Bye) -> Result<()> {
        let (answers, mut answered) = mpsc::unbounded_channel::<(u64, Answer)>();
        let (outcomes, mut inserted) = mpsc::unbounded_channel::<(u64, Inserted)>();
        let mut status = self.shared.status.clone();
        let first = self.status(&status.borrow_and_update());
        send(&mut socket, &first).await?;
        loop {
            let idle = self.recordings.is_empty() && self.jobs.is_empty() && self.inserting == 0;
            self.working = (!idle).then(|| self.shared.working.clone());
            tokio::select! {
                () = bye.notify.notified() => {
                    if bye.removed.load(Ordering::Relaxed) {
                        let reason = Refusal::NotPaired;
                        let _ = send(&mut socket, &ToClient::Refused { reason }).await;
                    }
                    let _ = socket.close(None).await;
                    return Ok(());
                }
                message = timeout(SILENCE, socket.next()) => {
                    let reply = match message.context("it went silent")?.context("it hung up")?? {
                        Message::Text(text) => {
                            self.message(serde_json::from_str(&text)?, &answers, &outcomes)
                        },
                        Message::Binary(bytes) => self.audio(&bytes)?,
                        Message::Close(_) => return Ok(()),
                        _ => None,
                    };
                    if let Some(reply) = reply {
                        send(&mut socket, &reply).await?;
                    }
                }
                Some((id, answer)) = answered.recv() => {
                    // Cancelled ones are already gone from the list.
                    if self.jobs.remove(&id).is_some() {
                        let reply = match answer {
                            Ok(text) => {
                                let phone = self.shared.clients.is_phone(&self.client);
                                let text = text.map(|text| {
                                    if phone { self.shared.host.spell(text) } else { text }
                                });
                                ToClient::Text { id, text }
                            }
                            Err(problem) => ToClient::Failed { id, problem },
                        };
                        send(&mut socket, &reply).await?;
                    }
                }
                Some((id, outcome)) = inserted.recv() => {
                    self.inserting -= 1;
                    send(&mut socket, &ToClient::Inserted { id, outcome }).await?;
                }
                Ok(()) = status.changed() => {
                    let current = self.status(&status.borrow_and_update());
                    send(&mut socket, &current).await?;
                }
            }
        }
    }

    /// What this client may do is its own business.
    fn status(&self, status: &Status) -> ToClient {
        let mut status = status.clone();
        if status.typing == Typing::Allowed && !self.shared.clients.may_type(&self.client) {
            status.typing = Typing::NotAllowed;
        }
        // Names say something about people. Only a keyboard needs them.
        if !self.shared.clients.is_phone(&self.client) {
            status.words = None;
        }
        ToClient::Status(Box::new(status))
    }

    /// Whether this text is new. Remembers it if it is.
    fn is_new(&self, id: u64) -> bool {
        let this = (self.client.clone(), id);
        let mut typed = lock(&self.shared.typed);
        if typed.contains(&this) {
            return false;
        }
        typed.push_front(this);
        typed.truncate(TYPED_KEPT);
        true
    }

    fn message(
        &mut self,
        message: ToServer,
        answers: &mpsc::UnboundedSender<(u64, Answer)>,
        outcomes: &mpsc::UnboundedSender<(u64, Inserted)>,
    ) -> Option<ToClient> {
        match message {
            ToServer::Start {
                id,
                languages,
                can_wait,
            } => {
                self.forget(id);
                if self.recordings.len() + self.jobs.len() >= MOST_AT_ONCE {
                    let problem = Problem::Busy;
                    return Some(ToClient::Failed { id, problem });
                }
                self.shared.host.prepare();
                let languages = languages.into_iter().take(200).collect();
                let recording = Incoming {
                    pcm: Vec::new(),
                    languages,
                    can_wait,
                };
                self.recordings.insert(id, recording);
                None
            }
            ToServer::Finish { id, samples } => {
                let recording = self.recordings.remove(&id)?;
                if recording.pcm.len() as u64 != samples {
                    let problem = Problem::Failed;
                    return Some(ToClient::Failed { id, problem });
                }
                self.shared.clients.used(&self.client, None);
                let cancel = CancelToken::new();
                self.jobs.insert(id, (cancel.clone(), recording.pcm.len()));
                let answers = answers.clone();
                self.shared.host.transcribe(Job {
                    pcm: Arc::new(recording.pcm),
                    languages: recording.languages,
                    can_wait: recording.can_wait,
                    cancel,
                    answer: Box::new(move |answer| {
                        let _ = answers.send((id, answer));
                    }),
                });
                Some(ToClient::Received { id })
            }
            ToServer::Cancel { id } => {
                self.forget(id);
                None
            }
            ToServer::Manage(what) => {
                self.shared.host.manage(what);
                None
            }
            ToServer::Insert { id, text } => {
                let refused = |outcome| Some(ToClient::Inserted { id, outcome });
                if !self.shared.clients.may_type(&self.client) {
                    return refused(Inserted::NotAllowed);
                }
                if self.inserting >= MOST_AT_ONCE {
                    return refused(Inserted::Failed);
                }
                if !self.is_new(id) {
                    return None;
                }
                self.shared.clients.used(&self.client, None);
                self.inserting += 1;
                let outcomes = outcomes.clone();
                self.shared.host.insert(
                    clean(&text),
                    Box::new(move |outcome| {
                        let _ = outcomes.send((id, outcome));
                    }),
                );
                None
            }
            ToServer::Hello { .. }
            | ToServer::Pair { .. }
            | ToServer::SignIn { .. }
            | ToServer::Unknown => None,
        }
    }

    fn forget(&mut self, id: u64) {
        self.recordings.remove(&id);
        if let Some((cancel, _)) = self.jobs.remove(&id) {
            cancel.cancel();
        }
    }

    fn audio(&mut self, bytes: &[u8]) -> Result<Option<ToClient>> {
        let (id, pcm) = decode_audio(bytes).context("damaged audio")?;
        let recordings = self.recordings.values().map(|r| r.pcm.len());
        let all: usize = recordings.chain(self.jobs.values().map(|j| j.1)).sum();
        // Audio for something already cancelled may still be on its way.
        let Some(recording) = self.recordings.get_mut(&id) else {
            return Ok(None);
        };
        if recording.pcm.len() + pcm.len() > audio::samples(LONGEST_RECORDING.as_secs_f64()) {
            self.recordings.remove(&id);
            let problem = Problem::TooLong;
            return Ok(Some(ToClient::Failed { id, problem }));
        }
        if all + pcm.len() > audio::samples(MOST_SOUND.as_secs_f64()) {
            self.recordings.remove(&id);
            let problem = Problem::Busy;
            return Ok(Some(ToClient::Failed { id, problem }));
        }
        recording.pcm.extend(pcm);
        Ok(None)
    }
}
