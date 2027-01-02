//! The finished program, driven by its commands, without a screen.

mod common;

use common::{Computer, until, wait};
use std::{fs, os::unix::fs::PermissionsExt, os::unix::net::UnixListener};

#[test]
fn speaking_types_the_words() {
    let mut c = Computer::new("laptop").with_model();
    c.start().dictate(0.8);
    c.until_typed("Words from laptop.");
    assert_eq!(c.history()[0].text.as_deref(), Some("Words from laptop. "));
    assert!(c.history()[0].has_recording);

    c.run(&["toggle"]);
    c.until_status("recording");
    wait(0.5);
    c.run(&["--toggle"]);
    c.until_typed("Words from laptop. Words from laptop.");

    for file in c.files_with("Words from laptop") {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            name == "typed.txt" || name.starts_with("yappr.db"),
            "{name}"
        );
    }
    assert!(
        !c.log().contains("Words from"),
        "words never go into the log"
    );
    c.run(&["quit"]);
    assert!(c.wait_for_exit());
    assert!(c.refuse(&["start"]).contains("isn't running"));
}

/// The engine writes along, but only the whole text ever leaves the program.
#[test]
fn unfinished_words_stay_in_the_program() {
    let mut c = Computer::new("laptop").with_live_model();
    c.set("YAPPR_TEST_ENGINE", "Ask not what your country. ");
    c.start().dictate(2.5);
    c.until_typed("Ask not what your country.");
    assert!(c.log().contains("live text begins"), "{}", c.log());
    assert_eq!(c.history().len(), 1);
    for file in c.files_with("Ask not") {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let known = name == "typed.txt" || name.starts_with("yappr.db");
        assert!(known, "{name}");
    }
    assert!(!c.log().contains("Ask"), "words never go into the log");
}

#[test]
fn a_text_comes_out_the_way_you_like_it() {
    let mut c = Computer::new("laptop").with_model();
    c.set("YAPPR_TEST_ENGINE", "um, Words from, uh, Berlin");
    c.change_settings(
        "[output]\nleave_out = true\nletters = \"small\"\nfull_stop = \"always\"\nspace_after = true",
    );
    c.start().dictate(0.6);
    c.until_typed("words from berlin.");
    c.dictate(0.6);
    c.until_typed("words from berlin. words from berlin.");
    let typed = fs::read_to_string(c.root.join("typed.txt")).unwrap();
    assert!(typed.ends_with(". "), "“{typed}” needs its space");
    // The history has what was written.
    let text = c.history().remove(0).text;
    assert_eq!(text.as_deref(), Some("words from berlin. "));
}

#[test]
fn spoken_symbols_and_numbers_are_written_once_they_are_wanted() {
    let said = "Write to Joni at sign example dot com. New line. We need twenty-three chairs. ";
    let mut c = Computer::new("laptop").with_model();
    c.set("YAPPR_TEST_ENGINE", said);
    c.start().dictate(0.6);
    c.until_typed(said.trim());
    c.kill();

    fs::remove_file(c.root.join("typed.txt")).unwrap();
    c.change_settings("[dictation]\nspoken_symbols = true\nnumbers = \"digits\"");
    c.start().dictate(0.6);
    let written = "Write to joni@example.com.\nWe need 23 chairs.";
    c.until_typed(written);
    let newest = c.history().remove(0).text.unwrap();
    assert_eq!(newest.trim(), written, "the history has what was typed");
}

#[test]
fn a_script_of_your_own_gets_the_words() {
    let mut c = Computer::new("laptop").with_model();
    let bin = c.root.join("bin");
    fs::create_dir(&bin).unwrap();
    // Instead of the real clipboard.
    let folder = c.root.display();
    let copy = format!("#!/bin/sh\ncat > '{folder}/copied.txt'\n");
    common::write_program(&bin.join("wl-copy"), &copy);
    let mine = format!("#!/bin/sh\n[ $# = 0 ] && cat >> '{folder}/typed.txt'\n");
    common::write_program(&c.root.join("home/mine"), &mine);
    c.set("PATH", format!("{}:/usr/bin:/bin", bin.display()));
    c.unset("YAPPR_TEST_OUTPUT");
    c.change_settings("[dictation]\ninsert = \"script\"\nscript = \"~/mine\"");
    c.start().dictate(0.6);
    c.until_typed("Words from laptop.");
    assert!(!c.root.join("copied.txt").exists());

    fs::remove_file(c.root.join("home/mine")).unwrap();
    c.dictate(0.6);
    let copied = || fs::read_to_string(c.root.join("copied.txt")).ok();
    let copied = until("the words on the clipboard", 20., || {
        copied().filter(|words| !words.is_empty())
    });
    assert_eq!(copied.trim_end(), "Words from laptop.");
    assert_eq!(c.typed(), "Words from laptop.");
    assert!(!c.log().contains("Words from"));
}

