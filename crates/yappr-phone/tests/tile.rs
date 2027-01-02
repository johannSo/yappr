//! The tile in Quick Settings: what a tap does, and that a note goes into the
//! history and nowhere else.

mod common;

use common::{Computer, Events, end, folder, listening, until};
use std::{fs, path::PathBuf, time::Duration};
use yappr_link::protocol::Typing;
use yappr_phone::{
    Event, Phone, Place, State, To,
    tile::{Held, Tap},
};

const WORDS: &str = "Buy milk";
const READY: Held = Held {
    locked: false,
    microphone: true,
    notifications: true,
};
const LOCKED: Held = Held {
    locked: true,
    ..READY
};

struct Room {
    dir: PathBuf,
    computer: Computer,
    phone: Phone,
    events: Events,
}

impl Room {
    fn new() -> Self {
        let dir = folder();
        let computer = Computer::new(&dir, "desktop", WORDS, 0, 0);
        let (phone, events) = listening(&dir);
        Self {
            dir,
            computer,
            phone,
            events,
        }
    }

    /// The computer would even let the phone type.
    fn paired() -> Self {
        let room = Self::new();
        let code = room.computer.code(room.computer.port());
        room.phone.pair(&code).unwrap();
        room.computer.let_phone_type();
        until("permission to type", || {
            (room.phone.snapshot().chosen()?.typing == Typing::Allowed).then_some(())
        });
        room
    }

    fn until_link(&self, link: State) {
        until("link", || {
            (self.phone.snapshot().chosen()?.link == link).then_some(())
        });
    }

    fn begin(&self) -> u64 {
        let id = self.phone.start(Place::Tile, To::History, false).unwrap();
        self.phone.audio(id, &[9; 32_000]);
        id
    }

    fn note(&self) -> Event {
        let id = self.begin();
        self.phone.stop(id);
        end(&self.events, id)
    }

    fn recordings(&self) -> usize {
        fs::read_dir(self.dir.join("phone/recordings"))
            .unwrap()
            .count()
    }

