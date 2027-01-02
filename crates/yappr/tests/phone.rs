//! The phone's logic together with the real program on the computer.

mod common;

use common::{CLEANED, Computer, SPOKEN, free_port, until, wait};
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use yappr_link::protocol::Typing;
use yappr_phone::{Cant, Ended, Event, Phone, Place, State, To, shared::Sound};

const WORDS: &str = "Words from desktop.";

struct Pocket {
    phone: Phone,
    dir: PathBuf,
    events: Arc<Mutex<Vec<Event>>>,
}

impl Pocket {
    fn new(computer: &Computer) -> Self {
        let dir = computer.root.join("phone");
        let phone = Phone::open(&dir, "Pixel").unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let seen = events.clone();
        phone.watch(move |e| seen.lock().unwrap().push(e.clone()));
        Self { phone, dir, events }
    }

    fn pair(&self, computer: &Computer) {
        let code = computer.run(&["pair"]).lines().next().unwrap().to_owned();
        self.phone.pair(&code).unwrap();
        self.phone.enter(Place::App);
        self.until_link(State::Connected);
    }

    fn until_link(&self, link: State) {
        until("the connection", 20., || {
            (self.phone.snapshot().chosen()?.link == link).then_some(())
        });
    }

    fn until_typing(&self, typing: Typing) {
        until("the permission", 10., || {
            (self.phone.snapshot().chosen()?.typing == typing).then_some(())
        });
    }

    fn speak(&self, id: u64, seconds: f64) {
        // Loud enough that nobody takes it for silence.
        let frame: Vec<u8> = (0..1600)
            .flat_map(|n| (((n as f32 * 0.2).sin() * 8000.) as i16).to_le_bytes())
            .collect();
        for _ in 0..(seconds * 10.) as usize {
            self.phone.audio(id, &frame);
            wait(0.01);
        }
    }

    fn dictate(&self, to: To) -> u64 {
        let id = self.phone.start(Place::App, to, false).unwrap();
        self.speak(id, 1.);
        self.phone.stop(id);
        id
    }

    /// The first event that `pick` takes, which is then gone.
    fn event<T>(&self, what: &str, pick: impl Fn(&Event) -> Option<T>) -> T {
        until(what, 20., || {
            let mut events = self.events.lock().unwrap();
            let (n, found) = events
                .iter()
                .enumerate()
                .find_map(|(n, e)| Some((n, pick(e)?)))?;
            events.remove(n);
            Some(found)
        })
    }

    fn there(&self) -> (Ended, Option<String>) {
        self.event("news from the computer", |e| match e {
            Event::There { how, text, .. } => Some((*how, text.clone())),
            _ => None,
        })
    }

    fn recordings(&self) -> usize {
        fs::read_dir(self.dir.join("recordings")).unwrap().count()
    }
}

fn desktop() -> Computer {
    let mut desktop = Computer::new("desktop").with_model();
    desktop.change_settings(&format!(
        "[computers]\nshare = true\nport = {}",
        free_port()
    ));
    desktop.start();
    desktop
}

#[test]
fn text_for_the_phone_comes_back_and_stays_nowhere_else() {
    let mut desktop = desktop();
    let pocket = Pocket::new(&desktop);
    assert_eq!(
        pocket.phone.start(Place::Keyboard, To::Phone, false),
        Err(Cant::Unpaired)
    );
    pocket.pair(&desktop);
    assert!(desktop.run(&["clients"]).contains("Pixel  connected"));
    let id = pocket.dictate(To::Phone);
    let text = pocket.event("the text", |e| match e {
        Event::Text { id: i, text, .. } if *i == id => Some(text.clone()),
        _ => None,
    });
    assert_eq!(text, WORDS);
    pocket.phone.typed(id);
    let entry = pocket.phone.history().remove(0);
    assert_eq!((entry.text.as_deref(), entry.busy), (Some(WORDS), false));
    assert_eq!(pocket.recordings(), 0);
    assert_eq!((desktop.typed(), desktop.history().len()), ("".into(), 0));
    desktop.kill();
    fs::remove_dir_all(&pocket.dir).unwrap();
    assert!(desktop.files_with("Words from").is_empty());
}