#[test]
fn only_this_user_can_read_the_files() {
    let mut c = Computer::new("laptop").with_model();
    c.start().dictate(0.6);
    c.until_typed("Words from laptop.");
    fn look(dir: &std::path::Path) {
        assert_eq!(
            fs::metadata(dir).unwrap().permissions().mode() & 0o777,
            0o700,
            "{dir:?}"
        );
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                look(&path);
            } else if path.extension().is_none_or(|e| e != "gguf")
                && !path.ends_with("settings.toml")
            {
                let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
                assert_eq!(mode, 0o600, "{path:?}");
            }
        }
    }
    look(&c.paths().data);
    look(&c.paths().config);
    let socket = fs::metadata(c.paths().socket()).unwrap();
    assert_eq!(socket.permissions().mode() & 0o077, 0);
}

#[test]
fn quick_taps_never_leave_it_recording() {
    let mut c = Computer::new("laptop").with_model();
    c.start();
    for _ in 0..8 {
        c.run(&["start"]);
        c.run(&["stop"]);
    }
    c.until_ready();
    assert_eq!(c.typed(), "");
    c.run(&["start"]);
    c.run(&["start"]);
    c.run(&["start"]);
    wait(0.5);
    c.run(&["stop"]);
    c.until_typed("Words from laptop.");
}

#[test]
fn cancelling_inserts_nothing() {
    let mut c = Computer::new("laptop").with_model();
    c.set("YAPPR_TEST_ENGINE_SECONDS", "3");
    c.start().run(&["start"]);
    wait(0.5);
    c.run(&["cancel"]);
    c.until_ready();
    c.dictate(0.5);
    c.until_status("transcribing");
    c.run(&["--cancel"]);
    c.until_ready();
    wait(0.3);
    assert_eq!(c.typed(), "");
    assert_eq!(c.history(), []);
}

#[test]
fn talking_again_right_away_keeps_the_order() {
    let mut c = Computer::new("laptop").with_model();
    c.set("YAPPR_TEST_ENGINE_SECONDS", "0.7");
    c.start();
    for _ in 0..3 {
        c.dictate(0.4);
    }
    c.until_typed("Words from laptop. Words from laptop. Words from laptop.");
}

#[test]
fn a_crash_leaves_nothing_in_the_way() {
    let mut c = Computer::new("laptop").with_model();
    c.start();
    c.kill();
    assert!(c.paths().socket().exists());
    c.start().dictate(0.5);
    c.until_typed("Words from laptop.");
    let second = c.try_run(&["--background"]);
    assert!(second.status.success(), "a second one has nothing to do");
}

#[test]
fn what_was_said_survives_the_end_of_the_program() {
    let mut c = Computer::new("laptop").with_model();
    c.set("YAPPR_TEST_ENGINE_SECONDS", "30");
    // While someone speaks, and then while the engine works on it.
    for (count, stops) in [(1, false), (2, true)] {
        c.start().run(&["start"]);
        c.until_status("recording");
        wait(0.8);
        if stops {
            c.run(&["stop"]);
            c.until_status("transcribing");
        }
        c.kill();
        c.start();
        assert_eq!(c.history().len(), count);
        c.kill();
    }
    c.start().run(&["start"]);
    c.until_status("recording");
    wait(0.8);
    c.run(&["quit"]);
    assert!(c.wait_for_exit());
    c.start();
    let kept = c.history();
    assert_eq!(kept.len(), 3);
    for entry in kept {
        assert!(entry.has_recording && entry.problem.is_some(), "{entry:?}");
    }
    assert_eq!(c.typed(), "");
}

#[test]
fn a_pulled_microphone_keeps_what_was_said() {
    let mut c = Computer::new("laptop").with_model();
    let clip = c.root.join("clip-unplugged.wav");
    let pcm = yappr_core::audio::read_wav(&common::speech("jfk.wav")).unwrap();
    yappr_core::audio::write_wav(&clip, &pcm[..16_000]).unwrap();
    c.set("YAPPR_TEST_MICROPHONE", clip.display().to_string());
    c.start().run(&["start"]);
    c.until_typed("Words from laptop.");
}

#[test]
fn silence_types_nothing() {
    let mut c = Computer::new("laptop").with_model();
    let clip = c.root.join("silence.wav");
    yappr_core::audio::write_wav(&clip, &[0.; 16_000]).unwrap();
    c.set("YAPPR_TEST_MICROPHONE", clip.display().to_string());
    c.start().dictate(0.8);
    c.until_ready();
    wait(0.3);
    assert_eq!(c.typed(), "");
    assert_eq!(c.history(), []);
}

#[test]
fn recordings_end_by_themselves() {
    let mut c = Computer::new("laptop").with_model();
    c.change_settings("[dictation]\nmax_seconds = 1");
    c.start().run(&["start"]);
    c.until_typed("Words from laptop.");
}

#[test]
fn a_failed_dictation_is_kept_until_it_works() {
    let mut c = Computer::new("laptop").with_model();
    c.set("YAPPR_TEST_ENGINE", "fail");
    c.change_settings("[dictation]\nkeep_history = false");
    c.start().dictate(0.6);
    let entry = until("the failed dictation", 10., || c.history().pop());
    assert!(entry.problem.is_some() && entry.has_recording);
    assert_eq!(c.typed(), "");
}