    fn saved(&self) -> usize {
        let events = self.events.lock().unwrap();
        let saved = |e: &&Event| matches!(e, Event::Saved { .. });
        events.iter().filter(saved).count()
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Longer than two taps of one finger are apart.
fn later() {
    std::thread::sleep(Duration::from_millis(550));
}

#[test]
fn a_note_is_in_the_history_and_typed_nowhere() {
    let room = Room::paired();
    assert!(room.phone.snapshot().settings.to_computer);
    // Not even if someone asks for it.
    for to in [To::History, To::Computer, To::Phone] {
        let id = room.phone.start(Place::Tile, to, false).unwrap();
        room.phone.audio(id, &[9; 32_000]);
        room.phone.stop(id);
        let saved = Event::Saved {
            id,
            place: Place::Tile,
        };
        assert_eq!(end(&room.events, id), saved);
        let entry = room.phone.history().remove(0);
        assert_eq!((entry.id, entry.text.as_deref()), (id, Some(WORDS)));
        assert_eq!((entry.typed_on, entry.busy), (None, false));
    }
    assert_eq!((room.phone.history().len(), room.recordings()), (3, 0));
    assert!(room.computer.typed().is_empty());
}

#[test]
fn a_note_stays_even_without_a_history() {
    let room = Room::paired();
    room.phone.change_settings(|s| s.keep_history = false);
    assert!(matches!(room.note(), Event::Saved { .. }));
    assert_eq!(room.phone.history()[0].text.as_deref(), Some(WORDS));
}

#[test]
fn a_note_without_a_computer_waits_and_can_be_tried_again() {
    let mut room = Room::paired();
    room.computer.turn_off();
    room.until_link(State::Off);
    let Event::Failed { id, problem, place } = room.note() else {
        panic!("nobody was there");
    };
    assert_eq!(problem, "desktop didn’t answer");
    assert_eq!((place, room.recordings()), (Place::Tile, 1));

    let other = Computer::new(&room.dir, "laptop", WORDS, 0, 0);
    room.phone.pair(&other.code(other.port())).unwrap();
    room.until_link(State::Connected);
    room.phone.again(id).unwrap();
    until("text", || room.phone.history().remove(0).text);
    assert_eq!((room.recordings(), room.saved()), (0, 0));
}

#[test]
fn a_note_that_is_thrown_away_leaves_nothing() {
    let room = Room::paired();
    let id = room.begin();
    room.phone.cancel(id);
    // Nor does one that was only a tap.
    let id = room.phone.start(Place::Tile, To::History, false).unwrap();
    room.phone.audio(id, &[9; 3_200]);
    room.phone.stop(id);
    assert!(matches!(
        end(&room.events, id),
        Event::Nothing { short: true, .. }
    ));
    assert_eq!((room.phone.history().len(), room.recordings()), (0, 0));
}

#[test]
fn the_tile_leads_to_the_app_while_something_is_missing() {
    let room = Room::new();
    assert_eq!(room.phone.tap(READY), Tap::App);
    let room = Room::paired();
    assert_eq!(room.phone.tap(READY), Tap::Start);
    let deaf = Held {
        microphone: false,
        ..READY
    };
    // Then nothing would show that it listens.
    let hidden = Held {
        notifications: false,
        ..READY
    };
    assert_eq!((room.phone.tap(deaf), room.phone.tap(hidden)), {
        (Tap::App, Tap::App)
    });
    room.computer.forget_phone();
    room.until_link(State::NotPaired);
    assert_eq!(room.phone.tap(READY), Tap::App);
}

#[test]
fn a_computer_that_forgot_the_phone_stays_that_way_until_its_paired_again() {
    let mut room = Room::paired();
    room.computer.forget_phone();
    room.until_link(State::NotPaired);
    let Event::Failed { problem, .. } = room.note() else {
        panic!("nobody took it");
    };
    assert_eq!(problem, "desktop doesn’t know this phone any more");
    assert_eq!(room.recordings(), 1);
    // It's tried again meanwhile, and nobody is there.
    room.computer.turn_off();
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(room.phone.tap(READY), Tap::App);

    room.computer = Computer::new(&room.dir, "desktop", WORDS, 0, 0);
    let code = room.computer.code(room.computer.port());
    room.phone.pair(&code).unwrap();
    assert_eq!(room.phone.tap(READY), Tap::Start);
}

#[test]
fn a_computer_that_is_off_doesnt_keep_anyone_from_a_note() {
    let mut room = Room::paired();
    room.computer.turn_off();
    room.until_link(State::Off);
    assert_eq!(room.phone.tap(READY), Tap::Start);
}

#[test]
fn a_locked_phone_can_be_made_to_stop_but_not_to_listen() {
    let room = Room::paired();
    assert_eq!(room.phone.tap(LOCKED), Tap::Unlock);
    // Before it says what is missing.
    let empty = Room::new();
    assert_eq!(empty.phone.tap(LOCKED), Tap::Unlock);
    let id = room.begin();
    later();
    assert_eq!(room.phone.tap(LOCKED), Tap::Stop);
    room.phone.stop(id);
    later();
    assert_eq!(room.phone.tap(LOCKED), Tap::Unlock);
}

#[test]
fn a_finger_that_taps_twice_neither_ends_nor_begins_a_note() {
    let room = Room::paired();
    let id = room.begin();
    assert_eq!(room.phone.tap(READY), Tap::Nothing);
    later();
    assert_eq!(room.phone.tap(READY), Tap::Stop);
    room.phone.stop(id);
    assert_eq!(room.phone.tap(READY), Tap::Nothing);
    later();
    assert_eq!(room.phone.tap(READY), Tap::Start);
}

#[test]
fn the_tile_leaves_a_dictation_alone() {
    let room = Room::paired();
    let id = room.phone.start(Place::Bubble, To::Phone, false).unwrap();
    assert_eq!(room.phone.tap(READY), Tap::Busy);
    assert_eq!(room.phone.tap(LOCKED), Tap::Unlock);
    room.phone.audio(id, &[9; 32_000]);
    room.phone.stop(id);
    assert!(matches!(end(&room.events, id), Event::Text { .. }));
    assert_eq!(room.phone.tap(READY), Tap::Start);
}
