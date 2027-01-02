//! Recordings that someone shares with the phone app from another app.

mod common;

use common::{Computer, Events, folder, listening, until};
use std::{fs, path::Path, time::Duration};
use yappr_core::net::server::LONGEST_RECORDING;
use yappr_phone::{
    Event, Phone, Place, State, To,
    history::Entry,
    shared::{LONGEST_SHARED, Refused, Shown, Sound},
};

/// As Android decodes a voice message from WhatsApp, but in stereo.
const OPUS: Sound = Sound {
    rate: 48_000,
    channels: 2,
    encoding: 2,
};

/// A tenth of a second at a time.
fn share(phone: &Phone, seconds: f64, whole: bool) -> u64 {
    let id = phone.share().unwrap();
    for _ in 0..(seconds * 10.) as usize {
        assert!(phone.shared_sound(id, OPUS, &[9; 4 * 4_800]));
    }
    phone.shared(id, whole);
    id
}

fn entry(phone: &Phone, id: u64) -> Option<Entry> {
    phone.history().into_iter().find(|e| e.id == id)
}

#[track_caller]
fn text(phone: &Phone, id: u64) -> String {
    until("text", || entry(phone, id)?.text)
}

#[track_caller]
fn problem(phone: &Phone, id: u64) -> String {
    until("problem", || entry(phone, id).filter(|e| !e.busy)?.problem)
}

fn recordings(dir: &Path) -> Vec<String> {
    let files = fs::read_dir(dir.join("phone/recordings")).unwrap();
    files
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .collect()
}

fn paired(dir: &Path, computer: &Computer) -> (Phone, Events) {
    let (phone, events) = listening(dir);
    phone.enter(Place::App);
    phone.pair(&computer.code(computer.port())).unwrap();
    computer.let_phone_type();
    until("connection", || {
        (phone.snapshot().chosen()?.link == State::Connected).then_some(())
    });
    (phone, events)
}

