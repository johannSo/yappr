//! Texts on their way through the user's own programs, in the finished program.

mod common;

use common::{Computer, free_port, until, wait, write_program};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};
use yappr_link::protocol::Typing;
use yappr_phone::{Ended, Event, Phone, Place, State, To};

const WORDS: &str = "Words from laptop. ";

fn add(c: &Computer, name: &str, script: &str) {
    let folder = c.paths().plugins();
    fs::create_dir_all(&folder).unwrap();
    write_program(&folder.join(name), &format!("#!/bin/sh\n{script}\n"));
}

/// Has to come before other tables.
fn switch_on(c: &Computer, names: &[&str]) {
    c.change_settings(&format!("[plugins]\non = {names:?}"));
}

fn laptop(names: &[&str]) -> Computer {
    let c = Computer::new("laptop").with_model();
    switch_on(&c, names);
    c
}

fn is_running(number: &str) -> bool {
    // What has ended counts, even if nobody has asked how.
    fs::read_to_string(format!("/proc/{number}/stat"))
        .is_ok_and(|s| !s.rsplit(") ").next().unwrap().starts_with('Z'))
}

#[test]
fn a_dictation_goes_through_the_plugins_in_their_order() {
    let mut c = laptop(&["shout", "ask"]);
    add(&c, "shout", "tr a-z A-Z");
    add(
        &c,
        "ask",
        "sed 's/LAPTOP\\./laptop, \"$YAPPR_LANGUAGES\"?/'",
    );
    c.start().dictate(0.6);
    c.until_typed("WORDS FROM laptop, \"$YAPPR_LANGUAGES\"?");
    let entry = c.history().remove(0);
    assert_eq!(
        entry.text.as_deref(),
        Some("WORDS FROM laptop, \"$YAPPR_LANGUAGES\"? ")
    );
    assert_eq!(entry.original.as_deref(), Some(WORDS));
    assert!(!c.log().to_lowercase().contains("words from"));
}

#[test]
fn a_new_plugin_is_off() {
    let mut c = Computer::new("laptop").with_model();
    add(&c, "shout", "touch ran; tr a-z A-Z");
    c.start().dictate(0.6);
    c.until_typed(WORDS.trim());
    assert!(!c.paths().plugins().join("ran").exists());
    assert_eq!(c.history()[0].original, None);
}

#[test]
fn the_folder_for_plugins_is_there_from_the_start() {
    let mut c = Computer::new("laptop").with_model();
    c.start();
    assert!(c.paths().plugins().is_dir());
}

#[test]
fn whatever_a_plugin_does_the_text_arrives() {
    let bad = [
        ("missing", None),
        ("not-executable", Some("cat")),
        ("no-first-line", Some("cat")),
        ("silent", Some("cat >/dev/null")),
        ("crash", Some("cat; kill -SEGV $$")),
        ("error", Some("cat; cat >&2; exit 1")),
        ("garbage", Some("cat; printf '\\377\\000'")),
        ("endless", Some("yes \"$(cat)\"")),
        ("deaf", Some("exec <&-; exit 7")),
    ];
    let mut names: Vec<_> = bad.iter().map(|(name, _)| *name).collect();
    names.push("good");
    let mut c = laptop(&names);
    for (name, script) in bad {
        if let Some(script) = script {
            add(&c, name, script);
        }
    }
    let folder = c.paths().plugins();
    fs::write(folder.join("not-executable"), "#!/bin/sh\ncat\n").unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o644);
    fs::set_permissions(folder.join("not-executable"), mode).unwrap();
    write_program(&folder.join("no-first-line"), "cat\n");
    add(&c, "good", "sed 's/Words/All words/'");
    c.start().dictate(0.6);
    c.until_typed("All words from laptop.");
    let log = c.log();
    for (name, _) in bad {
        assert!(log.contains(&format!("the plugin {name} ")), "{name}");
    }
    assert!(!log.contains("the plugin good"));
    assert!(!log.to_lowercase().contains("words from"));
}

#[test]
fn a_hanging_plugin_is_given_up_with_everything_it_started() {
    let mut c = laptop(&["hang"]);
    add(
        &c,
        "hang",
        "echo $$ >>list; setsid sh -c 'echo $$ >>list; sleep 100' & sleep 100",
    );
    c.start().dictate(0.6);
    let started = Instant::now();
    c.until_status("transcribing");
    // Nobody else has to wait for it.
    c.run(&["status"]);
    assert!(started.elapsed() < Duration::from_secs(4));
    c.until_typed(WORDS.trim());
    let list = fs::read_to_string(c.paths().plugins().join("list")).unwrap();
    assert_eq!(list.lines().count(), 2);
    assert!(list.lines().all(|number| !is_running(number)));
}

/// Until the plugin has written its number.
fn number(c: &Computer) -> String {
    until("the plugin to start", 10., || {
        let number = fs::read_to_string(c.paths().plugins().join("list")).ok()?;
        number.ends_with('\n').then(|| number.trim().to_owned())
    })
}

#[test]
fn cancelling_stops_a_plugin() {
    let mut c = laptop(&["hang"]);
    add(&c, "hang", "echo $$ >list; exec sleep 100");
    c.start().dictate(0.6);
    let number = number(&c);
    c.run(&["cancel"]);
    c.until_ready();
    until("the plugin to end", 3., || {
        (!is_running(&number)).then_some(())
    });
    wait(0.3);
    assert_eq!((c.typed(), c.history().len()), (String::new(), 0));
}

