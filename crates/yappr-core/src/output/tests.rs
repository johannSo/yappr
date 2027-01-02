use super::*;
use crate::settings::{Numbers, Output, Replacement};

fn both() -> Settings {
    Settings {
        languages: vec!["en".into(), "de".into()],
        ..Settings::default()
    }
}

fn with(change: impl FnOnce(&mut Output)) -> Settings {
    let mut settings = both();
    change(&mut settings.output);
    settings
}

#[track_caller]
fn check(settings: &Settings, cases: &[(&str, &str)]) {
    for (heard, written) in cases {
        assert_eq!(shape(settings, heard), *written, "{heard}");
    }
}

fn without_fillers() -> Settings {
    with(|o| o.leave_out = true)
}

/// What people really dictate. None of it has a word to leave out.
const ORDINARY: &[&str] = &[
    "I'll be there at 10:30, can you wait?",
    "He was rushed to the ER, and I'm at the UM campus.",
    "The umbrella is under the drum; the thumb hurts.",
    "To err is human.",
    "Uh-huh, that's right. \"Really?\" she asked – and left …",
    "Say \"um\" less often. The word (uh) isn't one.",
    "Write to joni@example.com or see https://um.example/Uh.\n\nThanks,\nJoni",
    "Wir treffen uns um acht am Bahnhof, um dort Kaffee zu trinken.",
    "Um 8 Uhr geht's los.",
    "Um acht.",
    "Es geht um die Wurst, und er weiß es.",
    "Er kommt später. Um ehrlich zu sein, glaube ich ihm nicht.",
    "Um- und Ausbau des Hauses kosten ca. um die 3.000 €.",
    "Ich kümmere mich um das Meeting und die To-dos.",
    "Er ging, um, wie er sagte, Brot zu kaufen.",
    "Tom zog um. Die Angst geht um. Jetzt arbeitet er.",
    "Babys fallen oft um, Kinder manchmal.",
    "Das Ohmsche Gesetz, die Uhr und das Ehepaar.",
    "Eu quero um café e um pão.",
];

#[test]
fn nothing_changes_until_someone_wants_it() {
    for text in ORDINARY {
        check(&both(), &[(text, text)]);
    }
    let odd = "  um, äh…  two  spaces\t\n .";
    check(&both(), &[(odd, odd), ("", ""), (" \n", " \n")]);
}

#[test]
fn ordinary_sentences_keep_every_word() {
    for text in ORDINARY {
        check(&without_fillers(), &[(text, text)]);
    }
}

#[test]
fn fillers_go_with_their_commas_and_spaces() {
    check(
        &without_fillers(),
        &[
            ("Um, I think so.", "I think so."),
            ("I um think so.", "I think so."),
            ("I, um, think so.", "I think so."),
            (
                "Um, uh, can you, uh, send me the notes?",
                "Can you send me the notes?",
            ),
            ("So, um, I'm late.", "So, I'm late."),
            ("So um, I'm late.", "So, I'm late."),
            (
                "We need apples, um, uh, pears and bread.",
                "We need apples, pears and bread.",
            ),
            (
                "I know who you are, um, and I'm glad.",
                "I know who you are, and I'm glad.",
            ),
            ("It was good, um.", "It was good."),
            ("That was it um", "That was it"),
            ("That was it, uh,", "That was it"),
            ("Good. Um. I think we can go.", "Good. I think we can go."),
            ("It works. Uhm, mostly.", "It works. Mostly."),
            ("It was, uh... hard.", "It was hard."),
            ("I don't know, uh...", "I don't know..."),
            ("I don't know, uh... Maybe.", "I don't know... Maybe."),
            ("Really, uh?", "Really?"),
            (
                "I was — uh — late, and—uh—tired.",
                "I was — late, and—tired.",
            ),
            (
                "I was uh – as you know – late.",
                "I was – as you know – late.",
            ),
            (
                "She said: \"Uh, hello there.\"",
                "She said: \"Hello there.\"",
            ),
            ("the boss (uh, my boss) said", "the boss (my boss) said"),
            ("Well... uhhh... I guess.", "Well... I guess."),
            (
                "Ummm, yes, I know. Hmm, that's odd.",
                "Yes, I know. That's odd.",
            ),
            (
                "Uh, iPhone and uh, what's its name",
                "iPhone and what's its name",
            ),
        ],
    );
}

