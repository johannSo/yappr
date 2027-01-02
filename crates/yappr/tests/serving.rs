//! Only sharing, without a desktop, as in the container.

mod common;

use common::{Computer, MODEL, free_port, until, wait};
use std::time::{Duration, Instant};
use yappr_link::code::Code;

const FROM_SERVER: &str = "Words from server.";

/// Nobody has turned on sharing there yet.
fn server() -> (Computer, u16) {
    let server = Computer::new("server").with_model();
    let port = free_port();
    server.change_settings(&format!("[computers]\nport = {port}"));
    (server, port)
}

fn code(server: &Computer) -> String {
    server.run(&["pair"]).lines().next().unwrap().to_owned()
}

fn paired(server: &Computer) -> Computer {
    let mut laptop = Computer::new("laptop");
    laptop.start().run(&["pair", &code(server)]);
    laptop.until_status("Transcribes on server (connected)");
    laptop
}

#[test]
fn it_serves_until_it_is_stopped_and_knows_everyone_afterwards() {
    let (mut server, _) = server();
    server.serve();
    let laptop = paired(&server);
    laptop.dictate(0.6);
    laptop.until_typed(FROM_SERVER);

    assert!(server.terminate(), "it ends well");
    laptop.until_status("Transcribes on server (off)");
    server.serve();
    laptop.until_status("Transcribes on server (connected)");
    laptop.dictate(0.6);
    laptop.until_typed(&format!("{FROM_SERVER} {FROM_SERVER}"));
    server.run(&["quit"]);
    assert!(server.wait_for_exit());

    let log = server.log();
    assert!(log.contains("1 paired"), "{log}");
    assert!(!log.contains("Words from") && !log.contains("yappr://"));
}

#[test]
fn it_stops_quickly_even_while_transcribing() {
    let (mut server, _) = server();
    server.set("YAPPR_TEST_ENGINE_SECONDS", "30");
    server.serve();
    let laptop = paired(&server);
    laptop.dictate(0.6);
    laptop.until_status("transcribing");
    wait(0.3);
    let asked = Instant::now();
    assert!(server.terminate());
    assert!(asked.elapsed() < Duration::from_secs(2));

    // What was said isn't lost with it.
    server.set("YAPPR_TEST_ENGINE_SECONDS", "0.05");
    server.serve();
    laptop.until_typed(FROM_SERVER);
}

#[test]
fn its_health_says_whether_others_can_use_it() {
    let (mut server, port) = server();
    assert!(server.refuse(&["status", "--shared"]).contains("running"));
    server.start();
    assert!(server.refuse(&["status", "--shared"]).contains("off"));
    server.kill();
    server.serve();
    until("the server to be ready", 10., || {
        let out = server.try_run(&["status", "--shared"]);
        out.status.success().then_some(())
    });
    assert!(server.terminate());

    // Someone else has the port.
    let _taken = std::net::TcpListener::bind(("0.0.0.0", port)).unwrap();
    let why = server.refuse(&["serve", "--foreground"]);
    assert!(why.contains("sharing doesn't work"), "{why}");
}

#[test]
fn only_one_uses_the_files() {
    let (mut server, _) = server();
    server.serve();
    let why = server.refuse(&["serve", "--foreground"]);
    assert!(why.contains("already running"), "{why}");
    server.run(&["status"]);
}

#[test]
fn the_code_leads_to_the_address_someone_gave() {
    let (mut server, port) = server();
    server.set("YAPPR_ADDRESS", "192.168.77.5:8000");
    server.serve();
    let read = Code::parse(&code(&server)).unwrap();
    assert_eq!(read.addresses, ["192.168.77.5:8000"]);
    assert!(server.terminate());

    server.set("YAPPR_ADDRESS", "192.168.77.5");
    server.serve();
    let read = Code::parse(&code(&server)).unwrap();
    assert_eq!(read.addresses, [format!("192.168.77.5:{port}")]);
    assert!(server.terminate());

    server.set("YAPPR_ADDRESS", "localhost");
    let why = server.refuse(&["serve", "--foreground"]);
    assert!(why.contains("YAPPR_ADDRESS"), "{why}");
}

#[test]
fn a_phone_gets_the_code_as_a_picture() {
    let (mut server, _) = server();
    server.serve();
    let answer = server.run(&["pair", "--qr"]);
    assert!(answer.contains('▀') && answer.contains("yappr://"));
    // The same one, until it was used.
    assert!(answer.contains(&code(&server)));
}

#[test]
fn in_a_container_it_says_how_to_update() {
    let (mut server, _) = server();
    server.set("YAPPR_CONTAINER", "1");
    server.serve();
    let why = server.refuse(&["update"]);
    assert!(why.contains("new image"), "{why}");
}

#[test]
fn without_a_model_the_log_says_what_to_do() {
    let mut server = Computer::new("server");
    server.settings(&format!("[computers]\nport = {}", free_port()));
    server.serve();
    until("the hint", 10., || {
        let log = server.log();
        log.contains("yappr models install").then_some(())
    });
    assert!(!server.run(&["status"]).contains(MODEL));
}

/// The engine is C++ and doesn't like being tidied up while it computes.
#[test]
#[ignore = "needs YAPPR_TEST_MODELS, a folder for models"]
fn it_ends_well_in_the_middle_of_real_work() {
    let mut server = Computer::new("server").with_real_model();
    server.change_settings(&format!("[computers]\nport = {}", free_port()));
    server.serve();
    let laptop = paired(&server);
    for round in 0..20 {
        laptop.run(&["start"]);
        laptop.until_status("recording");
        wait(3.);
        laptop.run(&["stop"]);
        wait(0.03 * f64::from(round));
        assert!(server.terminate(), "round {round}");
        server.serve();
        laptop.until_ready();
    }
    let heard = laptop.typed().to_lowercase();
    assert_eq!(heard.matches("fellow americans").count(), 20, "{heard}");
}
