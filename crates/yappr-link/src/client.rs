//! Using another computer's model.
//!
//! The recording always stays on this computer until its text has arrived.
//! After a lost connection the whole recording is simply sent again, under
//! the same number, and only the first answer counts.

use crate::{
    audio,
    code::Code,
    hex,
    paired::{self, Server, Servers, random},
    protocol::{
        AUDIO_CHUNK, About, Credentials, Inserted, LARGEST_MESSAGE, Manage, PROTOCOL, Refusal,
        Status, ToClient, ToServer, compatible, encode_audio,
    },
    request::{Answer, Problem, Request, Transcriber},
    tls,
};
use anyhow::{Context, bail};
use futures_util::{SinkExt, StreamExt};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex, MutexGuard, PoisonError, atomic::Ordering},
    time::{Duration, Instant, SystemTime},
};
use tokio::{
    net::TcpStream,
    runtime::Handle,
    sync::{Notify, mpsc},
    task::JoinSet,
    time::timeout,
};
use tokio_rustls::{TlsConnector, client::TlsStream};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{Message, protocol::WebSocketConfig},
};

/// A dictation doesn't wait longer than this for a connection.
pub const PATIENCE: Duration = Duration::from_secs(2);
/// Between tries of one address while others are still undecided.
const AGAIN: Duration = Duration::from_millis(200);
const SIGN_IN_TIME: Duration = Duration::from_secs(6);
const PING_EVERY: Duration = Duration::from_secs(5);
const SILENCE: Duration = Duration::from_secs(12);
/// Typing may take a while, above all with a script of someone's own.
const TYPING_TIME: Duration = Duration::from_secs(45);
const TICK: Duration = Duration::from_millis(25);
/// This often a connection may end over a finished recording. Whatever ends it
/// may well be the recording: it could crash the other computer every time.
const LOSSES: u32 = 3;
/// Between attempts while nobody is dictating.
const LONGEST_PAUSE: Duration = Duration::from_secs(15);

type Socket = WebSocketStream<TlsStream<TcpStream>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Connecting,
    Connected,
    Off,
    Refused(Refusal),
    /// Another certificate answered. It may not be the same computer.
    WrongCertificate,
}

/// What is known about a paired server.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub link: Link,
    pub about: About,
    pub status: Status,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum PairError {
    NotACode,
    Unreachable,
    /// Someone else answered at that address.
    WrongCertificate,
    Refused(Refusal),
}

impl PairError {
    pub fn explain(self) -> &'static str {
        match self {
            Self::NotACode => "That isn’t a code. Copy all of it on the other computer.",
            Self::Unreachable => {
                "The other computer doesn’t answer. Is Yappr running there, on the same network?"
            }
            Self::WrongCertificate => {
                "A different computer answered. Copy a new code on the other one."
            }
            Self::Refused(refusal) => refusal.explain(),
        }
    }
}

/// What became of a text for the other computer's cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Put {
    Answered(Inserted),
    /// It certainly isn't there.
    NotSent,
    /// It may be there. The answer got lost, and asking again could type it
    /// a second time.
    Unknown,
}

pub type PutAnswer = Box<dyn FnOnce(Put) + Send>;

enum Order {
    Transcribe(Request),
    Manage(Manage),
    Insert(String, PutAnswer),
    /// Connect now instead of at the next attempt.
    Connect,
    Stop,
}

struct Shared {
    servers: Arc<Servers>,
    server: Mutex<Server>,
    about: About,
    view: Mutex<View>,
    changed: Box<dyn Fn() + Send + Sync>,
    /// Something to do right away.
    wake: Arc<Notify>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    fn update(&self, f: impl FnOnce(&mut View)) {
        let changed = {
            let mut view = lock(&self.view);
            let before = view.clone();
            f(&mut view);
            *view != before
        };
        if changed {
            (self.changed)();
        }
    }
}

/// Keeps a connection to one paired computer for as long as it lives.
pub struct Remote {
    orders: mpsc::UnboundedSender<Order>,
    shared: Arc<Shared>,
}

