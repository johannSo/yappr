//! Three copies of the program: a laptop, and the two computers it goes down
//! its list with. Whatever is turned off, the text arrives once.

mod common;

use common::{Computer, free_port, until, wait};

/// One that others may use.
fn shared(name: &str) -> Computer {
    let mut computer = Computer::new(name).with_model();
    let port = free_port();
    computer.change_settings(&format!("[computers]\nshare = true\nport = {port}"));
    computer.start();
    computer
}

/// A laptop with a model of its own that uses these, the last one first.
fn laptop(others: &[&Computer]) -> Computer {
    let mut laptop = Computer::new("laptop").with_model();
    laptop.start();
    for other in others {
        let code = other.run(&["pair"]).lines().next().unwrap().to_owned();
        laptop.run(&["pair", &code]);
        laptop.until_status(&format!("Transcribes on {} (connected)", other.name));
    }
    laptop
}

impl Computer {
    /// Everything that was typed since the last look, which is one text.
    #[track_caller]
    fn writes_for(&self, laptop: &Computer, before: &mut String) {
        let words = format!("Words from {}.", self.name);
        let all = format!("{before} {words}").trim().to_owned();
        laptop.until_typed(&all);
        *before = all;
    }
}

#[test]
fn the_text_comes_from_whoever_is_left() {
    let mut mini = shared("mini");
    let mut desktop = shared("desktop");
    let laptop = laptop(&[&mini, &desktop]);
    let mut typed = String::new();
    laptop.dictate(0.6);
    desktop.writes_for(&laptop, &mut typed);

    // Off before anyone speaks.
    desktop.kill();
    laptop.until_status("If that fails: mini");
    laptop.dictate(0.6);
    mini.writes_for(&laptop, &mut typed);

    // Off in the middle of a sentence.
    laptop.run(&["start"]);
    wait(0.6);
    mini.kill();
    wait(0.6);
    laptop.run(&["stop"]);
    laptop.writes_for(&laptop, &mut typed);

    // Back again.
    mini.start();
    laptop.until_status("mini (connected)");
    laptop.dictate(0.6);
    mini.writes_for(&laptop, &mut typed);
    desktop.start();
    laptop.until_status("Transcribes on desktop (connected)");
    laptop.dictate(0.6);
    desktop.writes_for(&laptop, &mut typed);

    wait(1.);
    assert_eq!(laptop.typed(), typed, "nothing twice");
    assert_eq!(laptop.history().len(), 5);
    assert!(desktop.history().is_empty() && mini.history().is_empty());
}

#[test]
fn whoever_goes_off_while_writing_is_replaced() {
    let mut mini = shared("mini");
    let mut desktop = Computer::new("desktop").with_model();
    let port = free_port();
    desktop.change_settings(&format!("[computers]\nshare = true\nport = {port}"));
    desktop.set("YAPPR_TEST_ENGINE_SECONDS", "15");
    desktop.start();
    let laptop = laptop(&[&mini, &desktop]);
    laptop.dictate(0.6);
    wait(0.5);
    desktop.kill();
    laptop.until_typed("Words from mini.");
    wait(1.);
    assert_eq!(laptop.typed(), "Words from mini.", "nothing twice");
    assert_eq!(laptop.history().len(), 1);
    mini.kill();
}

/// Two that would transcribe on each other. If they passed a recording on, it
/// would never end.
#[test]
fn nobody_passes_on_what_comes_from_another_computer() {
    let desktop = shared("desktop");
    let mini = shared("mini");
    for (one, other) in [(&desktop, &mini), (&mini, &desktop)] {
        let code = other.run(&["pair"]).lines().next().unwrap().to_owned();
        one.run(&["pair", &code]);
        one.until_status(&format!("Transcribes on {} (connected)", other.name));
    }
    let laptop = laptop(&[&desktop]);
    laptop.dictate(0.6);
    // The desktop's own words, although it uses the mini PC for its own.
    laptop.until_typed("Words from desktop.");
    desktop.dictate(0.6);
    desktop.until_typed("Words from mini.");
    mini.dictate(0.6);
    mini.until_typed("Words from desktop.");
}

/// A recording that crashes whoever gets it.
#[test]
fn it_ends_when_every_computer_crashes() {
    let mut mini = shared("mini");
    let mut desktop = shared("desktop");
    for computer in [&mut mini, &mut desktop] {
        computer.kill();
        computer.set("YAPPR_TEST_ENGINE_SECONDS", "15");
        computer.start();
    }
    let mut laptop = laptop(&[&mini, &desktop]);
    laptop.kill();
    laptop.set("YAPPR_TEST_ENGINE", "fail");
    laptop.start();
    laptop.until_status("Transcribes on desktop (connected)");
    laptop.dictate(0.6);
    wait(0.5);
    desktop.kill();
    wait(1.5);
    mini.kill();
    let kept = until("the kept recording", 10., || {
        laptop.history().pop().filter(|e| e.problem.is_some())
    });
    assert!(kept.has_recording && kept.text.is_none());
    let problem = kept.problem.unwrap();
    for name in ["desktop", "mini", "this laptop"] {
        assert!(problem.contains(name), "{problem}");
    }
    laptop.until_ready();
    assert_eq!(laptop.typed(), "");
}