#[test]
fn a_phone_types_on_the_computer_once_it_may() {
    let mut desktop = desktop();
    let pocket = Pocket::new(&desktop);
    pocket.pair(&desktop);
    pocket.until_typing(Typing::NotAllowed);
    pocket.dictate(To::Computer);
    // Not there, so the phone has to copy it.
    assert_eq!(pocket.there(), (Ended::NotAllowed, Some(WORDS.into())));

    desktop.run(&["clients", "typing", "Pixel", "on"]);
    pocket.until_typing(Typing::Allowed);
    pocket.dictate(To::Computer);
    assert_eq!(pocket.there(), (Ended::Typed, None));
    assert_eq!(desktop.typed(), WORDS);
    assert_eq!(
        pocket.phone.history()[0].typed_on.as_deref(),
        Some("desktop")
    );
    assert!(desktop.history().is_empty());

    // It survives a restart, like the pairing.
    desktop.kill();
    pocket.until_link(State::Off);
    desktop.start();
    pocket.phone.reconnect();
    pocket.until_typing(Typing::Allowed);
    desktop.run(&["clients", "typing", "Pixel", "off"]);
    pocket.until_typing(Typing::NotAllowed);
    pocket.dictate(To::Computer);
    assert_eq!(pocket.there().0, Ended::NotAllowed);
    assert_eq!(desktop.typed(), WORDS);
    assert!(!desktop.log().contains("Words from"));
}

#[test]
fn nothing_is_typed_into_a_locked_screen() {
    let desktop = desktop();
    let pocket = Pocket::new(&desktop);
    pocket.pair(&desktop);
    desktop.run(&["clients", "typing", "Pixel", "on"]);
    let lock = desktop.root.join("typed.txt.locked");
    fs::write(&lock, "").unwrap();
    pocket.dictate(To::Computer);
    assert_eq!(pocket.there(), (Ended::Locked, Some(WORDS.into())));
    assert_eq!(desktop.typed(), "");
    fs::remove_file(lock).unwrap();
    pocket.dictate(To::Computer);
    assert_eq!(pocket.there().0, Ended::Typed);
}

#[test]
fn the_computers_vocabulary_counts_for_what_it_types() {
    let mut desktop = Computer::new("desktop").with_model();
    desktop.change_settings(&format!(
        "[computers]\nshare = true\nport = {}\n\n[[vocabulary.replacements]]\nfrom = \"desktop\"\nto = \"Hyprland\"",
        free_port()
    ));
    desktop.start();
    let pocket = Pocket::new(&desktop);
    pocket.pair(&desktop);
    desktop.run(&["clients", "typing", "Pixel", "on"]);
    pocket.dictate(To::Computer);
    assert_eq!(pocket.there().0, Ended::Typed);
    assert_eq!(desktop.typed(), "Words from Hyprland.");
}

#[test]
fn the_computer_decides_how_text_comes_out_only_for_itself() {
    let mut desktop = Computer::new("desktop").with_model();
    desktop.set("YAPPR_TEST_ENGINE", "Uh, words from desktop.");
    desktop.change_settings(&format!(
        "[computers]\nshare = true\nport = {}\n\n[output]\nleave_out = true\nfull_stop = \"never\"",
        free_port()
    ));
    desktop.start();
    let pocket = Pocket::new(&desktop);
    pocket.pair(&desktop);
    desktop.run(&["clients", "typing", "Pixel", "on"]);
    pocket.dictate(To::Computer);
    assert_eq!(pocket.there().0, Ended::Typed);
    assert_eq!(desktop.typed(), "Words from desktop");

    let id = pocket.dictate(To::Phone);
    let text = pocket.event("the text", |e| match e {
        Event::Text { id: i, text, .. } if *i == id => Some(text.clone()),
        _ => None,
    });
    assert_eq!(text, "Uh, words from desktop.");
}

#[test]
fn spoken_symbols_count_for_what_a_computer_types() {
    let said = "Look at slash home. New line. We need three chairs.";
    let mut desktop = Computer::new("desktop").with_model();
    desktop.set("YAPPR_TEST_ENGINE", said);
    desktop.change_settings(&format!(
        "[computers]\nshare = true\nport = {}\n\n[dictation]\nspoken_symbols = true\nnumbers = \"digits\"",
        free_port()
    ));
    desktop.start();
    let pocket = Pocket::new(&desktop);
    pocket.pair(&desktop);
    desktop.run(&["clients", "typing", "Pixel", "on"]);
    pocket.dictate(To::Computer);
    assert_eq!(pocket.there().0, Ended::Typed);
    // On one line: nobody at the phone sees what a line break would do.
    assert_eq!(desktop.typed(), "Look at /home. We need 3 chairs.");

    // The phone writes this one itself, and has no such settings.
    let id = pocket.dictate(To::Phone);
    let text = pocket.event("the text", |e| match e {
        Event::Text { id: i, text, .. } if *i == id => Some(text.clone()),
        _ => None,
    });
    assert_eq!(text, said);
}

