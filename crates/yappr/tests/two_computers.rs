//! Two or three copies of the program that only know each other through the
//! network.

mod common;

use common::{Computer, free_port, until, wait};
use std::fs;
use yappr_core::settings::{self, Numbers};

const FROM_DESKTOP: &str = "Words from desktop.";

fn desktop() -> Computer {
    let desktop = Computer::new("desktop").with_model();
    desktop.change_settings(&format!(
        "[computers]\nshare = true\nport = {}",
        free_port()
    ));
    desktop
}

fn code(server: &Computer) -> String {
    server.run(&["pair"]).lines().next().unwrap().to_owned()
}

/// A laptop without a model of its own, connected to the desktop.
fn connected(server: &Computer, name: &str) -> Computer {
    let mut laptop = Computer::new(name);
    laptop.start().run(&["pair", &code(server)]);
    laptop.until_status("Transcribes on desktop (connected)");
    laptop
}

#[test]
fn the_desktop_writes_what_the_laptop_hears() {
    let mut desktop = desktop();
    desktop.start();
    let laptop = connected(&desktop, "laptop");
    assert!(
        desktop
            .run(&["clients", "list"])
            .contains("laptop  connected")
    );
    laptop.dictate(1.);
    laptop.until_typed(FROM_DESKTOP);
    assert_eq!(laptop.history().len(), 1);

    assert_eq!(desktop.typed(), "");
    assert_eq!(desktop.history(), []);
    desktop.kill();
    assert_eq!(
        desktop.files_with("Words from"),
        [] as [std::path::PathBuf; 0],
        "nothing stays there"
    );
    assert!(!laptop.log().contains("Words from"));
}

#[test]
fn the_laptop_decides_how_its_text_comes_out() {
    let mut desktop = desktop();
    desktop.set("YAPPR_TEST_ENGINE", "Uh, words from Desktop.");
    desktop.change_settings("[output]\nletters = \"small\"\nspace_after = true");
    desktop.start();
    let mut laptop = Computer::new("laptop");
    laptop.settings(
        "setup_done = true\n[output]\nleave_out = true\nletters = \"capital_start\"\nfull_stop = \"never\"",
    );
    laptop.start().run(&["pair", &code(&desktop)]);
    laptop.until_status("Transcribes on desktop (connected)");
    laptop.dictate(1.);
    laptop.until_typed("Words from Desktop");
    let text = laptop.history().remove(0).text;
    assert_eq!(text.as_deref(), Some("Words from Desktop"));
}

#[test]
fn spoken_symbols_are_up_to_the_computer_that_writes() {
    let want = |computer: &Computer, on: bool| {
        let (mut settings, _) = settings::load(&computer.paths()).unwrap();
        settings.dictation.spoken_symbols = on;
        settings.dictation.numbers = if on {
            Numbers::Digits
        } else {
            Numbers::AsHeard
        };
        settings.save(&computer.paths().settings()).unwrap();
    };
    let said = "Look at slash home. We need three chairs.";
    let mut desktop = desktop();
    desktop.set("YAPPR_TEST_ENGINE", said);
    want(&desktop, true);
    desktop.start();
    let mut laptop = connected(&desktop, "laptop");
    laptop.dictate(0.6);
    laptop.until_typed(said);

    laptop.kill();
    want(&laptop, true);
    laptop
        .start()
        .until_status("Transcribes on desktop (connected)");
    laptop.dictate(0.6);
    laptop.until_typed(&format!("{said}Look at /home. We need 3 chairs."));
}

#[test]
fn codes_work_once() {
    let mut desktop = desktop();
    desktop.start();
    let code = code(&desktop);
    let mut first = Computer::new("laptop");
    first.start().run(&["pair", &code]);
    let mut second = Computer::new("other");
    let refused = second.start().refuse(&["pair", &code]);
    assert!(refused.contains("code"), "{refused}");
    second.refuse(&["pair", "yappr://nonsense"]);
    assert!(
        second
            .run(&["status"])
            .contains("Transcribes on this computer")
    );
}

#[test]
fn a_removed_computer_is_out_at_once() {
    let mut desktop = desktop();
    desktop.start();
    let laptop = connected(&desktop, "laptop");
    let token = fs::read_to_string(laptop.paths().identity().join("servers.json")).unwrap();
    let token: String = token
        .split("token\"")
        .nth(1)
        .unwrap()
        .split('"')
        .nth(1)
        .unwrap()
        .into();
    assert!(
        token.len() > 20 && desktop.files_with(&token).is_empty(),
        "only a hash is there"
    );

    desktop.run(&["clients", "revoke", "laptop"]);
    laptop.until_status("refuses this computer");
    laptop.dictate(0.6);
    until("the kept recording", 10., || {
        laptop.history().pop().filter(|e| e.problem.is_some())
    });
    assert_eq!(laptop.typed(), "");
}