impl Remote {
    /// Signs in once more, next to the connection this keeps.
    #[cfg(feature = "testing")]
    pub async fn sign_in_again(&self) -> Result<impl Sized + use<>, PairError> {
        let server = lock(&self.shared.server).clone();
        let hello = ToServer::SignIn {
            client: server.credentials.client.clone(),
            token: server.credentials.token.clone(),
            about: self.shared.about.clone(),
        };
        connect(server.addresses.clone(), unhex(&server.fingerprint), hello).await
    }

    pub fn start(
        runtime: &Handle,
        server: Server,
        servers: Arc<Servers>,
        about: About,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let (orders, inbox) = mpsc::unbounded_channel();
        let view = View {
            link: Link::Connecting,
            about: About {
                name: server.name.clone(),
                kind: server.kind,
            },
            status: Status::default(),
        };
        let shared = Arc::new(Shared {
            servers,
            server: Mutex::new(server),
            about,
            view: Mutex::new(view),
            changed: Box::new(changed),
            wake: Arc::default(),
        });
        runtime.spawn(run(shared.clone(), inbox));
        Self { orders, shared }
    }

    pub fn view(&self) -> View {
        lock(&self.shared.view).clone()
    }

    pub fn manage(&self, what: Manage) {
        let _ = self.orders.send(Order::Manage(what));
    }

    /// Looks right away whether a computer that was off is back.
    pub fn connect_now(&self) {
        let _ = self.orders.send(Order::Connect);
    }

    /// Puts text at the other computer's cursor, at most once. Without a
    /// connection it isn't sent later either: by then the cursor is
    /// somewhere else.
    pub fn insert(&self, text: String, answer: PutAnswer) {
        if let Err(e) = self.orders.send(Order::Insert(text, answer))
            && let Order::Insert(_, answer) = e.0
        {
            answer(Put::NotSent);
        }
    }
}

impl Transcriber for Remote {
    fn transcribe(&self, request: Request) {
        let wake = self.shared.wake.clone();
        request.recording.listen(move || wake.notify_one());
        if let Err(e) = self.orders.send(Order::Transcribe(request))
            && let Order::Transcribe(request) = e.0
        {
            (request.answer)(Err(Problem::Unreachable));
        }
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        let _ = self.orders.send(Order::Stop);
    }
}

/// A dictation on its way.
struct Pending {
    id: u64,
    request: Request,
    announced: bool,
    sent: usize,
    all_sent: bool,
    /// How often the connection ended although everything was recorded.
    lost: u32,
    /// Without a connection it's given up at this time.
    patience: Instant,
    /// With one, at this time.
    deadline: Option<Instant>,
}

impl Pending {
    fn new(request: Request) -> Self {
        Self {
            id: u64::from_le_bytes(random()),
            request,
            announced: false,
            sent: 0,
            all_sent: false,
            lost: 0,
            patience: Instant::now() + PATIENCE,
            deadline: None,
        }
    }

    /// The connection is gone, and with it everything the server had.
    fn start_over(&mut self) {
        if self.request.recording.is_finished() {
            self.lost += 1;
        }
        self.announced = false;
        self.sent = 0;
        self.all_sent = false;
        self.deadline = None;
        self.patience = Instant::now() + PATIENCE;
    }
}

fn answer(pending: &mut Vec<Pending>, index: usize, answer: Answer) {
    (pending.remove(index).request.answer)(answer);
}

/// Gives up on what was cancelled or lost too often, and without a connection
/// on what has waited long enough. A recording still in progress never gives
/// up: the connection may be back before it ends.
fn tidy(pending: &mut Vec<Pending>, connected: bool) -> Vec<u64> {
    let mut cancelled = Vec::new();
    let mut index = 0;
    while let Some(p) = pending.get(index) {
        let now = Instant::now();
        if p.request.cancel.is_cancelled() {
            cancelled.push(p.id);
            answer(pending, index, Err(Problem::Cancelled));
        } else if (!connected && p.request.recording.is_finished() && p.patience <= now)
            || p.deadline.is_some_and(|d| d <= now)
            || p.lost >= LOSSES
        {
            cancelled.push(p.id);
            answer(pending, index, Err(Problem::Unreachable));
        } else {
            index += 1;
        }
    }
    cancelled
}

