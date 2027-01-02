//! Another keyboard or app borrows Yappr's microphone.

mod common;

use common::{Computer, Events, end, folder, listening, until};
use std::{fs, path::PathBuf, time::Duration};
use yappr_phone::{
    Event, Phone, Place, State, To,
    voice::{End, First, Opened},
};

/// Someone who may use the microphone taps it next to a normal text field.
const TAP: Opened = Opened {
    microphone: true,
    password: false,
    wanted: true,
    trusted: true,
};

const CANCELLED: i32 = 0;
const SERVER_ERROR: i32 = 3;
const NETWORK_ERROR: i32 = 4;

struct Home {
    dir: PathBuf,
    computer: Computer,
    phone: Phone,
    events: Events,
}

impl Home {
    fn new(transcribing: u64) -> Self {
        let dir = folder();
        let computer = Computer::new(&dir, "desktop", "Heard by desktop", transcribing, 0);
        let (phone, events) = listening(&dir);
        phone.enter(Place::VoiceMethod);
        phone.pair(&computer.code(computer.port())).unwrap();
        let home = Self {
            dir,
            computer,
            phone,
            events,
        };
        home.until_link(State::Connected);
        home
    }

    #[track_caller]
    fn until_link(&self, link: State) {
        until("link", || {
            (self.phone.snapshot().transcriber()?.link == link).then_some(())
        });
    }

    fn speak(&self, place: Place) -> u64 {
        let id = self.phone.start(place, To::Phone, false).unwrap();
        self.phone.audio(id, &[9; 32_000]);
        self.phone.stop(id);
        id
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn it_listens_at_once_only_for_someone_who_may_use_the_microphone() {
    let home = Home::new(0);
    assert_eq!(home.phone.voice(TAP), First::Listen);
    let stranger = Opened {
        trusted: false,
        ..TAP
    };
    assert_eq!(home.phone.voice(stranger), First::Wait);
}

#[test]
fn it_never_listens_for_a_password_or_for_nobody() {
    let home = Home::new(0);
    let password = Opened {
        password: true,
        ..TAP
    };
    assert_eq!(home.phone.voice(password), First::Password);
    let nobody = Opened {
        wanted: false,
        ..TAP
    };
    assert_eq!(home.phone.voice(nobody), First::Nobody);
}

#[test]
fn it_says_what_is_missing_instead_of_listening() {
    let home = Home::new(0);
    let deaf = Opened {
        microphone: false,
        ..TAP
    };
    assert_eq!(home.phone.voice(deaf), First::Setup);
    let computer = home.phone.snapshot().computers[0].id.clone();
    home.phone.unpair(&computer);
    assert_eq!(home.phone.voice(TAP), First::Setup);
    // It waits for someone to read that.
    assert_eq!(home.phone.back(End::Setup).after, None);
}

#[test]
fn the_text_goes_to_the_one_who_asked_and_only_once() {
    let home = Home::new(0);
    for place in [Place::VoiceMethod, Place::VoiceRequest] {
        let id = home.speak(place);
        assert_eq!(
            end(&home.events, id),
            Event::Text {
                id,
                place,
                text: "Heard by desktop".into()
            }
        );
        home.phone.typed(id);
    }
    std::thread::sleep(Duration::from_millis(100));
    let events = home.events.lock().unwrap();
    let texts = events.iter().filter(|e| matches!(e, Event::Text { .. }));
    assert_eq!(texts.count(), 2);
}

#[test]
fn a_computer_that_is_off_is_an_error_and_the_recording_can_be_tried_again() {
    let mut home = Home::new(0);
    home.computer.turn_off();
    home.until_link(State::Off);
    // It may be back before the end.
    assert_eq!(home.phone.voice(TAP), First::Listen);
    let id = home.speak(Place::VoiceRequest);
    assert!(matches!(end(&home.events, id), Event::Failed { .. }));
    let back = home.phone.back(End::Failed);
    assert_eq!(back.result, NETWORK_ERROR);
    assert!(back.after.is_some());
    let entry = home.phone.history().remove(0);
    assert_eq!((entry.id, entry.text), (id, None));
    assert!(entry.problem.is_some());
    assert!(home.phone.again(id).is_ok());
}

#[test]
fn a_computer_that_answers_but_fails_is_another_error() {
    let home = Home::new(0);
    assert_eq!(home.phone.back(End::Failed).result, SERVER_ERROR);
}

#[test]
fn whoever_cancels_is_back_at_once_and_no_text_follows() {
    let home = Home::new(200);
    let id = home.speak(Place::VoiceRequest);
    home.phone.cancel(id);
    let back = home.phone.back(End::Cancelled);
    assert_eq!((back.after, back.result), (Some(0), CANCELLED));
    std::thread::sleep(Duration::from_millis(500));
    let events = home.events.lock().unwrap();
    assert!(!events.iter().any(|e| matches!(e, Event::Text { .. })));
    assert!(home.phone.history().is_empty());
}
