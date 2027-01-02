//! A small pretended GNOME on a bus of its own: apps with text fields, and
//! portals that ask nobody. The tests below run the real code against it.
//! Without `dbus-run-session` they have nothing to do.

use super::{
    News, Shortcut, Typing,
    bus::{self, Bus, Object},
    insert::Gnome,
    memory::Memory,
    notify,
    shortcut::{self, Key, Order, Pressed, Wanted},
};
use crate::{
    insert::{Environment, Outcome, Way},
    paths::testing::Temp,
    settings::Insert,
};
use async_io::{Timer, block_on};
use std::{
    cell::RefCell,
    collections::HashMap,
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, MutexGuard,
        mpsc::{Receiver, RecvTimeoutError, channel},
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
// A part of what `interface` makes only looks for this name.
use zbus5 as zbus;
use zbus5::{
    Connection, connection, fdo, interface,
    message::Header,
    zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value},
};

const ROOT: &str = "/org/a11y/atspi/accessible/root";
const WINDOW: &str = "/org/a11y/atspi/accessible/window";
const FIELD: &str = "/org/a11y/atspi/accessible/field";

const ACTIVE: u32 = 1;
const EDITABLE: u32 = 7;
const FOCUSED: u32 = 12;
const SHOWING: u32 = 25;

/// A test that hangs has to fail instead of holding up all the others.
fn limited(test: impl FnOnce() + Send + 'static) {
    let (tell, done) = channel();
    let running = std::thread::spawn(move || {
        // Goes away with the thread, whether the test works or not.
        let _tell: std::sync::mpsc::Sender<()> = tell;
        test();
    });
    let ended = done.recv_timeout(Duration::from_secs(60));
    assert_ne!(ended, Err(RecvTimeoutError::Timeout), "the test hangs");
    if let Err(e) = running.join() {
        std::panic::resume_unwind(e);
    }
}

/// Without any folder of services. The usual configuration would start the
/// real portal of whoever runs the tests as soon as one is asked for, and it
/// would ask on their screen.
const NOTHING_REAL: &str = r#"<!DOCTYPE busconfig PUBLIC
 "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=/tmp</listen>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#;

/// A bus that ends with the test.
struct PrivateBus {
    child: Child,
    address: String,
    _temp: Temp,
}