#[test]
fn quitting_stops_a_plugin_and_keeps_the_text() {
    let mut c = laptop(&["hang"]);
    add(&c, "hang", "echo $$ >list; exec sleep 100");
    c.start().dictate(0.6);
    let number = number(&c);
    c.run(&["quit"]);
    assert!(c.wait_for_exit());
    assert!(!is_running(&number));
    assert_eq!(c.typed(), "");
    assert_eq!(c.history()[0].text.as_deref(), Some(WORDS));
}

#[test]
fn talking_again_while_a_plugin_works_keeps_the_order() {
    let mut c = laptop(&["count"]);
    add(
        &c,
        "count",
        "sleep 0.5; echo x >>runs; echo \"$(wc -l <runs) \"",
    );
    c.start();
    for _ in 0..3 {
        c.dictate(0.4);
    }
    // Each text once, one after another.
    c.until_typed("1 2 3");
}

#[test]
fn line_breaks_are_never_typed() {
    let mut c = laptop(&["lines"]);
    add(&c, "lines", "printf 'one\\n\\ntwo\\tthree\\r\\n'");
    c.start().dictate(0.6);
    c.until_typed("one two three");
    // Word for word in the history.
    assert_eq!(c.history()[0].text.as_deref(), Some("one\n\ntwo\tthree"));
}

#[test]
fn a_plugin_that_changes_nothing_leaves_no_trace() {
    let mut c = laptop(&["same"]);
    add(&c, "same", "cat");
    c.start().dictate(0.6);
    c.until_typed(WORDS.trim());
    assert_eq!(c.history()[0].original, None, "it changed nothing");
    assert!(!c.log().contains("the plugin"));
}

#[test]
fn the_examples_work() {
    let mut c = laptop(&["no-fillers.py", "no-full-stop.sh"]);
    c.set("YAPPR_TEST_ENGINE", "Um, I think, uh, we should go.");
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins");
    for example in fs::read_dir(examples).unwrap() {
        let example = example.unwrap().path();
        let name = example.file_name().unwrap();
        fs::create_dir_all(c.paths().plugins()).unwrap();
        write_program(
            &c.paths().plugins().join(name),
            &fs::read_to_string(&example).unwrap(),
        );
    }
    c.start().dictate(0.6);
    c.until_typed("I think we should go");
    assert!(!c.log().contains("the plugin"), "{}", c.log());
}

fn sharing(c: &Computer) {
    c.change_settings(&format!(
        "[computers]\nshare = true\nport = {}",
        free_port()
    ));
}

#[test]
fn only_the_computer_that_was_spoken_to_runs_its_plugins() {
    let mut desktop = Computer::new("desktop").with_model();
    switch_on(&desktop, &["mark"]);
    sharing(&desktop);
    add(&desktop, "mark", "touch ran; sed 's/$/desktop/'");
    desktop.start();
    let mut laptop = laptop(&["mark"]);
    add(&laptop, "mark", "echo x >>runs; sed 's/$/(laptop)/'");
    let code = desktop.run(&["pair"]).lines().next().unwrap().to_owned();
    laptop.start().run(&["pair", &code]);
    laptop.until_status("(connected)");
    laptop.dictate(0.8);
    laptop.until_typed("Words from desktop. (laptop)");
    let runs = fs::read_to_string(laptop.paths().plugins().join("runs")).unwrap();
    assert_eq!(runs, "x\n");
    assert!(!desktop.paths().plugins().join("ran").exists());
}

#[test]
fn a_phone_gets_plugins_only_for_what_is_typed_here() {
    let mut desktop = Computer::new("desktop").with_model();
    switch_on(&desktop, &["mark"]);
    sharing(&desktop);
    add(&desktop, "mark", "echo x >>runs; cat; printf '\\nmore'");
    desktop.start();
    let phone = Phone::open(&desktop.root.join("phone"), "Pixel").unwrap();
    let (tell, events) = std::sync::mpsc::channel();
    let tell = std::sync::Mutex::new(tell);
    phone.watch(move |e| {
        let _ = tell.lock().unwrap().send(e.clone());
    });
    let code = desktop.run(&["pair"]).lines().next().unwrap().to_owned();
    phone.pair(&code).unwrap();
    phone.enter(Place::App);
    until("the connection", 20., || {
        (phone.snapshot().chosen()?.link == State::Connected).then_some(())
    });
    desktop.run(&["clients", "typing", "Pixel", "on"]);
    until("the permission", 10., || {
        (phone.snapshot().chosen()?.typing == Typing::Allowed).then_some(())
    });
    let dictate = |to| {
        let id = phone.start(Place::App, to, false).unwrap();
        let sound: Vec<u8> = (0..1600)
            .flat_map(|n| (((n as f32 * 0.2).sin() * 8000.) as i16).to_le_bytes())
            .collect();
        for _ in 0..10 {
            phone.audio(id, &sound);
            wait(0.01);
        }
        phone.stop(id);
    };
    let next = || events.recv_timeout(Duration::from_secs(20)).unwrap();
    let runs = desktop.paths().plugins().join("runs");

    dictate(To::Phone);
    let text = loop {
        if let Event::Text { text, .. } = next() {
            break text;
        }
    };
    assert_eq!(text, "Words from desktop.");
    assert!(!runs.exists());

    dictate(To::Computer);
    let how = loop {
        if let Event::There { how, .. } = next() {
            break how;
        }
    };
    assert_eq!(how, Ended::Typed);
    assert_eq!(desktop.typed(), "Words from desktop. more");
    assert_eq!(fs::read_to_string(runs).unwrap(), "x\n");
    assert!(desktop.history().is_empty());
}