#[test]
fn german_fillers_go_and_nouns_stay_nouns() {
    check(
        &without_fillers(),
        &[
            (
                "Ähm, wir treffen uns, äh, um acht.",
                "Wir treffen uns, um acht.",
            ),
            (
                "Ich, äh, glaube, ähm, dass der Zug kommt.",
                "Ich glaube, dass der Zug kommt.",
            ),
            (
                "Das ist, äh, die Rechnung für den, ähm, Kunden.",
                "Das ist die Rechnung für den Kunden.",
            ),
            (
                "Wenn er da ist, ähm, gehen wir.",
                "Wenn er da ist, gehen wir.",
            ),
            ("Ich glaube ähm, dass es geht.", "Ich glaube, dass es geht."),
            (
                "Äh- ich meine Montag, öhm, Dienstag.",
                "Ich meine Montag, Dienstag.",
            ),
            (
                "Kannst du ähhh das Protokoll schicken?",
                "Kannst du das Protokoll schicken?",
            ),
            ("Er sagte: „Ähm, vielleicht.“", "Er sagte: „Vielleicht.“"),
            ("„Ja, aber... hm...“ Er ging.", "„Ja, aber...“ Er ging."),
        ],
    );
}

#[test]
fn um_is_only_left_out_where_it_is_no_word() {
    let mut settings = without_fillers();
    check(
        &settings,
        &[
            ("Um, okay.", "Okay."),
            ("Um okay", "Um okay"),
            ("Really? Um... Oops.", "Really? Oops."),
            ("It's, um, slightly late.", "It's slightly late."),
            (
                "That is um good. Wir gehen um acht. Um neun ist Schluss.",
                "That is good. Wir gehen um acht. Um neun ist Schluss.",
            ),
        ],
    );
    settings.output.words = vec!["er".into()];
    check(
        &settings,
        &[
            ("That was, er, odd.", "That was odd."),
            ("Er ist da.", "Er ist da."),
            ("Er hilft Menschen in Not.", "Er hilft Menschen in Not."),
        ],
    );

    let settings = |languages: &[&str], always: Option<&str>| Settings {
        languages: languages.iter().map(|l| (*l).to_owned()).collect(),
        language: always.map(str::to_owned),
        ..without_fillers()
    };
    check(&settings(&["en"], None), &[("Um okay", "Okay")]);
    check(&settings(&["de", "en"], Some("en")), &[("Um okay", "Okay")]);
    check(
        &settings(&["en", "de"], Some("de")),
        &[("Um, okay", "Um, okay")],
    );
    check(&settings(&["pt", "en"], None), &[("Um, dois", "Um, dois")]);
    check(&settings(&[], None), &[("Um, okay", "Um, okay")]);
}

#[test]
fn a_list_of_your_own_can_have_phrases() {
    let mut settings = without_fillers();
    settings.output.words = ["sozusagen", "you know", "you know what", "c++", "OK", " "]
        .map(str::to_owned)
        .into();
    check(
        &settings,
        &[
            ("It's, you know, fine.", "It's fine."),
            ("You know what, it's fine.", "It's fine."),
            ("Das ist Sozusagen gut, ok?", "Das ist gut?"),
            ("Um, uh, you\nknow", "Um, uh, you\nknow"),
        ],
    );
}

#[test]
fn a_text_of_only_fillers_stays() {
    check(
        &without_fillers(),
        &[
            ("Hm.", "Hm."),
            ("Ähm...", "Ähm..."),
            ("Uh, uh. Um.", "Uh, uh. Um."),
            ("Hm\n", "Hm\n"),
        ],
    );
    let all = with(|o| {
        o.leave_out = true;
        o.letters = Letters::CapitalStart;
        o.full_stop = FullStop::Never;
        o.space_after = true;
    });
    check(&all, &[("hm.", "Hm "), ("", ""), ("  ", "  "), (".", ". ")]);
}

#[test]
fn line_breaks_stay_where_they_are() {
    check(
        &without_fillers(),
        &[
            (
                "Hello Ada,\nuh, how are you um\n\nSee you, uh,\nJoni",
                "Hello Ada,\nhow are you\n\nSee you\nJoni",
            ),
            ("Uh\nHello", "\nHello"),
        ],
    );
    let all = with(|o| {
        o.letters = Letters::Small;
        o.full_stop = FullStop::Always;
        o.space_after = true;
    });
    check(&all, &[("Hi Ada\n\n\tSee You\n", "hi ada\n\n\tsee you.\n")]);
}

#[test]
fn a_capital_at_the_start() {
    let mut settings = with(|o| o.letters = Letters::CapitalStart);
    settings.vocabulary.terms = vec!["kubectl".into()];
    check(
        &settings,
        &[
            ("can you call Ada? thanks", "Can you call Ada? thanks"),
            ("über den Wolken", "Über den Wolken"),
            ("\"hello,\" she said", "\"Hello,\" she said"),
            ("e.g. this", "E.g. this"),
            ("3 chairs", "3 chairs"),
            ("iPhone or not", "iPhone or not"),
            ("joni@example.com", "joni@example.com"),
            ("readme.md is there", "readme.md is there"),
            ("kubectl, please", "kubectl, please"),
            ("\nhello", "\nHello"),
            ("👻 boo", "👻 boo"),
        ],
    );
    settings.vocabulary.enabled = false;
    check(&settings, &[("kubectl", "Kubectl")]);
}