impl PrivateBus {
    fn start() -> Option<Self> {
        let temp = Temp::new();
        let config = temp.0.join("bus.conf");
        std::fs::write(&config, NOTHING_REAL).unwrap();
        // It lives until its input is closed. It must not know the screen.
        let child = Command::new("dbus-run-session")
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .arg("--config-file")
            .arg(config)
            .args(["--", "sh", "-c", "echo $DBUS_SESSION_BUS_ADDRESS; exec cat"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut child) = child else {
            eprintln!("skipped: dbus-run-session isn't installed");
            return None;
        };
        let mut address = String::new();
        BufReader::new(child.stdout.take()?)
            .read_line(&mut address)
            .ok()?;
        let address = address.trim().to_owned();
        assert!(!address.is_empty(), "the private bus didn't start");
        let bus = Self {
            child,
            address,
            _temp: temp,
        };
        // Better no test than one that reaches the real desktop.
        let dbus = Object::new("org.freedesktop.DBus", "/org/freedesktop/DBus");
        let could_start: Vec<String> = block_on(async {
            let ours = Bus::at(&bus.address, bus::ANSWER).await.unwrap();
            ours.call(&dbus, &dbus.app, "ListActivatableNames", &())
                .await
                .unwrap()
        });
        assert_eq!(could_start, ["org.freedesktop.DBus"]);
        Some(bus)
    }
}

impl PrivateBus {
    /// Stops the bus in the middle of everything, or lets it go on.
    fn freeze(&self, frozen: bool) {
        let me = self.child.id();
        let children = std::fs::read_to_string(format!("/proc/{me}/task/{me}/children"));
        let children = children.unwrap_or_default();
        let is_bus = |pid: &&str| {
            std::fs::read_to_string(format!("/proc/{pid}/comm"))
                .is_ok_and(|name| name.trim() == "dbus-daemon")
        };
        let bus = children.split_whitespace().find(is_bus);
        let bus: i32 = bus.expect("the bus runs").parse().unwrap();
        let signal = if frozen { libc::SIGSTOP } else { libc::SIGCONT };
        // SAFETY: only sends a signal, to a process this test started.
        assert_eq!(unsafe { libc::kill(bus, signal) }, 0);
    }
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        for _ in 0..200 {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Manner {
    #[default]
    Good,
    /// As many real apps do.
    SaysYesAndDoesNothing,
    CannotInsert,
    /// Inserts at once, but its answer comes too late.
    AnswersLate,
    FailsInItsOwnWords,
    /// Never answers questions about its text.
    Hangs,
}

/// What an app shows, and everything that happened.
#[derive(Default)]
struct World {
    shown: bool,
    text: String,
    cursor: usize,
    selection: Option<(i32, i32)>,
    toolkit: &'static str,
    app: &'static str,
    role: u32,
    manner: Manner,
    has_collection: bool,
    inserts: u32,
    /// Keys as they went down (true) and up.
    keys: Vec<(i32, bool)>,
    /// What the user answers to questions about the keyboard: 0 is yes.
    answer: u32,
    questions: u32,
    tokens: u32,
    gives_tokens: bool,
    sessions: u32,
    closed: u32,
    /// The names and triggers of the shortcuts that were asked for.
    shortcuts: Vec<(String, Option<String>)>,
    order: Vec<&'static str>,
}

type Shared = Arc<Mutex<World>>;

fn lock(world: &Shared) -> MutexGuard<'_, World> {
    world.lock().unwrap()
}

struct Status(Shared);
#[interface(name = "org.a11y.Status", crate = "zbus5")]
impl Status {
    #[zbus(property)]
    fn is_enabled(&self) -> bool {
        lock(&self.0).shown
    }
}

struct AccessibilityBus(String);
#[interface(name = "org.a11y.Bus", crate = "zbus5")]
impl AccessibilityBus {
    fn get_address(&self) -> String {
        self.0.clone()
    }
}

type Reference = (String, OwnedObjectPath);

/// One part of an app, or the list of all apps.
struct Accessible {
    world: Shared,
    name: Option<&'static str>,
    states: Vec<u32>,
    children: Vec<Reference>,
    is_field: bool,
}

#[interface(name = "org.a11y.atspi.Accessible", crate = "zbus5")]
impl Accessible {
    #[zbus(property)]
    fn name(&self) -> String {
        let app = lock(&self.world).app;
        self.name.unwrap_or(app).to_owned()
    }
    fn get_state(&self) -> Vec<u32> {
        let mut states = vec![0; 2];
        for s in &self.states {
            states[(s / 32) as usize] |= 1 << (s % 32);
        }
        states
    }
    fn get_children(&self) -> Vec<Reference> {
        self.children.clone()
    }
    fn get_role(&self) -> u32 {
        lock(&self.world).role
    }
    fn get_interfaces(&self) -> Vec<String> {
        let all: &[&str] = if self.is_field {
            &[
                "org.a11y.atspi.Accessible",
                "org.a11y.atspi.Text",
                "org.a11y.atspi.EditableText",
            ]
        } else {
            &["org.a11y.atspi.Accessible"]
        };
        all.iter().map(|s| (*s).to_owned()).collect()
    }
}

type Rule = (
    Vec<i32>,
    i32,
    HashMap<String, String>,
    i32,
    Vec<i32>,
    i32,
    Vec<String>,
    i32,
    bool,
);

struct Collection(Shared, Reference);
#[interface(name = "org.a11y.atspi.Collection", crate = "zbus5")]
impl Collection {
    fn get_matches(
        &self,
        rule: Rule,
        _sort: u32,
        _count: i32,
        _all: bool,
    ) -> fdo::Result<Vec<Reference>> {
        if !lock(&self.0).has_collection {
            return Err(fdo::Error::UnknownInterface("no".into()));
        }
        assert_eq!(rule.0, [1 << FOCUSED, 0]);
        lock(&self.0).order.push("collection");
        Ok(vec![self.1.clone()])
    }
}

struct Application(Shared);
#[interface(name = "org.a11y.atspi.Application", crate = "zbus5")]
impl Application {
    #[zbus(property)]
    fn toolkit_name(&self) -> String {
        lock(&self.0).toolkit.to_owned()
    }
}

struct Text(Shared);
#[interface(name = "org.a11y.atspi.Text", crate = "zbus5")]
impl Text {
    #[zbus(property)]
    fn caret_offset(&self) -> i32 {
        lock(&self.0).cursor as i32
    }
    #[zbus(property)]
    fn character_count(&self) -> i32 {
        lock(&self.0).text.chars().count() as i32
    }
    async fn get_n_selections(&self) -> i32 {
        if lock(&self.0).manner == Manner::Hangs {
            Timer::after(Duration::from_secs(30)).await;
        }
        i32::from(lock(&self.0).selection.is_some())
    }
    fn get_selection(&self, _n: i32) -> (i32, i32) {
        lock(&self.0).selection.unwrap_or_default()
    }
    fn set_caret_offset(&self, offset: i32) -> bool {
        lock(&self.0).cursor = offset as usize;
        true
    }
}

struct EditableText(Shared);
#[interface(name = "org.a11y.atspi.EditableText", crate = "zbus5")]
impl EditableText {
    async fn insert_text(&self, position: i32, text: String, length: i32) -> fdo::Result<bool> {
        let manner = lock(&self.0).manner;
        match manner {
            Manner::CannotInsert => return Err(fdo::Error::NotSupported("no".into())),
            Manner::SaysYesAndDoesNothing => return Ok(true),
            _ => {}
        }
        {
            let mut world = lock(&self.0);
            world.inserts += 1;
            // The way each toolkit treats the length.
            let text = if world.toolkit == "Qt" {
                let mut units: Vec<u16> = text.encode_utf16().collect();
                units.resize(length as usize, 0);
                String::from_utf16_lossy(&units)
            } else {
                text.as_bytes()[..length as usize]
                    .to_vec()
                    .try_into()
                    .expect("cut between letters")
            };
            let at = world
                .text
                .char_indices()
                .nth(position as usize)
                .map_or(world.text.len(), |(i, _)| i);
            // The cursor stays in front of it, as in GTK.
            world.text.insert_str(at, &text);
        }
        match manner {
            Manner::AnswersLate => {
                Timer::after(Duration::from_secs(4)).await;
                Ok(true)
            }
            Manner::FailsInItsOwnWords => Err(fdo::Error::Failed("secret words".into())),
            _ => Ok(true),
        }
    }
}

/// Sends the answer to a request, the way the portal does.
async fn respond(
    connection: &Connection,
    header: &Header<'_>,
    options: &HashMap<String, OwnedValue>,
    code: u32,
    results: HashMap<&str, Value<'_>>,
) -> fdo::Result<OwnedObjectPath> {
    let sender = header.sender().unwrap();
    let token: &str = options["handle_token"].downcast_ref().unwrap();
    let me = sender.trim_start_matches(':').replace('.', "_");
    let handle = format!("/org/freedesktop/portal/desktop/request/{me}/{token}");
    connection
        .emit_signal(
            Some(sender.clone()),
            handle.as_str(),
            "org.freedesktop.portal.Request",
            "Response",
            &(code, results),
        )
        .await?;
    Ok(OwnedObjectPath::try_from(handle).unwrap())
}

/// Every session the portals open, at one place.
const SESSION: &str = "/org/freedesktop/portal/desktop/session/pretended";

struct Session(Shared);
#[interface(name = "org.freedesktop.portal.Session", crate = "zbus5")]
impl Session {
    fn close(&self) {
        lock(&self.0).closed += 1;
    }
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        1
    }
}

struct Registry(Shared);
#[interface(name = "org.freedesktop.host.portal.Registry", crate = "zbus5")]
impl Registry {
    fn register(&self, app: String, _options: HashMap<String, OwnedValue>) {
        assert_eq!(app, "yappr");
        lock(&self.0).order.push("introduced");
    }
}

struct RemoteDesktop(Shared);
#[interface(name = "org.freedesktop.portal.RemoteDesktop", crate = "zbus5")]
impl RemoteDesktop {
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        2
    }
    async fn create_session(
        &self,
        options: HashMap<String, OwnedValue>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> fdo::Result<OwnedObjectPath> {
        lock(&self.0).sessions += 1;
        let results = HashMap::from([("session_handle", SESSION.into())]);
        respond(connection, &header, &options, 0, results).await
    }
    async fn select_devices(
        &self,
        _session: OwnedObjectPath,
        options: HashMap<String, OwnedValue>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> fdo::Result<OwnedObjectPath> {
        {
            let mut world = lock(&self.0);
            let expected = format!("token{}", world.tokens);
            let known = options
                .get("restore_token")
                .is_some_and(|t| t.downcast_ref::<&str>().unwrap() == expected);
            if !known {
                world.questions += 1;
            }
        }
        respond(connection, &header, &options, 0, HashMap::new()).await
    }
    async fn start(
        &self,
        _session: OwnedObjectPath,
        _parent: String,
        options: HashMap<String, OwnedValue>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> fdo::Result<OwnedObjectPath> {
        let (answer, token) = {
            let mut world = lock(&self.0);
            world.tokens += 1;
            let token = world.gives_tokens.then(|| format!("token{}", world.tokens));
            (world.answer, token)
        };
        let mut results = HashMap::from([("devices", Value::from(1u32))]);
        if let Some(token) = token {
            results.insert("restore_token", token.into());
        }
        respond(connection, &header, &options, answer, results).await
    }
    fn notify_keyboard_keysym(
        &self,
        _session: OwnedObjectPath,
        _options: HashMap<String, OwnedValue>,
        key: i32,
        state: u32,
    ) {
        lock(&self.0).keys.push((key, state == 1));
    }
}

struct GlobalShortcuts(Shared);
#[interface(name = "org.freedesktop.portal.GlobalShortcuts", crate = "zbus5")]
impl GlobalShortcuts {
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        2
    }
    async fn create_session(
        &self,
        options: HashMap<String, OwnedValue>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> fdo::Result<OwnedObjectPath> {
        let results = HashMap::from([("session_handle", SESSION.into())]);
        respond(connection, &header, &options, 0, results).await
    }
    async fn bind_shortcuts(
        &self,
        _session: OwnedObjectPath,
        shortcuts: Vec<(String, HashMap<String, OwnedValue>)>,
        _parent: String,
        options: HashMap<String, OwnedValue>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> fdo::Result<OwnedObjectPath> {
        let answer = {
            let mut world = lock(&self.0);
            let trigger = |about: &HashMap<String, OwnedValue>| {
                let trigger = about.get("preferred_trigger")?;
                Some(trigger.downcast_ref::<&str>().unwrap().to_owned())
            };
            world.shortcuts = shortcuts
                .iter()
                .map(|(id, about)| (id.clone(), trigger(about)))
                .collect();
            world.answer
        };
        // The user chose other keys in GNOME's question.
        let about = |keys: &'static str| {
            HashMap::from([
                ("description", Value::from("Words")),
                ("trigger_description", Value::from(keys)),
            ])
        };
        let given = vec![
            ("talk", about("Press <Super>j")),
            ("cancel", about("Press <Control>j")),
        ];
        let results = HashMap::from([("shortcuts", Value::from(given))]);
        respond(connection, &header, &options, answer, results).await
    }
    fn configure_shortcuts(
        &self,
        _session: OwnedObjectPath,
        _parent: String,
        _options: HashMap<String, OwnedValue>,
    ) {
        lock(&self.0).order.push("configure");
    }
}

struct Notifications;
#[interface(name = "org.freedesktop.Notifications", crate = "zbus5")]
impl Notifications {
    #[allow(clippy::too_many_arguments)]
    async fn notify(
        &self,
        _app: String,
        _replaces: u32,
        _icon: String,
        _title: String,
        _words: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        _time: i32,
        #[zbus(connection)] connection: &Connection,
    ) -> u32 {
        assert_eq!(hints["desktop-entry"].downcast_ref::<&str>(), Ok("yappr"));
        // Whoever sees it clicks at once, or closes it.
        let connection = connection.clone();
        let (member, retries) = (!actions.is_empty(), actions.first().cloned());
        let send = async move {
            Timer::after(Duration::from_millis(100)).await;
            let path = "/org/freedesktop/Notifications";
            let interface = "org.freedesktop.Notifications";
            let none = None::<&str>;
            if member {
                let body = (7u32, retries.unwrap());
                connection
                    .emit_signal(none, path, interface, "ActionInvoked", &body)
                    .await
            } else {
                let body = (7u32, 2u32);
                connection
                    .emit_signal(none, path, interface, "NotificationClosed", &body)
                    .await
            }
        };
        std::thread::spawn(move || block_on(send));
        7
    }
}

/// Everything together. The parts live as long as this does.
struct Pretended {
    world: Shared,
    environment: Environment,
    memory: Memory,
    desktop: Connection,
    _apps: Vec<Connection>,
    _temp: Temp,
    bus: PrivateBus,
}

fn path(path: &str) -> OwnedObjectPath {
    OwnedObjectPath::try_from(path).unwrap()
}

async fn app(address: &str, world: &Shared) -> zbus5::Result<Connection> {
    let connection = connection::Builder::address(address)?.build().await?;
    let me = connection.unique_name().unwrap().to_string();
    let part = |name, states: &[u32], children: &[&str], is_field| Accessible {
        world: world.clone(),
        name,
        states: states.to_vec(),
        children: children.iter().map(|p| (me.clone(), path(p))).collect(),
        is_field,
    };
    let server = connection.object_server();
    server.at(ROOT, part(None, &[], &[WINDOW], false)).await?;
    server.at(ROOT, Application(world.clone())).await?;
    let window = part(Some("window"), &[ACTIVE, SHOWING], &[FIELD], false);
    server.at(WINDOW, window).await?;
    let field = (me.clone(), path(FIELD));
    server.at(WINDOW, Collection(world.clone(), field)).await?;
    let field = part(Some("field"), &[EDITABLE, FOCUSED, SHOWING], &[], true);
    server.at(FIELD, field).await?;
    server.at(FIELD, Text(world.clone())).await?;
    server.at(FIELD, EditableText(world.clone())).await?;
    Ok(connection)
}

impl Pretended {
    fn start(change: impl FnOnce(&mut World)) -> Option<Self> {
        Self::with_apps(1, change)
    }

    fn with_apps(count: usize, change: impl FnOnce(&mut World)) -> Option<Self> {
        let bus = PrivateBus::start()?;
        let mut world = World {
            shown: true,
            text: "Hallo Welt".into(),
            cursor: 6,
            toolkit: "GTK",
            app: "editor",
            gives_tokens: true,
            ..World::default()
        };
        change(&mut world);
        let world = Arc::new(Mutex::new(world));
        let start = async {
            let mut apps = Vec::new();
            for _ in 0..count {
                apps.push(app(&bus.address, &world).await?);
            }
            let all = apps
                .iter()
                .map(|c| (c.unique_name().unwrap().to_string(), path(ROOT)))
                .collect();
            let registry = Accessible {
                world: world.clone(),
                name: Some("main"),
                states: Vec::new(),
                children: all,
                is_field: false,
            };
            let portal = "/org/freedesktop/portal/desktop";
            let desktop = connection::Builder::address(bus.address.as_str())?
                .serve_at("/org/a11y/bus", Status(world.clone()))?
                .serve_at("/org/a11y/bus", AccessibilityBus(bus.address.clone()))?
                .serve_at(ROOT, registry)?
                .serve_at(portal, Registry(world.clone()))?
                .serve_at(portal, RemoteDesktop(world.clone()))?
                .serve_at(portal, GlobalShortcuts(world.clone()))?
                .serve_at(SESSION, Session(world.clone()))?
                .serve_at("/org/freedesktop/Notifications", Notifications)?
                .name("org.a11y.Bus")?
                .name("org.a11y.atspi.Registry")?
                .name("org.freedesktop.portal.Desktop")?
                .name("org.freedesktop.Notifications")?
                .build()
                .await?;
            zbus5::Result::Ok((apps, desktop))
        };
        let (apps, desktop) = block_on(start).expect("the pretended GNOME starts");
        let temp = Temp::new();
        Some(Self {
            environment: vec![
                ("XDG_CURRENT_DESKTOP".into(), "GNOME".into()),
                ("DBUS_SESSION_BUS_ADDRESS".into(), bus.address.clone()),
            ],
            memory: Memory::new(&temp.paths()),
            world,
            desktop,
            _apps: apps,
            _temp: temp,
            bus,
        })
    }

    /// What became of the text, and what is on the clipboard.
    fn insert(&self, gnome: &mut Gnome, text: &str, how: Insert) -> (Outcome, Option<String>) {
        let clipboard = RefCell::new(None);
        let outcome = gnome.insert(&self.environment, text, &way(how), &|text| {
            *clipboard.borrow_mut() = Some(text.to_owned());
            Ok(())
        });
        (outcome, clipboard.into_inner())
    }

    fn once(&self, text: &str) -> (Outcome, Option<String>) {
        self.insert(&mut Gnome::new(self.memory.clone()), text, Insert::Type)
    }

    /// Texts that were inserted, and keys that moved. Takes the lock once:
    /// two calls of `world` in one statement would wait for each other.
    fn reached(&self) -> (u32, usize) {
        let world = self.world();
        (world.inserts, world.keys.len())
    }

    fn world(&self) -> MutexGuard<'_, World> {
        lock(&self.world)
    }
}

const CONTROL: i32 = 0xffe3;
const SHIFT: i32 = 0xffe1;
const V: i32 = 0x76;
const INSERT: i32 = 0xff63;
const PASTE: [(i32, bool); 4] = [(CONTROL, true), (V, true), (V, false), (CONTROL, false)];

fn copied(text: &str) -> Option<String> {
    Some(text.to_owned())
}

#[test]
fn text_goes_in_at_the_cursor() {
    limited(|| {
        for toolkit in ["GTK", "Qt"] {
            for has_collection in [true, false] {
                let Some(gnome) = Pretended::start(|w| {
                    w.toolkit = toolkit;
                    w.has_collection = has_collection;
                }) else {
                    return;
                };
                assert_eq!(gnome.once("schöne 👻 "), (Outcome::Inserted, None));
                if toolkit == "GTK" {
                    // The next one follows it, although GTK left the cursor.
                    assert_eq!(gnome.once("neue "), (Outcome::Inserted, None));
                    assert_eq!(gnome.world().text, "Hallo schöne 👻 neue Welt");
                } else {
                    assert_eq!(gnome.world().text, "Hallo schöne 👻 Welt");
                }
                let world = gnome.world();
                assert_eq!(world.order.contains(&"collection"), has_collection);
                assert!(world.keys.is_empty() && world.questions == 0);
            }
        }
    });
}

#[test]
fn a_lost_answer_never_leads_to_a_second_insert() {
    limited(|| {
        for manner in [
            Manner::AnswersLate,
            Manner::FailsInItsOwnWords,
            Manner::SaysYesAndDoesNothing,
        ] {
            let Some(gnome) = Pretended::start(|w| w.manner = manner) else {
                return;
            };
            assert_eq!(
                gnome.once("neue "),
                (Outcome::Copied, copied("neue ")),
                "{manner:?}"
            );
            let world = gnome.world();
            let arrived = manner != Manner::SaysYesAndDoesNothing;
            assert_eq!(world.inserts, u32::from(arrived));
            assert_eq!(world.text.matches("neue").count(), usize::from(arrived));
            assert!(world.keys.is_empty(), "nothing is pasted as well");
            assert_eq!(world.sessions, 0);
        }
    });
}

#[test]
fn apps_that_cannot_insert_get_a_paste() {
    limited(|| {
        let Some(gnome) = Pretended::start(|w| w.manner = Manner::CannotInsert) else {
            return;
        };
        assert_eq!(gnome.once("neue "), (Outcome::Inserted, copied("neue ")));
        {
            let mut world = gnome.world();
            assert_eq!(world.keys, PASTE);
            assert_eq!((world.questions, world.sessions, world.closed), (1, 1, 1));
            world.keys.clear();
        }
        // GNOME is asked once. The token works for the next time, and so on.
        for _ in 0..2 {
            assert_eq!(gnome.once("neue ").0, Outcome::Inserted);
        }
        let world = gnome.world();
        assert_eq!((world.questions, world.sessions, world.closed), (1, 3, 3));
        assert_eq!(world.inserts, 0);
        assert_eq!(world.text, "Hallo Welt");
    });
}

#[test]
fn a_selection_is_left_to_the_keyboard() {
    limited(|| {
        let Some(gnome) = Pretended::start(|w| w.selection = Some((0, 5))) else {
            return;
        };
        assert_eq!(gnome.once("neue ").0, Outcome::Inserted);
        assert_eq!(gnome.reached(), (0, 4));
    });
}

#[test]
fn chosen_keys_are_pressed_everywhere() {
    limited(|| {
        const TERMINAL: u32 = 60;
        let anywhere: fn(&mut World) = |_| {};
        for change in [anywhere, |w| w.role = TERMINAL] {
            for (how, keys) in [
                (Insert::CtrlV, &[CONTROL, V][..]),
                (Insert::CtrlShiftV, &[CONTROL, SHIFT, V]),
                (Insert::ShiftInsert, &[SHIFT, INSERT]),
            ] {
                let Some(gnome) = Pretended::start(change) else {
                    return;
                };
                let mut inserter = Gnome::new(gnome.memory.clone());
                assert_eq!(gnome.insert(&mut inserter, "ls", how).0, Outcome::Inserted);
                let world = gnome.world();
                let down: Vec<i32> = world.keys.iter().filter(|k| k.1).map(|k| k.0).collect();
                assert_eq!(down, keys, "{how:?}");
                assert_eq!(world.keys.len(), 2 * keys.len(), "all of them are let go");
            }
        }
    });
}

#[test]
fn a_terminal_gets_a_line_break_as_a_space() {
    limited(|| {
        const TERMINAL: u32 = 60;
        for how in [Insert::Type, Insert::Paste, Insert::CtrlV] {
            let Some(gnome) = Pretended::start(|w| w.role = TERMINAL) else {
                return;
            };
            let mut inserter = Gnome::new(gnome.memory.clone());
            let (outcome, clipboard) = gnome.insert(&mut inserter, "ls\nrm", how);
            assert_eq!(outcome, Outcome::Inserted);
            assert_eq!(clipboard, copied("ls rm"), "{how:?}");
        }
        let Some(gnome) = Pretended::start(|_| {}) else {
            return;
        };
        let mut inserter = Gnome::new(gnome.memory.clone());
        let (outcome, clipboard) = gnome.insert(&mut inserter, "a\nb", Insert::Paste);
        assert_eq!(outcome, Outcome::Inserted);
        assert_eq!(clipboard, copied("a\nb"));
    });
}

#[test]
fn terminals_paste_with_shift() {
    limited(|| {
        const TERMINAL: u32 = 60;
        let role: fn(&mut World) = |w| w.role = TERMINAL;
        let name: fn(&mut World) = |w| w.app = "com.mitchellh.ghostty";
        for change in [role, name] {
            for how in [Insert::Type, Insert::Paste] {
                let Some(gnome) = Pretended::start(change) else {
                    return;
                };
                let mut inserter = Gnome::new(gnome.memory.clone());
                assert_eq!(gnome.insert(&mut inserter, "ls", how).0, Outcome::Inserted);
                let world = gnome.world();
                let down: Vec<i32> = world.keys.iter().filter(|k| k.1).map(|k| k.0).collect();
                assert_eq!(down, [CONTROL, SHIFT, V]);
                assert_eq!(world.keys.len(), 6, "all of them are let go");
                assert_eq!(world.inserts, 0);
            }
        }
    });
}

#[test]
fn hidden_text_fields_are_not_touched() {
    limited(|| {
        let Some(gnome) = Pretended::start(|w| w.shown = false) else {
            return;
        };
        assert_eq!(gnome.once("neue ").0, Outcome::Inserted);
        assert_eq!(gnome.reached(), (0, 4));
    });
}

#[test]
fn two_fields_with_the_keyboard_are_one_too_many() {
    limited(|| {
        let Some(gnome) = Pretended::with_apps(2, |_| {}) else {
            return;
        };
        assert_eq!(gnome.once("neue ").0, Outcome::Inserted);
        assert_eq!(gnome.reached(), (0, 4));
    });
}

#[test]
fn a_no_is_respected_until_the_user_asks() {
    limited(|| {
        let Some(gnome) = Pretended::start(|w| {
            w.shown = false;
            w.answer = 1;
        }) else {
            return;
        };
        for _ in 0..2 {
            assert_eq!(gnome.once("neue "), (Outcome::Copied, copied("neue ")));
        }
        assert_eq!(gnome.world().questions, 1, "only the first time");
        let look = || super::look(&gnome.environment, &gnome.memory);
        let looked = |typing| News::Looked {
            fields: Some(false),
            typing,
        };
        assert_eq!(look(), looked(Typing::Refused));

        gnome.world().answer = 0;
        let asked = super::ask_for_keyboard(&gnome.environment, &gnome.memory);
        assert_eq!(asked, looked(Typing::Allowed));
        assert_eq!(gnome.once("neue ").0, Outcome::Inserted);
        assert_eq!(gnome.world().questions, 2);
    });
}

#[test]
fn a_permission_for_once_lasts_while_yappr_runs() {
    limited(|| {
        let Some(gnome) = Pretended::start(|w| {
            w.shown = false;
            w.gives_tokens = false;
        }) else {
            return;
        };
        let mut inserter = Gnome::new(gnome.memory.clone());
        for _ in 0..3 {
            let outcome = gnome.insert(&mut inserter, "neue ", Insert::Type).0;
            assert_eq!(outcome, Outcome::Inserted);
        }
        let world = gnome.world();
        assert_eq!((world.questions, world.sessions, world.closed), (1, 1, 0));
        assert_eq!(world.keys.len(), 12);
    });
}

#[test]
fn without_any_service_the_text_is_on_the_clipboard() {
    limited(|| {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let temp = Temp::new();
        let empty = vec![("DBUS_SESSION_BUS_ADDRESS".to_owned(), bus.address.clone())];
        let gone = vec![("XDG_RUNTIME_DIR".to_owned(), "/nonexistent".to_owned())];
        for environment in [empty, gone, Vec::new()] {
            let clipboard = RefCell::new(None);
            let mut gnome = Gnome::new(Memory::new(&temp.paths()));
            let outcome = gnome.insert(&environment, "hi", &way(Insert::Type), &|text| {
                *clipboard.borrow_mut() = Some(text.to_owned());
                Ok(())
            });
            assert_eq!(outcome, Outcome::Copied);
            assert_eq!(clipboard.into_inner(), copied("hi"));
        }
    });
}

/// How texts are inserted while someone can say "new line".
fn way(insert: Insert) -> Way {
    Way {
        insert,
        tool: Default::default(),
        script: None,
        guards_lines: true,
    }
}

/// Starts listening, and gives back what it reports and a way to end it.
fn listen(gnome: &Pretended, ask: bool) -> (Receiver<News>, UnboundedSender<Order>) {
    let (tell, news) = channel();
    let (tx, orders) = unbounded_channel();
    let (environment, memory) = (gnome.environment.clone(), gnome.memory.clone());
    std::thread::spawn(move || {
        let wanted = Wanted {
            talk: "F8",
            cancel: "SUPER + Escape",
        };
        shortcut::listen(&environment, &memory, wanted, ask, orders, &|n| {
            let _ = tell.send(n);
        });
    });
    (news, tx)
}

fn next(news: &Receiver<News>) -> News {
    news.recv_timeout(Duration::from_secs(10)).expect("news")
}

fn send(gnome: &Pretended, member: &str, id: &str) {
    let body = (
        ObjectPath::try_from(SESSION).unwrap(),
        id,
        1u64,
        HashMap::<&str, Value<'_>>::new(),
    );
    block_on(gnome.desktop.emit_signal(
        None::<&str>,
        "/org/freedesktop/portal/desktop",
        shortcut::INTERFACE,
        member,
        &body,
    ))
    .unwrap();
}

#[test]
fn holding_the_key_is_heard() {
    limited(|| {
        let Some(gnome) = Pretended::start(|_| {}) else {
            return;
        };
        // Nobody is asked before they want it.
        let (news, _orders) = listen(&gnome, false);
        assert_eq!(next(&news), News::Shortcut(Shortcut::Off));
        assert!(gnome.world().shortcuts.is_empty());

        let on = News::Shortcut(Shortcut::On {
            key: Some("SUPER + j".into()),
            cancel: Some("CTRL + j".into()),
            can_change: true,
        });
        let (news, orders) = listen(&gnome, true);
        assert_eq!(next(&news), News::Shortcut(Shortcut::Asking));
        assert_eq!(next(&news), on);
        let wanted = [("talk", "F8"), ("cancel", "LOGO+Escape")];
        let wanted = wanted.map(|(id, key)| (id.to_owned(), Some(key.to_owned())));
        assert_eq!(gnome.world().shortcuts, wanted);

        let pressed = |key, down| News::Key(Pressed { key, down });
        send(&gnome, "Activated", "talk");
        send(&gnome, "Activated", "talk");
        send(&gnome, "Deactivated", "talk");
        send(&gnome, "Activated", "cancel");
        assert_eq!(next(&news), pressed(Key::Talk, true));
        assert_eq!(next(&news), pressed(Key::Talk, false));
        assert_eq!(next(&news), pressed(Key::Cancel, true));

        orders.send(Order::Change).unwrap();
        drop(orders);
        // Ends by itself, and lets go of the key.
        assert!(news.recv_timeout(Duration::from_secs(10)).is_err());
        assert!(gnome.world().order.contains(&"configure"));
        assert_eq!(gnome.world().closed, 1);

        // From now on GNOME gives it without a question.
        let (news, _orders) = listen(&gnome, false);
        assert_eq!(next(&news), on);
    });
}

#[test]
fn a_refused_key_is_not_asked_for_again() {
    limited(|| {
        let Some(gnome) = Pretended::start(|w| w.answer = 2) else {
            return;
        };
        let (news, _orders) = listen(&gnome, true);
        assert_eq!(next(&news), News::Shortcut(Shortcut::Asking));
        assert_eq!(next(&news), News::Shortcut(Shortcut::Refused));
        let (news, _orders) = listen(&gnome, false);
        assert_eq!(next(&news), News::Shortcut(Shortcut::Off));
    });
}

#[test]
fn an_older_gnome_has_no_portal_for_keys() {
    limited(|| {
        let Some(gnome) = Pretended::start(|_| {}) else {
            return;
        };
        let server = gnome.desktop.object_server();
        let removed =
            block_on(server.remove::<GlobalShortcuts, _>("/org/freedesktop/portal/desktop"));
        removed.unwrap();
        for ask in [true, false] {
            let (news, _orders) = listen(&gnome, ask);
            let last = news.iter().last();
            assert_eq!(last, Some(News::Shortcut(Shortcut::Missing)));
        }
    });
}

#[test]
fn a_notification_can_be_clicked() {
    limited(|| {
        let Some(gnome) = Pretended::start(|_| {}) else {
            return;
        };
        assert!(notify::show(&gnome.environment, "Desktop is off", "", true));
        assert!(!notify::show(
            &gnome.environment,
            "Copied instead",
            "",
            false
        ));
    });
}

#[test]
fn a_frozen_app_or_bus_does_not_hold_up_a_dictation() {
    limited(|| {
        let Some(gnome) = Pretended::start(|w| w.manner = Manner::Hangs) else {
            return;
        };
        let started = Instant::now();
        assert_eq!(gnome.once("neue ").0, Outcome::Inserted, "pasted instead");
        assert_eq!(gnome.reached(), (0, 4));
        assert!(started.elapsed() < Duration::from_secs(8));

        gnome.bus.freeze(true);
        let started = Instant::now();
        let result = gnome.once("neue ");
        let took = started.elapsed();
        gnome.bus.freeze(false);
        assert_eq!(result, (Outcome::Copied, copied("neue ")));
        assert!(took < Duration::from_secs(8), "{took:?}");
    });
}

#[test]
fn sending_to_a_frozen_bus_ends_as_well() {
    limited(|| {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let answer = Duration::from_millis(300);
        let ours = block_on(Bus::at(&bus.address, answer)).unwrap();
        bus.freeze(true);
        // More than fits into the socket, so it can't even be sent.
        let long = "x".repeat(20_000_000);
        let to = Object::new("org.freedesktop.DBus", "/org/freedesktop/DBus");
        let call = |text: &str| -> zbus5::Result<()> {
            block_on(ours.call(&to, "org.freedesktop.DBus", "Nonsense", &(text,)))
        };
        let started = Instant::now();
        let error = call(&long).unwrap_err();
        assert!(!bus::did_nothing(&error), "nobody knows how far it got");
        assert!(started.elapsed() < Duration::from_secs(5));
        bus.freeze(false);
        // The rest of it is missing, so nothing may follow.
        assert!(call("short").is_err());
    });
}