/// A text on its way to the other computer's cursor.
struct Putting {
    id: u64,
    until: Instant,
    answer: PutAnswer,
}

async fn run(shared: Arc<Shared>, mut inbox: mpsc::UnboundedReceiver<Order>) {
    let mut pending: Vec<Pending> = Vec::new();
    let mut putting: Vec<Putting> = Vec::new();
    let mut failures = 0u32;
    loop {
        let server = lock(&shared.server).clone();
        let expected = unhex(&server.fingerprint);
        let hello = ToServer::SignIn {
            client: server.credentials.client.clone(),
            token: server.credentials.token.clone(),
            about: shared.about.clone(),
        };
        let connecting = connect(server.addresses.clone(), expected, hello);
        tokio::pin!(connecting);
        let result = loop {
            tokio::select! {
                result = &mut connecting => break result,
                order = inbox.recv() => match order {
                    Some(Order::Transcribe(request)) => pending.push(Pending::new(request)),
                    Some(Order::Manage(_) | Order::Connect) => {}
                    Some(Order::Insert(_, answer)) => answer(Put::NotSent),
                    Some(Order::Stop) | None => return give_up(pending),
                },
                () = tokio::time::sleep(TICK) => {
                    tidy(&mut pending, false);
                }
            }
        };
        match result {
            Ok(connected) => {
                failures = 0;
                remember(&shared, server, &connected);
                shared.update(|view| {
                    view.link = Link::Connected;
                    view.about = connected.about.clone();
                    view.status.version = connected.version.clone();
                });
                let socket = connected.socket;
                let stopped =
                    session(&shared, socket, &mut inbox, &mut pending, &mut putting).await;
                for p in putting.drain(..) {
                    (p.answer)(Put::Unknown);
                }
                if stopped {
                    return give_up(pending);
                }
                pending.iter_mut().for_each(Pending::start_over);
                shared.update(|view| view.link = Link::Connecting);
            }
            Err(e) => {
                // Quick tries during a dictation don't make the next one wait.
                failures = if pending.is_empty() {
                    failures.saturating_add(1)
                } else {
                    0
                };
                shared.update(|view| {
                    view.link = match e {
                        PairError::Refused(reason) => Link::Refused(reason),
                        PairError::WrongCertificate => Link::WrongCertificate,
                        _ => Link::Off,
                    }
                });
                let pause = Duration::from_millis(500) * 2u32.pow(failures.min(5));
                let until = Instant::now() + pause.min(LONGEST_PAUSE);
                // Someone dictating is worth trying harder for.
                while Instant::now() < until && pending.is_empty() {
                    tokio::select! {
                        order = inbox.recv() => match order {
                            Some(Order::Transcribe(request)) => pending.push(Pending::new(request)),
                            Some(Order::Connect) => break,
                            Some(Order::Manage(_)) => {}
                            Some(Order::Insert(_, answer)) => answer(Put::NotSent),
                            Some(Order::Stop) | None => return give_up(pending),
                        },
                        () = tokio::time::sleep_until(until.into()) => {}
                    }
                }
                tidy(&mut pending, false);
                if !pending.is_empty() {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }
        }
    }
}

fn give_up(pending: Vec<Pending>) {
    for p in pending {
        (p.request.answer)(Err(Problem::Unreachable));
    }
}

/// Keeps addresses the server has now, the one that just worked first.
fn remember(shared: &Shared, server: Server, connected: &Connected) {
    let mut addresses = vec![connected.address.clone()];
    for address in connected.addresses.iter().chain(&server.addresses) {
        if !addresses.contains(address) && addresses.len() < 12 {
            addresses.push(address.clone());
        }
    }
    let updated = Server {
        name: connected.about.name.clone(),
        kind: connected.about.kind,
        addresses,
        ..server.clone()
    };
    if updated != server {
        if let Err(e) = shared.servers.update(updated.clone()) {
            log::warn!("{e:#}");
        }
        *lock(&shared.server) = updated;
    }
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len() / 2)
        .filter_map(|i| u8::from_str_radix(text.get(i * 2..i * 2 + 2)?, 16).ok())
        .collect()
}