#[test]
fn a_different_certificate_is_refused() {
    let mut desktop = desktop();
    desktop.start();
    let laptop = connected(&desktop, "laptop");
    desktop.kill();
    let identity = desktop.paths().identity();
    for file in fs::read_dir(&identity).unwrap().map(|f| f.unwrap().path()) {
        if !file.ends_with("clients.json") {
            fs::remove_file(file).unwrap();
        }
    }
    desktop.start();
    laptop.until_status("different certificate");
}

#[test]
fn a_laptop_with_its_own_model_steps_in() {
    let mut desktop = desktop();
    desktop.start();
    let mut laptop = Computer::new("laptop").with_model();
    laptop.start().run(&["pair", &code(&desktop)]);
    laptop.until_status("(connected)");
    desktop.kill();
    laptop.dictate(0.6);
    laptop.until_typed("Words from laptop.");
    desktop.start();
    laptop.until_status("(connected)");
    laptop.dictate(0.6);
    laptop.until_typed("Words from laptop. Words from desktop.");
}

#[test]
fn without_a_model_the_recording_waits() {
    let mut desktop = desktop();
    desktop.start();
    let laptop = connected(&desktop, "laptop");
    desktop.kill();
    laptop.dictate(0.6);
    let kept = until("the kept recording", 10., || laptop.history().pop());
    assert!(kept.problem.is_some() && kept.has_recording);
    laptop.until_ready();
    assert_eq!(laptop.typed(), "");
}

#[test]
fn a_restart_while_recording_changes_nothing() {
    let mut desktop = desktop();
    desktop.start();
    let laptop = connected(&desktop, "laptop");
    laptop.run(&["start"]);
    wait(0.5);
    desktop.kill();
    wait(0.3);
    desktop.start();
    wait(1.5);
    laptop.run(&["stop"]);
    laptop.until_typed(FROM_DESKTOP);
    wait(1.);
    assert_eq!(laptop.typed(), FROM_DESKTOP, "only once");
}

#[test]
fn a_restart_while_transcribing_still_inserts_once() {
    let mut desktop = desktop();
    desktop.set("YAPPR_TEST_ENGINE_SECONDS", "1.5");
    desktop.start();
    let laptop = connected(&desktop, "laptop");
    laptop.dictate(0.8);
    wait(0.5);
    desktop.kill();
    desktop.start();
    laptop.until_typed(FROM_DESKTOP);
    wait(2.);
    assert_eq!(laptop.typed(), FROM_DESKTOP, "only once");
}

#[test]
fn cancelling_reaches_the_desktop() {
    let mut desktop = desktop();
    desktop.set("YAPPR_TEST_ENGINE_SECONDS", "8");
    desktop.start();
    let laptop = connected(&desktop, "laptop");
    let other = connected(&desktop, "other-laptop");
    laptop.dictate(0.6);
    wait(0.4);
    laptop.run(&["cancel"]);
    laptop.until_ready();
    // The next one doesn't have to wait for the cancelled eight seconds.
    let started = std::time::Instant::now();
    other.dictate(0.5);
    other.until_typed(FROM_DESKTOP);
    assert!(
        started.elapsed().as_secs_f64() < 11.,
        "{:?}",
        started.elapsed()
    );
    assert_eq!(laptop.typed(), "");
}

#[test]
fn everyone_can_talk_at_once() {
    let mut desktop = desktop();
    desktop.set("YAPPR_TEST_ENGINE_SECONDS", "0.4");
    desktop.start();
    let laptops = [
        connected(&desktop, "laptop"),
        connected(&desktop, "other-laptop"),
    ];
    let everyone = [&desktop, &laptops[0], &laptops[1]];
    everyone.iter().for_each(|c| _ = c.run(&["start"]));
    wait(0.8);
    everyone.iter().for_each(|c| _ = c.run(&["stop"]));
    everyone.iter().for_each(|c| c.until_typed(FROM_DESKTOP));
    assert_eq!(desktop.history().len(), 1, "only its own");
}

#[test]
#[ignore = "needs YAPPR_TEST_MODELS, a folder for models"]
fn real_speech_is_understood_on_the_other_computer() {
    let mut desktop = Computer::new("desktop").with_real_model();
    desktop.change_settings(&format!(
        "[computers]\nshare = true\nport = {}",
        free_port()
    ));
    desktop.start();
    let laptop = connected(&desktop, "laptop");
    laptop.dictate(4.);
    let released = std::time::Instant::now();
    let text = until("the words", 60., || {
        Some(laptop.typed()).filter(|t| !t.is_empty())
    });
    println!("text after {:.2} s", released.elapsed().as_secs_f64());
    assert!(text.to_lowercase().contains("fellow americans"), "{text}");
    desktop.kill();
    assert!(desktop.files_with("Americans").is_empty());
}