#[test]
fn a_computer_cleans_up_what_it_types_but_not_what_goes_back_to_the_phone() {
    let mut desktop = Computer::new("desktop").with_model().with_clean_up();
    desktop.change_settings(&format!(
        "[computers]\nshare = true\nport = {}",
        free_port()
    ));
    desktop.start();
    let pocket = Pocket::new(&desktop);
    pocket.pair(&desktop);
    desktop.run(&["clients", "typing", "Pixel", "on"]);
    pocket.until_typing(Typing::Allowed);

    let id = pocket.dictate(To::Phone);
    let text = pocket.event("the text", |e| match e {
        Event::Text { id: i, text, .. } if *i == id => Some(text.clone()),
        _ => None,
    });
    assert_eq!(text, SPOKEN.trim());
    assert_eq!(desktop.clean_ups(), (0, 0));

    pocket.dictate(To::Computer);
    assert_eq!(pocket.there(), (Ended::Typed, None));
    assert_eq!(desktop.typed(), CLEANED);
    assert_eq!(desktop.clean_ups(), (1, 1));

    // The phone doesn't wait forever for a model that is stuck.
    desktop.clean_up_is("stuck");
    pocket.dictate(To::Computer);
    assert_eq!(pocket.there(), (Ended::Typed, None));
    assert_eq!(desktop.typed(), [CLEANED, SPOKEN.trim()].concat());
    assert!(desktop.history().is_empty());
    assert!(!desktop.log().contains("the door"));
}

#[test]
fn without_the_computer_the_recording_waits_and_can_be_tried_again() {
    let mut desktop = desktop();
    let pocket = Pocket::new(&desktop);
    pocket.pair(&desktop);
    desktop.kill();
    pocket.until_link(State::Off);
    let id = pocket.dictate(To::Phone);
    let problem = pocket.event("the problem", |e| match e {
        Event::Failed { problem, .. } => Some(problem.clone()),
        _ => None,
    });
    assert_eq!(problem, "desktop didn’t answer");
    assert_eq!(pocket.recordings(), 1);
    desktop.start();
    pocket.phone.reconnect();
    pocket.until_link(State::Connected);
    pocket.phone.again(id).unwrap();
    until("the text", 20., || {
        let entry = pocket.phone.history().remove(0);
        (entry.text.as_deref() == Some(WORDS) && entry.problem.is_none()).then_some(())
    });
    assert_eq!(pocket.recordings(), 0);
    assert_eq!(desktop.typed(), "");
}

#[test]
fn a_note_from_the_tile_is_only_in_the_phones_history() {
    let mut desktop = desktop();
    let pocket = Pocket::new(&desktop);
    pocket.pair(&desktop);
    desktop.run(&["clients", "typing", "Pixel", "on"]);
    pocket.until_typing(Typing::Allowed);
    let note = || {
        let id = pocket.phone.start(Place::Tile, To::History, false).unwrap();
        pocket.speak(id, 1.);
        pocket.phone.stop(id);
        id
    };
    let id = note();
    pocket.event("the note", |e| match e {
        Event::Saved { id: i, .. } => (*i == id).then_some(()),
        _ => None,
    });
    assert_eq!(pocket.phone.history()[0].text.as_deref(), Some(WORDS));

    desktop.kill();
    pocket.until_link(State::Off);
    let id = note();
    pocket.event("the problem", |e| match e {
        Event::Failed { id: i, .. } => (*i == id).then_some(()),
        _ => None,
    });
    assert_eq!(pocket.recordings(), 1);
    desktop.start();
    pocket.phone.reconnect();
    pocket.until_link(State::Connected);
    pocket.phone.again(id).unwrap();
    until("the text", 20., || {
        (pocket.phone.history()[0].text.as_deref() == Some(WORDS)).then_some(())
    });
    assert_eq!((pocket.recordings(), pocket.phone.history().len()), (0, 2));
    assert_eq!((desktop.typed(), desktop.history().len()), ("".into(), 0));
    assert!(!desktop.log().contains("Words from"));
}