#[test]
fn the_text_of_a_voice_message_is_shown_and_never_typed_or_copied() {
    let dir = folder();
    let desktop = Computer::new(&dir, "desktop", "Heard by desktop", 0, 0);
    let (phone, events) = paired(&dir, &desktop);
    assert!(phone.snapshot().settings.to_computer);
    let id = share(&phone, 1., true);
    assert_eq!(text(&phone, id), "Heard by desktop");
    assert_eq!(phone.shown(), Some(Shown { id, refused: None }));
    let entry = entry(&phone, id).unwrap();
    assert!(entry.shared && !entry.busy && entry.typed_on.is_none());
    assert_eq!(recordings(&dir), [""; 0]);

    // The text of a dictation comes after it, so nothing is still on its way.
    let said = phone.start(Place::App, To::Computer, false).unwrap();
    phone.audio(said, &[9; 32_000]);
    phone.stop(said);
    until("dictation", || (!desktop.typed().is_empty()).then_some(()));
    assert_eq!(desktop.typed().len(), 1);
    let about_it = events.lock().unwrap().iter().any(|e| match e {
        Event::Text { id: i, .. } | Event::There { id: i, .. } => *i == id,
        _ => false,
    });
    assert!(!about_it);

    // Closing the page leaves it in the history.
    phone.close_shown(id);
    assert_eq!(phone.shown(), None);
    drop(phone);
    let (phone, _) = listening(&dir);
    assert_eq!(text(&phone, id), "Heard by desktop");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn sharing_can_start_the_app_and_waits_until_it_has_found_a_computer() {
    let dir = folder();
    let desktop = Computer::new(&dir, "desktop", "Heard by desktop", 0, 0);
    let (phone, _) = paired(&dir, &desktop);
    drop(phone);
    let (phone, _) = listening(&dir);
    assert_eq!(phone.snapshot().chosen().unwrap().link, State::Connecting);
    let id = share(&phone, 0.5, true);
    assert_eq!(text(&phone, id), "Heard by desktop");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn before_a_computer_is_paired_it_waits_in_the_history() {
    let dir = folder();
    let desktop = Computer::new(&dir, "desktop", "Heard by desktop", 0, 0);
    let (phone, events) = listening(&dir);
    let id = share(&phone, 1., true);
    assert_eq!(problem(&phone, id), "no computer is paired yet");
    assert!(matches!(common::end(&events, id), Event::Failed { .. }));
    // One second with 16 bits, and it's still there after a restart.
    let file = dir.join(format!("phone/recordings/{id}.pcm"));
    assert_eq!(fs::metadata(&file).unwrap().len(), 32_000);
    drop(phone);
    let (phone, _) = paired(&dir, &desktop);
    assert!(entry(&phone, id).unwrap().shared);
    phone.again(id).unwrap();
    assert_eq!(text(&phone, id), "Heard by desktop");
    assert!(!file.exists());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_file_that_cant_be_used_says_why_and_leaves_nothing() {
    let dir = folder();
    let desktop = Computer::new(&dir, "desktop", "", 0, 0);
    let (phone, events) = paired(&dir, &desktop);
    let refused = |id, why| {
        let shown = until("answer", || phone.shown().filter(|s| s.refused.is_some()));
        assert_eq!((shown.id, shown.refused), (id, Some(why)));
        assert_eq!(phone.history(), []);
        assert_eq!(recordings(&dir), [""; 0]);
    };
    // No sound at all, or broken in the middle.
    refused(share(&phone, 0., true), Refused::Unreadable);
    refused(share(&phone, 0., false), Refused::Unreadable);
    refused(share(&phone, 1., false), Refused::Unreadable);
    refused(share(&phone, 0.2, true), Refused::Silent);
    // This computer hears no words.
    refused(share(&phone, 1., true), Refused::Silent);

    let id = phone.share().unwrap();
    let odd = Sound { rate: 0, ..OPUS };
    assert!(!phone.shared_sound(id, odd, &[9; 400]));
    // Whatever comes after that doesn't count.
    assert!(!phone.shared_sound(id, OPUS, &[9; 400]));
    phone.shared(id, true);
    refused(id, Refused::Unreadable);

    // A file that says how long it is needs no decoding.
    let id = phone.share().unwrap();
    assert!(phone.shared_length(id, LONGEST_SHARED));
    assert!(!phone.shared_length(id, LONGEST_SHARED + Duration::from_secs(1)));
    assert!(!phone.shared_sound(id, OPUS, &[9; 400]));
    phone.shared(id, false);
    refused(id, Refused::TooLong);
    // Its page says it. A line about a dictation would only confuse.
    let events = events.lock().unwrap();
    assert!(!events.iter().any(|e| matches!(e, Event::Nothing { .. })));
    drop(events);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_full_phone_says_so_and_nothing_seems_to_be_on_its_way() {
    let dir = folder();
    let (phone, _) = listening(&dir);
    // Nothing can be written in its place.
    let file = dir.join("phone/history.json");
    let _ = fs::remove_file(&file);
    fs::create_dir_all(file.join("in the way")).unwrap();
    assert_eq!(phone.share(), None);
    let refused = Some(Refused::Storage);
    assert_eq!(phone.shown(), Some(Shown { id: 0, refused }));
    assert_eq!(phone.history(), []);
    assert_eq!(recordings(&dir), [""; 0]);
    phone.close_shown(0);
    assert_eq!(phone.shown(), None);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn without_a_history_the_text_is_gone_once_its_page_is_closed() {
    let dir = folder();
    let desktop = Computer::new(&dir, "desktop", "Heard by desktop", 0, 0);
    let (phone, _) = paired(&dir, &desktop);
    phone.change_settings(|s| s.keep_history = false);
    let written = || fs::read_to_string(dir.join("phone/history.json")).unwrap();
    let id = share(&phone, 1., true);
    assert_eq!(text(&phone, id), "Heard by desktop");
    assert!(!written().contains("Heard"));
    phone.close_shown(id);
    assert_eq!(phone.history(), []);

    // Nor does it outlive the app.
    let id = share(&phone, 1., true);
    text(&phone, id);
    drop(phone);
    let (phone, _) = listening(&dir);
    assert_eq!((phone.history(), phone.shown()), (vec![], None));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn half_a_message_isnt_taken_for_a_whole_one_if_the_app_ends() {
    let dir = folder();
    let (phone, _) = listening(&dir);
    let id = phone.share().unwrap();
    assert!(phone.shared_sound(id, OPUS, &[9; 192_000]));
    // It can't be deleted under the hands of whoever reads it.
    phone.delete(id);
    assert_eq!(recordings(&dir), [format!("{id}.part")]);
    // Android ends the app without a word.
    let copy = folder();
    fs::create_dir_all(copy.join("phone/recordings")).unwrap();
    for file in ["history.json", &format!("recordings/{id}.part")] {
        fs::copy(dir.join("phone").join(file), copy.join("phone").join(file)).unwrap();
    }
    let (phone, _) = listening(&copy);
    assert_eq!(phone.history(), []);
    assert_eq!(recordings(&copy), [""; 0]);
    for dir in [dir, copy] {
        let _ = fs::remove_dir_all(dir);
    }
}

#[test]
fn several_shared_one_after_the_other_all_become_text() {
    let dir = folder();
    let desktop = Computer::new(&dir, "desktop", "Heard by desktop", 100, 0);
    let (phone, _) = paired(&dir, &desktop);
    let first = share(&phone, 1., true);
    let second = share(&phone, 1., true);
    assert_eq!(phone.shown().unwrap().id, second);
    // The page of the first is gone already.
    phone.close_shown(first);
    assert_eq!(phone.shown().unwrap().id, second);
    for id in [first, second] {
        assert_eq!(text(&phone, id), "Heard by desktop");
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn what_the_phone_takes_a_computer_takes_too() {
    assert_eq!(LONGEST_SHARED, LONGEST_RECORDING);
}