/// For both sides.
pub fn socket_config() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(LARGEST_MESSAGE))
        .max_frame_size(Some(LARGEST_MESSAGE))
        .read_buffer_size(32 << 10)
        // Without a limit, someone who sends pings and never reads the answers
        // could fill the memory.
        .max_write_buffer_size(1 << 20)
}

struct Connected {
    socket: Socket,
    server: String,
    about: About,
    version: String,
    address: String,
    addresses: Vec<String>,
    credentials: Option<Credentials>,
    fingerprint: Vec<u8>,
}

/// Tries every address at once and signs in at the first one that is the
/// right computer.
async fn connect(
    addresses: Vec<String>,
    fingerprint: Vec<u8>,
    sign_in: ToServer,
) -> Result<Connected, PairError> {
    let (config, pinned) = tls::client(fingerprint).map_err(|_| PairError::WrongCertificate)?;
    let connector = TlsConnector::from(config);
    let mut attempts = JoinSet::new();
    let attempt = |address: String, after: Duration| {
        let connector = connector.clone();
        async move {
            tokio::time::sleep(after).await;
            let result = async {
                let stream = timeout(PATIENCE, TcpStream::connect(&address)).await??;
                stream.set_nodelay(true)?;
                let name = rustls::pki_types::ServerName::try_from("yappr")?;
                let stream = timeout(SIGN_IN_TIME, connector.connect(name, stream)).await??;
                anyhow::Ok(stream)
            };
            let result = result.await;
            (address, result)
        }
    };
    // How many haven't given any answer yet.
    let mut open = addresses.len();
    let mut answered = HashSet::new();
    for address in addresses {
        attempts.spawn(attempt(address, Duration::ZERO));
    }
    let mut found = None;
    while let Some(result) = attempts.join_next().await {
        let Ok((address, result)) = result else {
            open = open.saturating_sub(1);
            continue;
        };
        if let Ok(stream) = result {
            found = Some((address, stream));
            break;
        }
        if answered.insert(address.clone()) {
            open -= 1;
        }
        // Looking up a name can take seconds. A computer that is just coming
        // back shouldn't have to wait for that.
        if open > 0 {
            attempts.spawn(attempt(address, AGAIN));
        } else {
            break;
        }
    }
    drop(attempts);
    let Some((address, stream)) = found else {
        return Err(if pinned.mismatch.load(Ordering::Relaxed) {
            PairError::WrongCertificate
        } else {
            PairError::Unreachable
        });
    };
    let mut connected = timeout(SIGN_IN_TIME, introduce(stream, address, sign_in))
        .await
        .map_err(|_| PairError::Unreachable)??;
    connected.fingerprint = connected
        .socket
        .get_ref()
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|c| c.first())
        .map(|c| paired::fingerprint(c).to_vec())
        .ok_or(PairError::WrongCertificate)?;
    Ok(connected)
}

