//! A phone goes down its own list of computers until one has the text. The
//! rules are those of the desktop, which has more tests about them.

mod common;

use common::{Computer, Events, end, folder, listening, until};
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};
use yappr_link::order::Who;
use yappr_phone::{Event, Phone, Place, State, To};

struct Home {
    dir: PathBuf,
    computers: Vec<Computer>,
    phone: Phone,
    events: Events,
}

const NAMES: [&str; 3] = ["desktop", "mini", "tv"];
/// An engine that says this fails instead.
const FAILS: &str = "fail";

impl Home {
    /// Each says its own name after this many milliseconds. They're in the
    /// order of their names, although the TV was paired last.
    fn new(words: [&str; 3], takes: [u64; 3]) -> Self {
        let dir = folder();
        let (phone, events) = listening(&dir);
        phone.enter(Place::App);
        let mut computers = Vec::new();
        for ((name, words), takes) in NAMES.into_iter().zip(words).zip(takes) {
            let computer = Computer::new(&dir, name, words, takes, 0);
            phone.pair(&computer.code(computer.port())).unwrap();
            computers.push(computer);
        }
        let home = Self {
            dir,
            computers,
            phone,
            events,
        };
        home.phone.sort(NAMES.map(|n| home.who(n)).to_vec());
        NAMES.iter().for_each(|n| home.until(n, State::Connected));
        home
    }

    fn usual() -> Self {
        Self::new(NAMES, [0; 3])
    }

    fn who(&self, name: &str) -> Who {
        let computers = self.phone.snapshot().computers;
        let computer = computers.into_iter().find(|c| c.name == name);
        Who::Computer(computer.unwrap().id)
    }

    fn id(&self, name: &str) -> String {
        self.who(name).into()
    }

    #[track_caller]
    fn until(&self, name: &str, link: State) {
        until(&format!("{name} that is {link:?}"), || {
            let computers = self.phone.snapshot().computers;
            let computer = computers.into_iter().find(|c| c.name == name)?;
            (computer.link == link).then_some(())
        });
    }

    fn turn_off(&mut self, at: usize) {
        self.computers[at].turn_off();
        self.until(NAMES[at], State::Off);
    }

    /// The names in the order.
    fn order(&self) -> Vec<String> {
        let now = self.phone.snapshot();
        let name = |w: &Who| {
            let computer = now.computers.iter().find(|c| Some(&*c.id) == w.computer());
            computer.unwrap().name.clone()
        };
        now.order.iter().map(name).collect()
    }

    fn begin(&self) -> u64 {
        let id = self.phone.start(Place::App, To::Phone, false).unwrap();
        self.phone.audio(id, &[9; 32_000]);
        id
    }

    fn text(&self, id: u64) -> String {
        match end(&self.events, id) {
            Event::Text { text, .. } => {
                self.phone.typed(id);
                text
            }
            other => panic!("{other:?}"),
        }
    }

    fn dictate(&self) -> String {
        let id = self.begin();
        self.phone.stop(id);
        self.text(id)
    }

