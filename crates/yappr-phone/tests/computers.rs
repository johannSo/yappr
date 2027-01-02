//! One phone and several computers. Any of them may turn speech into text, but
//! only the chosen one ever types.

mod common;

use common::{Computer, Events, end, folder, listening, until};
use std::{fs, path::PathBuf};
use yappr_link::protocol::{Machine, Typing};
use yappr_phone::{Ended, Event, Phone, Place, State, To};

struct Home {
    dir: PathBuf,
    desktop: Computer,
    tv: Computer,
    phone: Phone,
    events: Events,
}

impl Home {
    /// The TV was paired last, so it's the chosen one.
    fn new() -> Self {
        let dir = folder();
        let desktop = Computer::new(&dir, "desktop", "Heard by desktop", 0, 0);
        let tv = Computer::new(&dir, "tv", "Heard by tv", 0, 0);
        let (phone, events) = listening(&dir);
        phone.enter(Place::App);
        for computer in [&desktop, &tv] {
            phone.pair(&computer.code(computer.port())).unwrap();
            computer.let_phone_type();
        }
        let home = Self {
            dir,
            desktop,
            tv,
            phone,
            events,
        };
        home.until("connections", |c| {
            c.link == State::Connected && c.typing == Typing::Allowed
        });
        home
    }

    /// Until this is true for both computers.
    #[track_caller]
    fn until(&self, what: &str, check: impl Fn(&yappr_phone::Computer) -> bool) {
        until(what, || {
            let now = self.phone.snapshot().computers;
            (now.len() == 2 && now.iter().all(&check)).then_some(())
        });
    }

    fn id(&self, name: &str) -> String {
        let computers = self.phone.snapshot().computers;
        computers.into_iter().find(|c| c.name == name).unwrap().id
    }

    fn chosen(&self) -> String {
        self.phone.snapshot().chosen().unwrap().name.clone()
    }

    fn transcriber(&self) -> String {
        self.phone.snapshot().transcriber().unwrap().name.clone()
    }

    fn turn_off_tv(&mut self) {
        self.tv.turn_off();
        until("computer that is off", || {
            (self.phone.snapshot().chosen()?.link == State::Off).then_some(())
        });
    }

    fn begin(&self, to: To) -> u64 {
        let id = self.phone.start(Place::App, to, false).unwrap();
        self.phone.audio(id, &[9; 32_000]);
        id
    }

    fn dictate(&self, to: To) -> Event {
        let id = self.begin(to);
        self.phone.stop(id);
        end(&self.events, id)
    }