async fn introduce(
    stream: TlsStream<TcpStream>,
    address: String,
    sign_in: ToServer,
) -> Result<Connected, PairError> {
    let lost = |_: anyhow::Error| PairError::Unreachable;
    let config = Some(socket_config());
    let (mut socket, _) =
        tokio_tungstenite::client_async_with_config("ws://yappr/", stream, config)
            .await
            .map_err(|_| PairError::Unreachable)?;
    let hello = ToServer::Hello {
        protocol: PROTOCOL,
        version: crate::version().to_owned(),
    };
    send(&mut socket, &hello).await.map_err(lost)?;
    let ToClient::Hello { protocol, version } = receive(&mut socket).await.map_err(lost)? else {
        return Err(PairError::Unreachable);
    };
    if let Err(reason) = compatible(protocol) {
        // Refusals are told from the server's point of view.
        return Err(PairError::Refused(match reason {
            Refusal::YouAreTooOld => Refusal::IAmTooOld,
            _ => Refusal::YouAreTooOld,
        }));
    }
    send(&mut socket, &sign_in).await.map_err(lost)?;
    match receive(&mut socket).await.map_err(lost)? {
        ToClient::Welcome {
            server,
            about,
            addresses,
            credentials,
        } => Ok(Connected {
            socket,
            server,
            about: about.cleaned(),
            version,
            address,
            addresses,
            credentials,
            fingerprint: Vec::new(),
        }),
        ToClient::Refused { reason } => Err(PairError::Refused(reason)),
        _ => Err(PairError::Unreachable),
    }
}

async fn send(socket: &mut Socket, message: &ToServer) -> anyhow::Result<()> {
    let text = Message::text(serde_json::to_string(message)?);
    timeout(SIGN_IN_TIME, socket.send(text)).await??;
    Ok(())
}

async fn receive(socket: &mut Socket) -> anyhow::Result<ToClient> {
    loop {
        match socket.next().await.context("it hung up")?? {
            Message::Text(text) => return Ok(serde_json::from_str(&text)?),
            Message::Ping(_) | Message::Pong(_) => {}
            _ => bail!("an unexpected message"),
        }
    }
}

/// Pairs with the computer a code came from.
pub async fn pair(code: &str, about: About) -> Result<Server, PairError> {
    let code = Code::parse(code).ok_or(PairError::NotACode)?;
    let hello = ToServer::Pair {
        secret: hex(&code.secret),
        about,
    };
    let mut connected = connect(code.addresses.clone(), code.fingerprint.to_vec(), hello).await?;
    let _ = connected.socket.close(None).await;
    let mut addresses = vec![connected.address];
    for address in connected.addresses.into_iter().chain(code.addresses) {
        if !addresses.contains(&address) {
            addresses.push(address);
        }
    }
    Ok(Server {
        id: connected.server,
        name: connected.about.name,
        kind: connected.about.kind,
        addresses,
        // The whole one from now on.
        fingerprint: hex(&connected.fingerprint),
        credentials: connected.credentials.ok_or(PairError::Unreachable)?,
    })
}

/// Runs until the connection breaks, or returns `true` when told to stop.
async fn session(
    shared: &Shared,
    mut socket: Socket,
    inbox: &mut mpsc::UnboundedReceiver<Order>,
    pending: &mut Vec<Pending>,
    putting: &mut Vec<Putting>,
) -> bool {
    let mut heard = Instant::now();
    let mut pinged = Instant::now();
    // Set when a dictation starts, to find out quickly if the other computer
    // is still there.
    let mut probe: Option<Instant> = None;
    let mut clock = (Instant::now(), SystemTime::now());
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let result = tokio::select! {
            message = socket.next() => match message {
                Some(Ok(message)) => {
                    heard = Instant::now();
                    probe = None;
                    handle(shared, message, pending, putting)
                }
                Some(Err(e)) => Err(e.into()),
                None => Err(anyhow::anyhow!("it hung up")),
            },
            order = inbox.recv() => match order {
                Some(Order::Transcribe(request)) => {
                    pending.push(Pending::new(request));
                    probe = Some(Instant::now() + PATIENCE);
                    pinged = Instant::now();
                    match ping(&mut socket).await {
                        Ok(()) => flush(&mut socket, pending).await,
                        e => e,
                    }
                }
                Some(Order::Manage(what)) => send(&mut socket, &ToServer::Manage(what)).await,
                Some(Order::Connect) => Ok(()),
                Some(Order::Insert(text, answer)) => {
                    let id = u64::from_le_bytes(random());
                    let until = Instant::now() + TYPING_TIME;
                    putting.push(Putting { id, until, answer });
                    send(&mut socket, &ToServer::Insert { id, text }).await
                }
                Some(Order::Stop) | None => {
                    let _ = timeout(Duration::from_secs(1), socket.close(None)).await;
                    return true;
                }
            },
            () = shared.wake.notified() => flush(&mut socket, pending).await,
            _ = tick.tick() => async {
                for id in tidy(pending, true) {
                    send(&mut socket, &ToServer::Cancel { id }).await?;
                }
                while let Some(late) = putting.iter().position(|p| p.until <= Instant::now()) {
                    (putting.remove(late).answer)(Put::Unknown);
                }
                // The computer slept, and connections don't survive that.
                let expected = clock.1 + clock.0.elapsed() + Duration::from_secs(8);
                let slept = SystemTime::now() > expected;
                clock = (Instant::now(), SystemTime::now());
                if slept || heard.elapsed() > SILENCE || probe.is_some_and(|p| p < Instant::now()) {
                    bail!("it stopped answering");
                }
                if pinged.elapsed() > PING_EVERY {
                    pinged = Instant::now();
                    ping(&mut socket).await?;
                }
                flush(&mut socket, pending).await
            }.await,
        };
        if let Err(e) = result {
            log::info!("the connection to the other computer ended: {e:#}");
            return false;
        }
    }
}