#[test]
fn the_old_app_is_noticed_and_its_settings_move_in() {
    let mut c = Computer::new("laptop").with_model();
    fs::remove_file(c.paths().settings()).unwrap();
    let old = c.paths().old_settings()[0].clone();
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    fs::write(
        &old,
        "[audio]\nmax_seconds = 77\n[vocabulary]\nterms = [\"Laptopia\"]\n",
    )
    .unwrap();
    let _old_app = UnixListener::bind(c.paths().old_socket()).unwrap();
    assert!(c.refuse(&["start"]).contains("old Yappr is still running"));
    c.start();
    assert!(c.run(&["status"]).contains("old Yappr is still running"));
    let settings = fs::read_to_string(c.paths().settings()).unwrap();
    assert!(
        settings.contains("max_seconds = 77") && settings.contains("Laptopia"),
        "{settings}"
    );
    let backups = fs::read_dir(old.parent().unwrap()).unwrap().count();
    assert!(backups >= 1, "the old file is still there");
}

#[test]
fn mistakes_are_explained() {
    let mut c = Computer::new("laptop");
    c.settings("setup_done = true\nlanguages = [\"en\"]");
    assert!(c.refuse(&["dance"]).contains("isn't a command"));
    c.start();
    assert_eq!(c.run(&["models"]), "No models are installed.");
    assert!(
        c.refuse(&["models", "install", "nonsense"])
            .contains("no model called")
    );
    assert!(
        c.refuse(&["models", "use", common::MODEL])
            .contains("isn't installed")
    );
    assert!(c.refuse(&["pair"]).contains("sharing is off"));
    assert!(
        c.refuse(&["clients", "revoke", "desktop"])
            .contains("no paired computer")
    );
    // Without a model there is nobody to understand it. It isn't lost.
    c.dictate(0.6);
    until("the recording", 10., || {
        c.history().pop().filter(|e| e.problem.is_some())
    });
}

#[test]
#[ignore = "needs YAPPR_TEST_MODELS, a folder for models"]
fn a_real_model_understands_real_speech() {
    let mut c = Computer::new("laptop").with_real_model();
    c.start().dictate(4.);
    let text = until("the words", 60., || {
        Some(c.typed()).filter(|t| !t.is_empty())
    });
    assert!(text.to_lowercase().contains("fellow americans"), "{text}");
    let unpacked = c.paths().data.join("vad/silero-vad-v6.2.gguf");
    let mode = fs::metadata(unpacked).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    let file = common::speech("jfk.wav").display().to_string();
    let text = c.run(&["transcribe", &file, "--model", common::MODEL]);
    assert!(
        text.contains("ask what you can do for your country"),
        "{text}"
    );
    for name in [
        "whatsapp.ogg",
        "vorbis.ogg",
        "speech.mp3",
        "speech.m4a",
        "lossless.m4a",
        "speech.aac",
        "speech.flac",
        "speech.wav",
    ] {
        let file = common::voice_file(name).display().to_string();
        let text = c.run(&["transcribe", &file, "--model", common::MODEL]);
        // One of them sounds like a telephone, and this model is tiny.
        assert!(text.contains("fellow America"), "{name}: {text}");
    }
}

#[test]
fn a_file_that_cant_be_transcribed_says_why() {
    let c = Computer::new("laptop").with_model();
    for (file, why) in [
        (env!("CARGO_MANIFEST_PATH"), "can’t read this kind of file"),
        ("/nowhere/voice.ogg", "can’t be opened"),
    ] {
        let said = c.refuse(&["transcribe", file]);
        assert!(said.contains(file) && said.contains(why), "{said}");
    }
}

#[test]
#[ignore = "needs YAPPR_TEST_MODELS, a folder for models"]
fn a_model_is_downloaded_checked_used_and_deleted() {
    use std::io::{Read, Write};
    let bytes = fs::read(common::real_models().join("whisper-tiny.en-Q8_0.gguf")).unwrap();
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", server.local_addr().unwrap());
    std::thread::spawn(move || {
        // The first one arrives damaged.
        for (n, stream) in server.incoming().enumerate() {
            let mut stream = stream.unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let mut body = bytes.clone();
            if n == 0 {
                body[1_000_000] ^= 1;
            }
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream
                .write_all(head.as_bytes())
                .and_then(|()| stream.write_all(&body));
        }
    });
    let mut c = Computer::new("laptop").with_real_engine();
    c.settings("setup_done = true\nlanguages = [\"en\"]");
    c.set("YAPPR_TEST_MODEL_HOST", address);
    c.start();
    let damaged = c.refuse(&["models", "install", common::MODEL]);
    assert!(
        damaged.contains("damaged") || damaged.contains("check"),
        "{damaged}"
    );
    assert_eq!(c.run(&["models"]), "No models are installed.");
    c.run(&["models", "install", common::MODEL]);
    assert!(c.run(&["models"]).contains(common::MODEL));
    c.run(&["models", "use", common::MODEL]);
    c.dictate(3.);
    until("the words", 60., || (!c.typed().is_empty()).then_some(()));
    c.run(&["models", "remove", common::MODEL]);
    assert_eq!(c.run(&["models"]), "No models are installed.");
}