    /// What was typed at each cursor.
    fn typed(&self) -> (Vec<String>, Vec<String>) {
        (self.desktop.typed(), self.tv.typed())
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn there(event: Event) -> (String, Ended, Option<String>) {
    match event {
        Event::There {
            computer,
            how,
            text,
            ..
        } => (computer, how, text),
        other => panic!("{other:?}"),
    }
}

fn text(event: Event) -> String {
    match event {
        Event::Text { text, .. } => text,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_computer_that_is_paired_later_joins_the_others() {
    let home = Home::new();
    assert_eq!(
        (home.chosen(), home.transcriber()),
        ("tv".into(), "tv".into())
    );
    home.phone.choose(&home.id("desktop"));
    // Pairing one again doesn't list it twice, and its new key works.
    home.phone.pair(&home.tv.code(home.tv.port())).unwrap();
    home.until("connections", |c| c.link == State::Connected);
    home.phone.choose(&home.id("desktop"));
    let (again, _) = listening(&home.dir);
    let now = again.snapshot();
    let names: Vec<_> = now.computers.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["desktop", "tv"]);
    assert_eq!(now.chosen().unwrap().name, "desktop");
}

#[test]
fn a_pairing_from_before_there_could_be_several_still_works() {
    let dir = folder();
    let desktop = Computer::new(&dir, "desktop", "Heard by desktop", 0, 0);
    let (phone, _) = listening(&dir);
    phone.pair(&desktop.code(desktop.port())).unwrap();
    drop(phone);
    // As version 1.1.0 left it.
    let file = dir.join("phone/settings.json");
    fs::write(
        file,
        r#"{"languages": ["de"], "keep_history": true, "to_computer": true, "setup_done": true}"#,
    )
    .unwrap();
    let (phone, events) = listening(&dir);
    let now = phone.snapshot();
    assert_eq!(now.chosen().unwrap().name, "desktop");
    assert!(now.settings.to_computer && now.settings.setup_done);
    phone.enter(Place::App);
    let id = phone.start(Place::App, To::Phone, false).unwrap();
    phone.audio(id, &[9; 32_000]);
    phone.stop(id);
    assert_eq!(text(end(&events, id)), "Heard by desktop");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn text_goes_to_the_cursor_that_was_chosen_when_speaking_began() {
    let home = Home::new();
    let words = || vec!["Heard by tv".to_owned()];
    assert_eq!(
        there(home.dictate(To::Computer)),
        ("tv".into(), Ended::Typed, None)
    );
    assert_eq!(home.typed(), (vec![], words()));

    // Chosen while speaking: that only counts for the next one.
    let id = home.begin(To::Computer);
    home.phone.choose(&home.id("desktop"));
    home.phone.stop(id);
    assert_eq!(there(end(&home.events, id)).0, "tv");
    assert_eq!(home.typed(), (vec![], [words(), words()].concat()));

    // Whoever transcribes stays the same.
    let (name, how, _) = there(home.dictate(To::Computer));
    assert_eq!((name.as_str(), how), ("desktop", Ended::Typed));
    assert_eq!(home.typed().0, words());
    assert_eq!(home.typed().1.len(), 2);
    assert_eq!(home.phone.history()[0].typed_on.as_deref(), Some("desktop"));
}

#[test]
fn another_computer_transcribes_while_the_chosen_one_is_off_but_never_types() {
    let mut home = Home::new();
    home.turn_off_tv();
    assert_eq!(
        (home.chosen(), home.transcriber()),
        ("tv".into(), "desktop".into())
    );
    assert_eq!(text(home.dictate(To::Phone)), "Heard by desktop");
    // The phone copies it, because it's nowhere else.
    assert_eq!(
        there(home.dictate(To::Computer)),
        ("tv".into(), Ended::NotSent, Some("Heard by desktop".into()))
    );
    assert_eq!(home.typed(), (vec![], vec![]));
}

#[test]
fn a_computer_that_disappears_while_someone_speaks_is_replaced() {
    let mut home = Home::new();
    let id = home.begin(To::Phone);
    assert_eq!(home.transcriber(), "tv");
    home.turn_off_tv();
    home.phone.audio(id, &[9; 32_000]);
    home.phone.stop(id);
    assert_eq!(text(end(&home.events, id)), "Heard by desktop");
    home.phone.typed(id);
    assert_eq!(home.phone.history().len(), 1);
}

#[test]
fn the_recording_stays_if_every_computer_is_off() {
    let mut home = Home::new();
    home.desktop.turn_off();
    home.tv.turn_off();
    home.until("computers that are off", |c| c.link == State::Off);
    match home.dictate(To::Computer) {
        Event::Failed { problem, .. } => assert_eq!(problem, "tv didn’t answer"),
        other => panic!("{other:?}"),
    }
    let entry = home.phone.history().remove(0);
    let recording = home.dir.join(format!("phone/recordings/{}.pcm", entry.id));
    assert!(entry.problem.is_some() && recording.exists());
}

#[test]
fn a_computer_without_a_model_still_types() {
    let home = Home::new();
    home.tv.status.send_modify(|s| {
        s.machine = Machine {
            cpu: 1.,
            ..Machine::default()
        };
    });
    until("another one for the model", || {
        (home.transcriber() == "desktop").then_some(())
    });
    assert_eq!(
        there(home.dictate(To::Computer)),
        ("tv".into(), Ended::Typed, None)
    );
    assert_eq!(home.typed(), (vec![], vec!["Heard by desktop".into()]));
}

#[test]
fn forgetting_a_computer_leaves_the_others_but_not_their_cursors() {
    let home = Home::new();
    let id = home.begin(To::Computer);
    home.phone.unpair(&home.id("tv"));
    home.phone.stop(id);
    let (name, how, copied) = there(end(&home.events, id));
    assert_eq!((name.as_str(), how), ("tv", Ended::NotSent));
    assert!(copied.is_some());
    assert_eq!(home.typed(), (vec![], vec![]));

    let now = home.phone.snapshot();
    assert_eq!(now.computers.len(), 1);
    assert_eq!(now.chosen().unwrap().link, State::Connected);
    assert!(!now.settings.to_computer, "nobody chose that cursor");
    // Whoever is forgotten without being chosen changes nothing.
    home.phone.pair(&home.tv.code(home.tv.port())).unwrap();
    home.phone.choose(&home.id("desktop"));
    home.phone.unpair(&home.id("tv"));
    assert!(home.phone.snapshot().settings.to_computer);
    assert_eq!(home.chosen(), "desktop");
}

#[test]
fn the_globe_chooses_what_is_spoken_into_the_keyboard() {
    let home = Home::new();
    home.phone.change_settings(|s| {
        s.languages = vec!["en".into(), "de".into()];
        s.keyboard.languages = vec!["en".into(), "de".into()];
        s.keyboard.choose("de");
    });
    for place in [Place::Keyboard, Place::App] {
        let id = home.phone.start(place, To::Phone, false).unwrap();
        home.phone.audio(id, &[9; 32_000]);
        home.phone.stop(id);
        end(&home.events, id);
    }
    assert_eq!(home.tv.languages(), [vec!["de"], vec!["en", "de"]]);
}