async fn ping(socket: &mut Socket) -> anyhow::Result<()> {
    timeout(PATIENCE, socket.send(Message::Ping(Default::default()))).await??;
    Ok(())
}

/// Sends what has been recorded since last time.
async fn flush(socket: &mut Socket, pending: &mut [Pending]) -> anyhow::Result<()> {
    for p in pending {
        if !p.announced {
            let start = ToServer::Start {
                id: p.id,
                languages: p.request.languages.clone(),
                can_wait: p.request.can_wait,
            };
            send(socket, &start).await?;
            p.announced = true;
        }
        while !p.all_sent {
            let (pcm, end) = p.request.recording.read(p.sent, AUDIO_CHUNK);
            // Many tiny messages only cost battery.
            if !end && pcm.len() < audio::samples(0.09) {
                break;
            }
            if !pcm.is_empty() {
                let message = Message::binary(encode_audio(p.id, &pcm));
                timeout(SIGN_IN_TIME, socket.send(message)).await??;
                p.sent += pcm.len();
            }
            if end {
                let finish = ToServer::Finish {
                    id: p.id,
                    samples: p.sent as u64,
                };
                send(socket, &finish).await?;
                p.all_sent = true;
                // Pings tell whether the server is alive. This is only for
                // one that is alive but never answers.
                let length = p.request.recording.length();
                p.deadline = Some(Instant::now() + Duration::from_secs(60) + length * 10);
            }
        }
    }
    Ok(())
}

fn handle(
    shared: &Shared,
    message: Message,
    pending: &mut Vec<Pending>,
    putting: &mut Vec<Putting>,
) -> anyhow::Result<()> {
    let text = match message {
        Message::Text(text) => text,
        Message::Close(_) => bail!("it said goodbye"),
        _ => return Ok(()),
    };
    // Answers to something no longer waited for are ignored.
    let find = |pending: &[Pending], id| pending.iter().position(|p| p.id == id);
    match serde_json::from_str(&text)? {
        ToClient::Text { id, text } => {
            if let Some(index) = find(pending, id) {
                answer(pending, index, Ok(text));
            }
        }
        ToClient::Failed { id, problem } => {
            if let Some(index) = find(pending, id) {
                answer(pending, index, Err(problem));
            }
        }
        ToClient::Inserted { id, outcome } => {
            if let Some(index) = putting.iter().position(|p| p.id == id) {
                (putting.remove(index).answer)(Put::Answered(outcome));
            }
        }
        ToClient::Status(status) => shared.update(|view| view.status = *status),
        ToClient::Refused { reason } => bail!("refused: {reason:?}"),
        ToClient::Hello { .. }
        | ToClient::Welcome { .. }
        | ToClient::Received { .. }
        | ToClient::Unknown => {}
    }
    Ok(())
}