    fn asked(&self) -> Vec<usize> {
        let asked = |c: &Computer| c.languages().len();
        self.computers.iter().map(asked).collect()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn the_first_one_that_is_there_transcribes() {
    let mut home = Home::usual();
    assert_eq!(home.dictate(), "desktop");
    home.turn_off(0);
    assert_eq!(home.dictate(), "mini");
    home.turn_off(1);
    assert_eq!(home.dictate(), "tv");
    home.computers[0].turn_on();
    home.until("desktop", State::Connected);
    assert_eq!(home.dictate(), "desktop");
    assert_eq!(home.asked(), [2, 1, 1]);
}

#[test]
fn choosing_a_cursor_changes_nothing_about_the_order() {
    let home = Home::usual();
    home.phone.choose(&home.id("mini"));
    assert_eq!(home.order(), NAMES);
    assert_eq!(home.dictate(), "desktop");
    // It's still there after a restart.
    home.phone.sort(vec![home.who("tv"), home.who("desktop")]);
    let (again, _) = listening(&home.dir);
    assert_eq!(again.snapshot().order, home.phone.snapshot().order);
    assert_eq!(again.snapshot().chosen, Some(home.id("mini")));
}

#[test]
fn before_there_was_an_order_the_chosen_one_was_first() {
    let home = Home::usual();
    home.phone.choose(&home.id("mini"));
    let file = home.dir.join("phone/settings.json");
    let text = fs::read_to_string(&file).unwrap();
    // As version 1.4 left it.
    let mut old: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(old.as_object_mut().unwrap().remove("order").is_some());
    fs::write(&file, old.to_string()).unwrap();
    let (phone, _) = listening(&home.dir);
    let order = || phone.snapshot().order;
    let carried_over = ["mini", "desktop", "tv"].map(|n| home.who(n));
    assert_eq!(order(), carried_over);
    phone.choose(&home.id("tv"));
    assert_eq!(order(), carried_over);
}

#[test]
fn the_next_one_gets_all_of_it_while_someone_still_speaks() {
    let mut home = Home::usual();
    let id = home.begin();
    home.turn_off(0);
    let stepped_in = || home.phone.snapshot().stepped_in;
    until("someone else", || {
        (stepped_in() == Some(home.id("mini"))).then_some(())
    });
    home.phone.audio(id, &[9; 32_000]);
    home.phone.stop(id);
    assert_eq!(home.text(id), "mini");
    assert_eq!(stepped_in(), None);
    assert_eq!(home.phone.history().len(), 1);
}

#[test]
fn a_stuck_one_is_given_up_while_another_is_there() {
    let home = Home::new(NAMES, [90_000, 0, 0]);
    let started = Instant::now();
    let id = home.begin();
    home.phone.stop(id);
    std::thread::sleep(Duration::from_secs(19));
    assert_eq!(home.asked(), [1, 0, 0], "that was too early");
    assert_eq!(home.text(id), "mini");
    assert!(started.elapsed() < Duration::from_secs(30));
    assert_eq!(home.asked(), [1, 1, 0]);
}

#[test]
fn if_all_fail_it_can_be_tried_again_in_the_same_order() {
    let home = Home::new([FAILS, FAILS, FAILS], [0; 3]);
    let id = home.begin();
    home.phone.stop(id);
    match end(&home.events, id) {
        Event::Failed { problem, .. } => {
            for name in NAMES {
                assert!(problem.contains(name), "{problem}");
            }
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(home.asked(), [1, 1, 1]);
    home.phone.again(id).unwrap();
    until("the second try", || {
        let entry = home.phone.history().remove(0);
        (home.asked() == [2, 2, 2] && !entry.busy).then_some(())
    });
}

#[test]
fn whoever_is_left_out_or_forgotten_is_not_asked() {
    let home = Home::new([FAILS, "mini", "tv"], [0; 3]);
    home.phone.sort(vec![home.who("desktop"), home.who("tv")]);
    assert_eq!(home.dictate(), "tv");
    assert_eq!(home.asked(), [1, 0, 1]);
    // In the middle of a sentence.
    let id = home.begin();
    home.phone.sort(NAMES.map(|n| home.who(n)).to_vec());
    home.phone.unpair(&home.id("mini"));
    home.phone.stop(id);
    assert_eq!(home.text(id), "tv");
    assert_eq!(home.asked()[1], 0);
    assert_eq!(home.order(), ["desktop", "tv"]);
    // The last one in the list. Those that are left are better than nobody.
    home.phone.sort(vec![home.who("desktop")]);
    home.phone.unpair(&home.id("desktop"));
    assert_eq!(home.order(), ["tv"]);
    assert_eq!(home.dictate(), "tv");
}

#[test]
fn cancelling_stops_all_of_it() {
    let home = Home::new([FAILS, "mini", "tv"], [0, 5_000, 0]);
    let id = home.begin();
    home.phone.stop(id);
    until("the next one", || (home.asked()[1] > 0).then_some(()));
    home.phone.cancel(id);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(home.asked(), [1, 1, 0]);
    assert!(home.phone.history().is_empty());
}
