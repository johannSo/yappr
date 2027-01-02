//! The tray icon, as a bar sees it. The bar here is a pretended one, on a bus
//! of its own. Without `dbus-run-session` there is nothing to do.

use std::{
    collections::HashMap,
    path::Path,
    process::Command,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use yappr_core::{
    app::{App, Do, Parts},
    catalog::catalog,
    clean_up,
    handy::Places,
    insert::{Inserter, Outcome, Way},
    ipc::{self, Command as Key, Listener},
    media,
    net::{identity::about_this_computer, reach::Reach},
    paths::Paths,
    recorder::FileMicrophone,
    subprocess,
    worker::fake::{Fixed, always},
};
use zbus::{Connection, Message, OwnedVariant, block_on};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";

/// Without any folder of services, so that nothing real is started.
const BUS: &str = r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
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

struct Nowhere;

impl Inserter for Nowhere {
    fn insert(&mut self, _: &str, _: &Way) -> Outcome {
        Outcome::Inserted
    }
}

#[derive(Default, Clone)]
struct Icons(Arc<Mutex<Vec<String>>>);

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Icons {
    fn register_status_notifier_item(&self, service: String) {
        self.0.lock().unwrap().push(service);
    }
}

struct Bar {
    icons: Icons,
    connection: Connection,
}

impl Bar {
    fn start(address: &str) -> Self {
        let icons = Icons::default();
        let builder = zbus::connection::Builder::address(address)
            .serve_at("/StatusNotifierWatcher", icons.clone())
            .name(WATCHER);
        let connection = block_on(builder.build()).unwrap();
        Self { icons, connection }
    }

    #[track_caller]
    fn icon(&self) -> String {
        until("an icon", || self.icons.0.lock().unwrap().first().cloned())
    }

    fn call(
        &self,
        interface: &str,
        method: &str,
        body: &(impl serde::Serialize + zbus::DynamicType),
    ) -> Message {
        let path = "/StatusNotifierItem";
        let to = self.icon();
        let call =
            self.connection
                .call_method(Some(to.as_str()), path, Some(interface), method, body);
        block_on(call).unwrap()
    }

    /// What it says, and the colour halfway down the left edge, which is the
    /// tile. Both from one answer, as they can change at any time.
    fn look(&self) -> (String, [u8; 4]) {
        type Pictures = Vec<(i32, i32, Vec<u8>)>;
        let answer = self.call("org.freedesktop.DBus.Properties", "GetAll", &ITEM);
        let mut all: HashMap<String, OwnedVariant> = answer.body().deserialize().unwrap();
        let tip = all.remove("ToolTip").unwrap();
        let (_, _, _, words): (String, Pictures, String, String) = tip.try_into().unwrap();
        let pictures: Pictures = all.remove("IconPixmap").unwrap().try_into().unwrap();
        for (width, height, pixels) in &pictures {
            assert_eq!(pixels.len() as i32, width * height * 4);
            assert_eq!(pixels[0], 0, "the corner is clear");
        }
        let (width, _, pixels) = pictures.iter().find(|p| p.0 == 64).unwrap();
        let at = (32 * width + 1) as usize * 4;
        (words, pixels[at..at + 4].try_into().unwrap())
    }

    #[track_caller]
    fn until_shown(&self, words: &str, colour: [u8; 4]) {
        until(words, || {
            let (now, its_colour) = self.look();
            if now != words {
                return None;
            }
            assert_eq!(its_colour, colour, "{words}");
            Some(())
        });
    }
}

/// Something in the place of an installed model. Without one, every
/// transcription fails at once.
fn pretend_a_model(paths: &Paths) {
    let model = "whisper-tiny.en";
    let file = catalog().get(model).unwrap().file();
    std::fs::create_dir_all(paths.models()).unwrap();
    let there = std::fs::File::create(paths.models().join(&file.filename)).unwrap();
    there.set_len(file.size).unwrap();
    std::fs::create_dir_all(paths.settings().parent().unwrap()).unwrap();
    let settings = format!("setup_done = true\nlanguages = [\"en\"]\nmodel = \"{model}\"\n");
    std::fs::write(paths.settings(), settings).unwrap();
}

#[track_caller]
fn until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(started.elapsed().as_secs() < 10, "waited for: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

const BLUE: [u8; 4] = [0xFF, 0xA0, 0xC9, 0xFF];
const GREEN: [u8; 4] = [0xFF, 0x74, 0xDD, 0xA2];
const BLACK: [u8; 4] = [0xFF, 0x12, 0x11, 0x16];

#[test]
fn the_icon_is_an_ear_then_a_brain_then_the_logo_again() {
    // Runs itself again, away from the real desktop and the real home.
    const FOLDER: &str = "YAPPR_TEST_TRAY_FOLDER";
    let Some(folder) = std::env::var_os(FOLDER) else {
        if !subprocess::is_installed("dbus-run-session") || !subprocess::is_installed("dbus-daemon")
        {
            eprintln!("skipped: dbus-run-session isn't installed");
            return;
        }
        let folder = std::env::temp_dir().join(format!("yappr-tray-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let settings = folder.join("bus.conf");
        std::fs::write(&settings, BUS).unwrap();
        let mut command = Command::new("dbus-run-session");
        command
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", &folder)
            .env(FOLDER, &folder)
            .arg("--config-file")
            .arg(settings)
            .arg("--")
            .arg(std::env::current_exe().unwrap());
        let output = subprocess::run(command, None, Duration::from_secs(60)).unwrap();
        let _ = std::fs::remove_dir_all(&folder);
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{said}\n{}", output.complaint());
        return;
    };
    let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap();
    let speech = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/speech/jfk.wav");
    let paths = Paths::under(Path::new(&folder));
    pretend_a_model(&paths);
    let app = App::start(Parts {
        about: about_this_computer(),
        paths: paths.clone(),
        microphone: Box::new(FileMicrophone::new(speech.into())),
        inserter: Box::new(Nowhere),
        players: Box::new(media::Bus::default()),
        engine: Some(always(Fixed::new("Words.", Duration::from_secs(2)))),
        clean_up: Box::new(clean_up::Helper::new("no-helper".into())),
        model_host: "http://127.0.0.1:9".into(),
        updater: None,
        handy: Places::from_env(),
        reach: Reach::default(),
    })
    .unwrap();
    let listener = Listener::bind(&paths).unwrap().unwrap();
    let commands = app.clone();
    std::thread::spawn(move || listener.serve(|c, a| commands.command(c, a)));
    let press = |key: Key| ipc::send(&paths, &key, |_| {}).unwrap();

    // The bar starts after Yappr, as it may when someone logs in.
    app.act(Do::Desktop(vec![(
        "DBUS_SESSION_BUS_ADDRESS".into(),
        address.clone(),
    )]));
    std::thread::sleep(Duration::from_millis(200));
    let bar = Bar::start(&address);
    bar.until_shown("Ready", BLUE);

    press(Key::Start);
    bar.until_shown("Recording", GREEN);
    std::thread::sleep(Duration::from_millis(600));
    press(Key::Stop);
    bar.until_shown("Transcribing", BLACK);
    // What the user does now counts more than what is still going on.
    press(Key::Start);
    bar.until_shown("Recording", GREEN);
    press(Key::Cancel);
    bar.until_shown("Ready", BLUE);

    // The bar was restarted and doesn't know the icon any more.
    block_on(bar.connection.close()).unwrap();
    press(Key::Start);
    let bar = Bar::start(&address);
    bar.until_shown("Recording", GREEN);
    press(Key::Cancel);

    let shown = app.view().show;
    bar.call(ITEM, "Activate", &(0, 0));
    until("the window", || {
        (app.view().show == shown + 1).then_some(())
    });
    app.act(Do::Quit);
}