#[test]
fn everything_in_small_letters() {
    check(
        &with(|o| o.letters = Letters::Small),
        &[
            (
                "Der ÖPNV fährt nach Köln. Schön, GUI!",
                "der öpnv fährt nach köln. schön, gui!",
            ),
            (
                "Yes/No, Hello.World and U.S.",
                "yes/no, hello.world and u.s.",
            ),
            (
                "See https://youtu.be/AbC, /home/Joni and README.md!",
                "see https://youtu.be/AbC, /home/Joni and README.md!",
            ),
            ("Say  @Joni:\n(MAX_SIZE)", "say  @joni:\n(MAX_SIZE)"),
        ],
    );
}

#[test]
fn a_full_stop_at_the_end() {
    check(
        &with(|o| o.full_stop = FullStop::Always),
        &[
            ("See you tomorrow", "See you tomorrow."),
            ("Bis morgen ", "Bis morgen. "),
            ("Done.", "Done."),
            ("Really?", "Really?"),
            ("Wait…", "Wait…"),
            ("Dear Ada,", "Dear Ada,"),
            ("She said \"hello\"", "She said \"hello\"."),
            ("She said \"hello.\"", "She said \"hello.\""),
            ("I like C#", "I like C#."),
            ("It costs 3 €", "It costs 3 €."),
            ("Thanks 👍", "Thanks 👍"),
            ("おはよう", "おはよう"),
            ("write to joni@example.com", "write to joni@example.com"),
            ("cd /home/joni", "cd /home/joni"),
            ("#", "#"),
        ],
    );
}

#[test]
fn no_full_stop_at_the_end() {
    check(
        &with(|o| o.full_stop = FullStop::Never),
        &[
            ("Hello. See you tomorrow.", "Hello. See you tomorrow"),
            ("Bis morgen.\n", "Bis morgen\n"),
            ("Really?", "Really?"),
            ("Well...", "Well..."),
            ("She said \"hello.\"", "She said \"hello\""),
            ("Write to joni@example.com.", "Write to joni@example.com"),
            ("Version 3.5.", "Version 3.5"),
            ("At 9 a.m.", "At 9 a.m."),
            ("Äpfel, Birnen usw.", "Äpfel, Birnen usw."),
            (".", "."),
        ],
    );
}

#[test]
fn a_space_after_the_text() {
    check(
        &with(|o| o.space_after = true),
        &[
            ("Hello.", "Hello. "),
            ("Hello. ", "Hello. "),
            ("Hello.\n", "Hello.\n"),
        ],
    );
}

#[test]
fn the_vocabulary_comes_first() {
    let mut settings = with(|o| {
        o.leave_out = true;
        o.letters = Letters::CapitalStart;
        o.full_stop = FullStop::Never;
    });
    // What a replacement makes of a word can be left out as well.
    settings.vocabulary.replacements = vec![Replacement {
        from: "oom".into(),
        to: "uh".into(),
    }];
    settings.vocabulary.terms = vec!["Hyprland".into()];
    assert_eq!(
        write(&settings, "oom, hyperland is fine."),
        "Hyprland is fine"
    );
}

#[test]
fn symbols_and_numbers_come_before_the_way_it_looks() {
    let mut settings = without_fillers();
    settings.dictation.spoken_symbols = true;
    settings.dictation.numbers = Numbers::Digits;
    settings.output.letters = Letters::Small;
    settings.output.full_stop = FullStop::Never;
    settings.output.space_after = true;
    let new = Replacement {
        from: "add sign".into(),
        to: "at sign".into(),
    };
    settings.vocabulary.replacements = vec![new];
    let heard = "Um, write to Joni add sign example dot com. New line. Uh, we need three chairs.";
    let lines = "write to joni@example.com.\nwe need 3 chairs ";
    assert_eq!(write(&settings, heard), lines);
    assert_eq!(write_line(&settings, heard), lines.replace('\n', " "));
}

#[test]
fn a_line_break_alone_gets_nothing_added() {
    let mut settings = without_fillers();
    settings.dictation.spoken_symbols = true;
    settings.output.full_stop = FullStop::Always;
    settings.output.space_after = true;
    assert_eq!(write(&settings, "New line."), "\n");
    assert_eq!(write_line(&settings, "New line"), "New line. ");
}
