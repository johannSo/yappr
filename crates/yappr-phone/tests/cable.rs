//! A phone and a computer with a cable between them that can be pulled at the
//! worst moment. Whatever happens, no text is typed twice and none is lost.

mod common;

use common::{Computer, Events, end, folder, listening, until};
use std::{
    fs,
    net::{Shutdown, TcpListener, TcpStream},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use yappr_link::protocol::Typing;
use yappr_phone::{Cant, Ended, Event, Phone, Place, State, To};

const WORDS: &str = "Hello there";

struct Cable {
    port: u16,
    cut: Arc<AtomicBool>,
    ends: Arc<Mutex<Vec<TcpStream>>>,
}

impl Cable {
    fn new(to: u16) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (cut, ends) = (Arc::new(AtomicBool::new(false)), Arc::default());
        let (is_cut, all): (_, Arc<Mutex<Vec<TcpStream>>>) = (cut.clone(), Arc::clone(&ends));
        std::thread::spawn(move || {
            for a in listener.incoming().flatten() {
                if is_cut.load(Ordering::SeqCst) {
                    continue;
                }
                let b = TcpStream::connect(("127.0.0.1", to)).unwrap();
                for (from, into) in [(&a, &b), (&b, &a)] {
                    let (mut from, mut into) =
                        (from.try_clone().unwrap(), into.try_clone().unwrap());
                    std::thread::spawn(move || {
                        let _ = std::io::copy(&mut from, &mut into);
                        let _ = into.shutdown(Shutdown::Both);
                    });
                }
                all.lock().unwrap().extend([a, b]);
            }
        });
        Self { port, cut, ends }
    }

    fn pull(&self) {
        self.cut.store(true, Ordering::SeqCst);
        for end in self.ends.lock().unwrap().drain(..) {
            let _ = end.shutdown(Shutdown::Both);
        }
    }

    fn plug_in(&self) {
        self.cut.store(false, Ordering::SeqCst);
    }
}

struct Room {
    dir: PathBuf,
    computer: Computer,
    cable: Cable,
    phone: Phone,
    events: Events,
}

impl Room {
    fn new(transcribing: u64, typing: u64) -> Self {
        let dir = folder();
        let computer = Computer::new(&dir, "desktop", WORDS, transcribing, typing);
        let cable = Cable::new(computer.port());
        let (phone, events) = listening(&dir);
        phone.pair(&computer.code(cable.port)).unwrap();
        // Only through the cable, and not past it.
        let file = dir.join("phone/servers.json");
        let mut paired: serde_json::Value =
            serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        paired[0]["addresses"] = serde_json::json!([format!("127.0.0.1:{}", cable.port)]);
        drop(phone);
        drop(events);
        fs::write(&file, paired.to_string()).unwrap();
        computer.let_phone_type();
        let (phone, events) = listening(&dir);
        phone.enter(Place::App);
        let room = Self {
            dir,
            computer,
            cable,
            phone,
            events,
        };
        until("connection", || {
            let now = room.phone.snapshot();
            (now.chosen()?.typing == Typing::Allowed).then_some(())
        });
        room
    }

    fn typed(&self) -> usize {
        self.computer.typed().len()
    }