#[test]
fn a_voice_message_from_another_app_waits_for_the_computer_too() {
    let mut desktop = desktop();
    let pocket = Pocket::new(&desktop);
    pocket.pair(&desktop);
    desktop.run(&["clients", "typing", "Pixel", "on"]);
    pocket.until_typing(Typing::Allowed);
    let share = || {
        let id = pocket.phone.share().unwrap();
        // As Android decodes Opus, and loud enough to be a voice.
        let sound = Sound {
            rate: 48_000,
            channels: 1,
            encoding: 2,
        };
        let pcm: Vec<u8> = (0..48_000)
            .flat_map(|n| (((n as f32 * 0.07).sin() * 8000.) as i16).to_le_bytes())
            .collect();
        for piece in pcm.chunks(1920) {
            assert!(pocket.phone.shared_sound(id, sound, piece));
        }
        pocket.phone.shared(id, true);
        id
    };
    let text = |id| {
        until("the text", 20., || {
            let entries = pocket.phone.history();
            let entry = entries.into_iter().find(|e| e.id == id)?;
            (entry.text.as_deref() == Some(WORDS)).then_some(())
        });
    };
    text(share());

    desktop.kill();
    pocket.until_link(State::Off);
    let id = share();
    let problem = pocket.event("the problem", |e| match e {
        Event::Failed { problem, .. } => Some(problem.clone()),
        _ => None,
    });
    assert_eq!(problem, "desktop didn’t answer");
    assert_eq!(pocket.recordings(), 1);
    desktop.start();
    pocket.phone.reconnect();
    pocket.until_link(State::Connected);
    pocket.phone.again(id).unwrap();
    text(id);
    assert_eq!(pocket.recordings(), 0);
    // The phone may type there, but nobody asked for that.
    assert_eq!((desktop.typed(), desktop.history().len()), ("".into(), 0));
    desktop.kill();
    assert!(!desktop.log().contains("Words from"));
}

#[test]
fn one_of_two_computers_types_and_the_other_helps_out() {
    let mut desktop = desktop();
    // This one can only type: it has no model.
    let mut tv = Computer::new("tv");
    tv.settings(&format!(
        "setup_done = true\nlanguages = [\"en\"]\n[computers]\nshare = true\nport = {}",
        free_port()
    ));
    tv.start();
    let pocket = Pocket::new(&desktop);
    pocket.pair(&desktop);
    desktop.run(&["clients", "typing", "Pixel", "on"]);
    pocket.pair(&tv);
    tv.run(&["clients", "typing", "Pixel", "on"]);
    pocket.until_typing(Typing::Allowed);
    pocket.dictate(To::Computer);
    assert_eq!(pocket.there(), (Ended::Typed, None));
    assert_eq!((tv.typed(), desktop.typed()), (WORDS.into(), "".into()));

    // It's off. Its text must not end up at the cursor of the other one.
    tv.kill();
    pocket.until_link(State::Off);
    pocket.dictate(To::Computer);
    assert_eq!(pocket.there(), (Ended::NotSent, Some(WORDS.into())));
    assert_eq!(desktop.typed(), "");

    let id = pocket.phone.snapshot().computers[0].id.clone();
    pocket.phone.choose(&id);
    pocket.dictate(To::Computer);
    assert_eq!(pocket.there(), (Ended::Typed, None));
    assert_eq!((tv.typed(), desktop.typed()), (WORDS.into(), WORDS.into()));
    for computer in [&mut desktop, &mut tv] {
        computer.kill();
        assert!(!computer.log().contains("Words from"));
    }
}

#[test]
fn a_word_added_on_either_side_is_known_on_both() {
    let mut desktop = Computer::new("desktop").with_model();
    desktop.change_settings(&format!(
        "[computers]\nshare = true\nport = {}\n\n[vocabulary]\nterms = [\"Hyprland\"]",
        free_port()
    ));
    desktop.start();
    let pocket = Pocket::new(&desktop);
    let phone = &pocket.phone;
    // Nobody is there yet, so it waits.
    assert!(phone.teach("Dessktop"));
    pocket.pair(&desktop);
    let words = || -> Vec<_> { phone.words().into_iter().map(|w| w.text).collect() };
    until("both words on both", 10., || {
        let all = phone.words();
        (all.len() == 2 && all.iter().all(|w| w.computers.len() == 1)).then_some(())
    });
    assert_eq!(words(), ["Dessktop", "Hyprland"]);

    let id = pocket.dictate(To::Phone);
    let text = pocket.event("the text", |e| match e {
        Event::Text { id: i, text, .. } if *i == id => Some(text.clone()),
        _ => None,
    });
    assert_eq!(text, "Words from Dessktop.");
    phone.typed(id);

    phone.unteach("Hyprland");
    assert_eq!(words(), ["Dessktop"]);
    let settings = || fs::read_to_string(desktop.paths().settings()).unwrap();
    until("the computer to forget it", 10., || {
        (!settings().contains("Hyprland")).then_some(())
    });
    assert!(settings().contains("Dessktop"));
}