    /// Speaks for a third of a second and pulls the cable after `pull`
    /// milliseconds, counted from the first word.
    fn dictate(&self, to: To, pull: u64) -> u64 {
        let id = self.phone.start(Place::App, to, false).unwrap();
        let started = Instant::now();
        let mut pulled = false;
        let mut check = || {
            if !pulled && started.elapsed() >= Duration::from_millis(pull) {
                pulled = true;
                self.cable.pull();
            }
        };
        // Always the same amount of sound. Counted by the clock, a busy machine
        // would get less into it, and too little is taken for a tap.
        for n in 1..=17 {
            // 20 milliseconds of a loud tone.
            let frame: Vec<u8> = (0..320)
                .flat_map(|n| (((n as f32 * 0.2).sin() * 8000.) as i16).to_le_bytes())
                .collect();
            self.phone.audio(id, &frame);
            check();
            let next = started + Duration::from_millis(20 * n);
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        self.phone.stop(id);
        while started.elapsed() < Duration::from_millis(pull) {
            std::thread::sleep(Duration::from_millis(1));
        }
        check();
        id
    }

    /// Speaks for a second, with the cable plugged in.
    fn speak(&self) -> u64 {
        let id = self.phone.start(Place::App, To::Phone, false).unwrap();
        self.phone.audio(id, &[9; 32_000]);
        self.phone.stop(id);
        id
    }

    fn end(&self, id: u64) -> Event {
        end(&self.events, id)
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// The phone knows the text or still has the recording.
fn nothing_is_lost(room: &Room, id: u64) {
    let entry = room.phone.history().into_iter().find(|e| e.id == id);
    let entry = entry.expect("an entry");
    let recording = room.dir.join(format!("phone/recordings/{id}.pcm"));
    match entry.text {
        Some(text) => assert_eq!(text, WORDS),
        None => assert!(entry.problem.is_some() && recording.exists()),
    }
}

#[test]
fn a_pulled_cable_never_types_twice_or_loses_anything() {
    // During the recording, the transcription, the typing, and after it.
    let moments = [50, 200, 330, 360, 420, 480, 520, 560, 620, 700, 900];
    std::thread::scope(|scope| {
        for pull in moments {
            scope.spawn(move || {
                let room = Room::new(120, 200);
                let id = room.dictate(To::Computer, pull);
                std::thread::sleep(Duration::from_millis(100));
                room.cable.plug_in();
                let Event::There { how, text, .. } = room.end(id) else {
                    // It was given up before there was a text.
                    assert_eq!(room.typed(), 0, "after {pull} ms");
                    return nothing_is_lost(&room, id);
                };
                std::thread::sleep(Duration::from_millis(500));
                let typed = room.typed();
                assert!(typed <= 1, "typed {typed} times after {pull} ms");
                match how {
                    Ended::Typed => assert_eq!((typed, text), (1, None)),
                    Ended::NotSent => {
                        assert_eq!((typed, text.as_deref()), (0, Some(WORDS)));
                    }
                    Ended::Unknown => assert_eq!(text.as_deref(), Some(WORDS)),
                    other => panic!("{other:?} after {pull} ms"),
                }
                nothing_is_lost(&room, id);
            });
        }
    });
}

#[test]
fn an_app_that_is_closed_while_recording_finds_the_recording_again() {
    let room = Room::new(50, 0);
    let id = room.phone.start(Place::Keyboard, To::Phone, false).unwrap();
    room.phone.audio(id, &[1; 32_000]);
    // As if Android had ended it: nothing is told to stop.
    let (again, events) = listening(&room.dir);
    let entry = again.history().remove(0);
    assert_eq!((entry.id, entry.busy, entry.text), (id, false, None));
    assert_eq!(entry.problem.as_deref(), Some("Yappr was closed too early"));
    again.enter(Place::App);
    until("connection", || {
        (again.snapshot().chosen()?.link == State::Connected).then_some(())
    });
    again.again(id).unwrap();
    until("text", || again.history().remove(0).text);
    assert!(
        !events
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, Event::Text { .. })),
        "by now the cursor is somewhere else"
    );
}

/// As if the storage was full: files can be opened, but not replaced.
fn fill(room: &Room, full: bool) {
    let mode = if full { 0o500 } else { 0o700 };
    let dir = room.dir.join("phone");
    fs::set_permissions(dir, fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn a_recording_that_cant_begin_leaves_nothing_behind() {
    let room = Room::new(20, 0);
    fill(&room, true);
    let result = room.phone.start(Place::App, To::Phone, false);
    fill(&room, false);
    assert_eq!(result, Err(Cant::Storage));
    assert_eq!(room.phone.history(), [], "nobody would ever finish it");
    let files = fs::read_dir(room.dir.join("phone/recordings")).unwrap();
    assert_eq!(files.count(), 0);
    // It works again as soon as there is room.
    let id = room.speak();
    assert!(matches!(room.end(id), Event::Text { .. }));
}

/// The storage was full for a moment, so only the beginning is in the file.
#[test]
fn a_recording_with_a_gap_in_its_file_is_saved_whole() {
    let room = Room::new(20, 0);
    room.computer.confuse();
    let id = room.phone.start(Place::App, To::Phone, false).unwrap();
    room.phone.audio(id, &[9; 16_000]);
    let file = room.dir.join(format!("phone/recordings/{id}.pcm"));
    fs::remove_file(&file).unwrap();
    room.phone.audio(id, &[9; 16_000]);
    room.phone.stop(id);
    assert!(matches!(room.end(id), Event::Failed { .. }));
    assert!(fs::read(&file).is_ok_and(|saved| saved == [9; 32_000]));
}

#[test]
fn an_answer_that_nobody_understands_is_a_failure_and_not_the_end() {
    let room = Room::new(20, 0);
    room.computer.confuse();
    let id = room.speak();
    assert!(matches!(room.end(id), Event::Failed { .. }));
    let entry = room.phone.history().remove(0);
    assert!(!entry.busy && entry.problem.is_some());
}

#[test]
fn short_silent_cancelled_and_private_ones_leave_nothing() {
    let room = Room::new(20, 0);
    let recordings = || {
        fs::read_dir(room.dir.join("phone/recordings"))
            .unwrap()
            .count()
    };
    let start = |private| room.phone.start(Place::Bubble, To::Phone, private).unwrap();
    // A tap.
    let id = start(false);
    room.phone.audio(id, &[9; 3_200]);
    room.phone.stop(id);
    assert!(matches!(room.end(id), Event::Nothing { short: true, .. }));
    // Silence.
    let id = start(false);
    room.phone.audio(id, &[0; 32_000]);
    room.phone.stop(id);
    assert!(matches!(room.end(id), Event::Nothing { short: false, .. }));
    // Cancelled while speaking. Another one can start at once.
    let id = start(false);
    assert!(room.phone.start(Place::App, To::Phone, false).is_err());
    room.phone.audio(id, &[9; 32_000]);
    room.phone.cancel(id);
    // Into a private field: only until it's typed.
    let id = start(true);
    room.phone.audio(id, &[9; 32_000]);
    room.phone.stop(id);
    assert!(matches!(room.end(id), Event::Text { .. }));
    assert_eq!(room.phone.history().len(), 1);
    room.phone.typed(id);
    assert_eq!((room.phone.history().len(), recordings()), (0, 0));
}

#[test]
fn speaking_again_right_after_throwing_one_away_works() {
    let room = Room::new(0, 0);
    let mut before = 0;
    for _ in 0..60 {
        let id = room.phone.start(Place::App, To::Phone, false).unwrap();
        assert!(id > before, "every recording has a number of its own");
        before = id;
        room.phone.audio(id, &[9; 32_000]);
        room.phone.cancel(id);
    }
    let id = room.phone.start(Place::App, To::Phone, false).unwrap();
    assert!(id > before);
    room.phone.audio(id, &[9; 32_000]);
    room.phone.stop(id);
    assert!(matches!(room.end(id), Event::Text { .. }));
}

#[test]
fn a_history_that_is_off_only_keeps_what_failed() {
    let room = Room::new(20, 0);
    room.phone.change_settings(|s| s.keep_history = false);
    let id = room.dictate(To::Computer, 341);
    let _ = room.end(id);
    room.cable.plug_in();
    // Pulled right after speaking: it may have failed or not.
    match room.end(id) {
        Event::There {
            how: Ended::Typed, ..
        } => assert!(room.phone.history().is_empty()),
        _ => nothing_is_lost(&room, id),
    }
}
