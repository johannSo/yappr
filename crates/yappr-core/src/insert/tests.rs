use super::*;
use crate::paths::testing::Temp;
use std::{cell::RefCell, fs, os::unix::fs::PermissionsExt, path::PathBuf, time::Instant};

struct Fake {
    saved: Option<Saved>,
    broken: &'static str,
    log: RefCell<Vec<&'static str>>,
}

impl Fake {
    fn step(&self, name: &'static str) -> Result<(), String> {
        self.log.borrow_mut().push(name);
        if self.broken == name {
            Err("broken".into())
        } else {
            Ok(())
        }
    }
}

impl Clipboard for Fake {
    fn save(&self) -> Option<Saved> {
        self.step("save").ok()?;
        self.saved.clone()
    }
    fn copy(&self, _: &str) -> Result<(), String> {
        self.step("copy")
    }
    fn paste(&self) -> Result<(), String> {
        self.step("paste")
    }
    fn restore(&self, _: &Saved) -> Result<(), String> {
        self.step("restore")
    }
}

fn try_paste(broken: &'static str, full: bool) -> (Outcome, Vec<&'static str>) {
    let fake = Fake {
        saved: full.then(Saved::default),
        broken,
        log: RefCell::default(),
    };
    let outcome = paste(&fake, "new", Duration::ZERO, Duration::ZERO);
    (outcome, fake.log.into_inner())
}

#[test]
fn the_clipboard_is_saved_first_and_restored_last() {
    let steps = vec!["save", "copy", "paste", "restore"];
    assert_eq!(try_paste("", true), (Outcome::Inserted, steps.clone()));
    assert_eq!(try_paste("restore", true), (Outcome::Inserted, steps));
}

#[test]
fn an_empty_clipboard_is_not_restored() {
    assert_eq!(
        try_paste("", false),
        (Outcome::Inserted, vec!["save", "copy", "paste"])
    );
}

#[test]
fn after_a_failed_paste_the_text_stays_on_the_clipboard() {
    assert_eq!(
        try_paste("paste", true),
        (Outcome::Copied, vec!["save", "copy", "paste"])
    );
    assert_eq!(try_paste("copy", true).0, Outcome::Failed);
}

#[test]
fn sway_knows_the_focused_window() {
    let tree = serde_json::json!({ "focused": false, "nodes": [
        { "focused": false, "app_id": "firefox", "nodes": [] },
        { "focused": false, "nodes": [], "floating_nodes": [
            { "focused": true, "app_id": null, "window_properties": { "class": "XTerm" } },
        ]},
    ]});
    assert_eq!(focused_in_sway(&tree).as_deref(), Some("XTerm"));
    assert_eq!(focused_in_sway(&serde_json::json!({})), None);
}

#[test]
fn terminals_are_recognised() {
    assert!(is_terminal("Alacritty") && is_terminal("com.mitchellh.ghostty"));
    assert!(is_terminal("org.omarchy.btop"));
    assert!(!is_terminal("chromium") && !is_terminal("footnote"));
}

/// A desktop whose tools are small scripts. They write down how they were
/// called and what they were given. The real ones aren't in its `PATH`.
struct Pretend {
    temp: Temp,
    desktop: Desktop,
}

const HYPRLAND: &[(&str, &str)] = &[
    ("WAYLAND_DISPLAY", "pretend"),
    ("XDG_CURRENT_DESKTOP", "Hyprland"),
];
const KDE: &[(&str, &str)] = &[
    ("WAYLAND_DISPLAY", "pretend"),
    ("XDG_CURRENT_DESKTOP", "KDE"),
];
const X11: &[(&str, &str)] = &[("WAYLAND_DISPLAY", ""), ("DISPLAY", "pretend")];

impl Pretend {
    /// With a clipboard that has "old" in it, and an empty selection.
    fn new(variables: &[(&str, &str)]) -> Self {
        let temp = Temp::new();
        let bin = temp.0.join("bin");
        fs::create_dir(&bin).unwrap();
        let mut environment: Environment = [
            ("DISPLAY", "pretend"),
            ("XDG_SESSION_TYPE", ""),
            ("KDE_SESSION_VERSION", ""),
            ("YDOTOOL_SOCKET", "pretend"),
        ]
        .iter()
        .filter(|(name, _)| !variables.iter().any(|(n, _)| n == name))
        .chain(variables)
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
        environment.push(("PATH".into(), bin.display().to_string()));
        let mut desktop = Desktop::new(environment);
        desktop.times.before_paste = Duration::ZERO;
        desktop.times.before_restore = Duration::ZERO;
        let this = Self { temp, desktop };
        let board = "board=clipboard; [ \"$1\" = --primary ] && board=selection && shift\n";
        this.script(
            "wl-copy",
            &format!("{board}if [ \"$1\" = --clear ]; then rm -f $board; else cat >$board; fi"),
        );
        this.script(
            "wl-paste",
            &format!(
                "{board}[ -e $board ] || exit 1\n\
                 if [ \"$1\" = --list-types ]; then echo text/plain; else cat $board; fi"
            ),
        );
        fs::write(this.temp.0.join("clipboard"), "old").unwrap();
        this
    }

    fn file(&self, name: &str) -> PathBuf {
        self.temp.0.join(name)
    }

    fn path(&self, name: &str) -> String {
        self.file("bin").join(name).display().to_string()
    }

    fn script(&self, name: &str, body: &str) {
        let folder = self.temp.0.display();
        self.program(
            name,
            &format!("#!/bin/sh\nPATH=/usr/bin:/bin\ncd '{folder}' || exit 9\n{body}\n"),
        );
    }

    fn program(&self, name: &str, text: &str) {
        let draft = self.file("draft");
        fs::write(&draft, text).unwrap();
        // Another process copies it: a file this one has open for writing
        // can't be run, and other tests start programs all the time.
        let copied = Command::new("install")
            .arg("-m755")
            .args([&draft, &self.file("bin").join(name)])
            .status();
        assert!(copied.unwrap().success());
    }

    /// A tool that writes down its arguments, its input and both clipboards,
    /// and then does `more`.
    fn tool(&self, name: &str, more: &str) {
        self.script(
            name,
            &format!(
                "[ \"$2$1\" = --helpkey ] && {{ echo '<keycode>:<pressed>'; exit; }}\n\
                 echo {name} \"$@\" >>calls\ncat >>input\n\
                 cat clipboard >at-clipboard 2>/dev/null\n\
                 cat selection >at-selection 2>/dev/null\ntrue\n{more}"
            ),
        );
    }

    fn insert(&mut self, insert: Insert, tool: TypingTool, text: &str) -> Outcome {
        let way = Way {
            insert,
            tool,
            script: Some(self.path("mine")),
            guards_lines: false,
        };
        self.desktop.insert(text, &way)
    }

    /// With spoken symbols turned on.
    fn insert_lines(&mut self, insert: Insert, text: &str) -> Outcome {
        let way = Way {
            insert,
            tool: TypingTool::Auto,
            script: Some(self.path("mine")),
            guards_lines: true,
        };
        self.desktop.insert(text, &way)
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.file(name)).unwrap_or_default()
    }

    fn calls(&self) -> Vec<String> {
        self.read("calls").lines().map(str::to_owned).collect()
    }
}

const TRICKY: &str = "-Grüße; $(echo no) \"it’s\"\n--help 'x' \\n %s 日本 ";

#[test]
fn hyprland_types_with_wtype_as_always() {
    let mut p = Pretend::new(HYPRLAND);
    for tool in ["wtype", "dotool", "ydotool", "xdotool", "kwtype"] {
        p.tool(tool, "");
    }
    assert_eq!(
        p.insert(Insert::Type, TypingTool::Auto, TRICKY),
        Outcome::Inserted
    );
    assert_eq!(p.calls(), ["wtype -"; 2]);
    assert_eq!(p.read("input"), TRICKY);
    assert_eq!(p.read("clipboard"), "old", "typing leaves it alone");
}

#[test]
fn the_chosen_tool_types() {
    let mut p = Pretend::new(HYPRLAND);
    for tool in ["wtype", "dotool", "ydotool", "xdotool"] {
        p.tool(tool, "");
    }
    let text = "one\nkey super+l";
    for tool in [TypingTool::Dotool, TypingTool::Ydotool, TypingTool::Xdotool] {
        assert_eq!(p.insert(Insert::Type, tool, text), Outcome::Inserted);
    }
    let let_go = "xdotool keyup Control_L Control_R Shift_L Shift_R Alt_L Alt_R Super_L Super_R";
    assert_eq!(
        p.calls(),
        [
            "dotool",
            "ydotool type --file /dev/stdin",
            "xdotool type --clearmodifiers --file -",
            let_go
        ]
    );
    assert_eq!(
        p.read("input"),
        format!("type one\nkey enter\ntype key super+l\n{text}{text}")
    );
}

#[test]
fn a_tool_that_failed_is_not_followed_by_another() {
    let mut p = Pretend::new(HYPRLAND);
    p.tool("wtype", "exit 1");
    p.tool("dotool", "");
    assert_eq!(
        p.insert(Insert::Type, TypingTool::Auto, TRICKY),
        Outcome::Copied
    );
    assert_eq!(p.calls(), ["wtype -"]);
    assert_eq!(p.read("clipboard"), TRICKY);

    assert_eq!(
        p.insert(Insert::CtrlV, TypingTool::Auto, "again"),
        Outcome::Copied
    );
    assert_eq!(p.calls().len(), 2, "the same goes for pressing keys");
    assert_eq!(p.read("clipboard"), "again");
}

#[test]
fn if_a_later_part_fails_nothing_is_typed_twice() {
    let ways_to_fail = [
        "[ $(wc -l <calls) = 2 ] && exit 1",
        // It's gone after the first part.
        "rm bin/wtype",
    ];
    for fail in ways_to_fail {
        let mut p = Pretend::new(HYPRLAND);
        p.tool("wtype", &format!("{fail}\ntrue"));
        p.tool("dotool", "");
        assert_eq!(
            p.insert(Insert::Type, TypingTool::Auto, TRICKY),
            Outcome::Copied
        );
        assert!(p.calls().iter().all(|c| c == "wtype -"), "{fail}");
        assert!(TRICKY.starts_with(&p.read("input")));
        assert_eq!(p.read("clipboard"), TRICKY);
    }
}

#[test]
fn a_tool_that_hangs_is_not_followed_by_another() {
    let mut p = Pretend::new(HYPRLAND);
    p.desktop.times.typing = Duration::from_secs(1);
    p.tool("wtype", "exec sleep 20");
    p.tool("dotool", "");
    assert_eq!(
        p.insert(Insert::Type, TypingTool::Auto, "text"),
        Outcome::Copied
    );
    assert!(!p.calls().iter().any(|c| c == "dotool"));
    assert_eq!(p.read("clipboard"), "text");
}

#[test]
fn a_tool_that_never_ran_is_followed_by_the_next() {
    let mut p = Pretend::new(HYPRLAND);
    p.program("wtype", "#!/no/such/program\n");
    p.tool("dotool", "");
    for insert in [Insert::Type, Insert::CtrlV] {
        assert_eq!(
            p.insert(insert, TypingTool::Auto, "text"),
            Outcome::Inserted
        );
    }
    assert_eq!(p.calls(), ["dotool", "dotool"]);
    assert_eq!(p.read("input"), "type text\nkey ctrl+v\n");
}

#[test]
fn a_chosen_tool_that_is_gone_is_replaced() {
    let mut p = Pretend::new(HYPRLAND);
    p.tool("wtype", "");
    assert_eq!(
        p.insert(Insert::Type, TypingTool::Dotool, "text"),
        Outcome::Inserted
    );
    assert_eq!(p.calls(), ["wtype -"]);
}

#[test]
fn without_any_tool_the_text_is_copied() {
    let mut p = Pretend::new(HYPRLAND);
    for insert in [Insert::Type, Insert::Paste, Insert::ShiftInsert] {
        fs::write(p.file("clipboard"), "old").unwrap();
        assert_eq!(p.insert(insert, TypingTool::Auto, "text"), Outcome::Copied);
        assert_eq!(p.read("clipboard"), "text");
    }
    p.script("wl-copy", "exit 1");
    assert_eq!(
        p.insert(Insert::Type, TypingTool::Auto, "text"),
        Outcome::Failed
    );
}

#[test]
fn kwtype_only_types_if_it_can_read_the_text() {
    let mut p = Pretend::new(KDE);
    p.tool("wtype", "");
    p.tool("dotool", "");
    let kwtype = |help: &str| {
        format!(
            "[ \"$1\" = --help ] && {{ echo '{help}'; exit; }}\necho kwtype \"$@\" >>calls; cat >>input"
        )
    };
    p.script("kwtype", &kwtype("Usage: kwtype [text...]"));
    let auto = TypingTool::Auto;
    assert_eq!(p.insert(Insert::Type, auto, "a"), Outcome::Inserted);
    assert_eq!(p.calls(), ["dotool"], "an old one is passed over");

    let chosen = p.insert(Insert::Type, TypingTool::Kwtype, "b");
    assert_eq!(chosen, Outcome::Inserted);
    assert_eq!(p.read("at-clipboard"), "b", "chosen, it means pasting");
    assert_eq!(p.read("clipboard"), "old");

    p.script("kwtype", &kwtype("  -s, --stdin  Read UTF-8 text"));
    assert_eq!(p.insert(Insert::Type, auto, TRICKY), Outcome::Inserted);
    assert_eq!(p.calls(), ["dotool", "dotool", "kwtype --stdin"]);
    assert_eq!(
        p.read("input"),
        format!("type a\nkey ctrl+v\n{TRICKY}"),
        "each text arrived once"
    );
}

#[test]
fn what_ydotool_would_skip_is_pasted() {
    let mut p = Pretend::new(HYPRLAND);
    p.tool("wtype", "");
    p.tool("ydotool", "");
    assert_eq!(
        p.insert(Insert::Type, TypingTool::Ydotool, "Grüße"),
        Outcome::Inserted
    );
    assert_eq!(p.calls(), ["ydotool key 29:1 47:1 47:0 29:0"]);
    assert_eq!(p.read("at-clipboard"), "Grüße");
    assert_eq!(p.read("clipboard"), "old");
}

#[test]
fn an_old_ydotool_gets_names_of_keys() {
    let mut p = Pretend::new(HYPRLAND);
    p.script(
        "ydotool",
        "[ \"$2\" = --help ] && { echo 'keys, separated by plus (+)' >&2; exit 1; }\n\
         echo ydotool \"$@\" >>calls",
    );
    assert_eq!(
        p.insert(Insert::CtrlShiftV, TypingTool::Auto, "text"),
        Outcome::Inserted
    );
    assert_eq!(p.calls(), ["ydotool key ctrl+shift+v"]);
}

#[test]
fn skipped_characters_count_as_a_failure() {
    let mut p = Pretend::new(HYPRLAND);
    p.tool(
        "dotool",
        "echo 'dotool: WARNING: impossible character for layout: ü' >&2",
    );
    assert_eq!(
        p.insert(Insert::Type, TypingTool::Dotool, "ü"),
        Outcome::Copied
    );
    assert_eq!(p.read("clipboard"), "ü");
}

#[test]
fn each_way_of_pasting_has_its_keys() {
    let mut p = Pretend::new(HYPRLAND);
    p.tool("wtype", "");
    for (insert, keys) in [
        (Insert::CtrlV, "-M ctrl -k v -m ctrl"),
        (Insert::CtrlShiftV, "-M ctrl -M shift -k v -m shift -m ctrl"),
        (Insert::ShiftInsert, "-M shift -k Insert -m shift"),
    ] {
        fs::write(p.file("calls"), "").unwrap();
        assert_eq!(
            p.insert(insert, TypingTool::Auto, TRICKY),
            Outcome::Inserted
        );
        assert_eq!(p.calls(), [format!("wtype {keys}")]);
        assert_eq!(p.read("at-clipboard"), TRICKY);
        assert_eq!(p.read("clipboard"), "old");
        assert_eq!(p.read("input"), "");
    }
}

#[test]
fn automatic_pasting_knows_terminals() {
    let mut p = Pretend::new(HYPRLAND);
    p.tool("wtype", "");
    p.script("hyprctl", "echo '{\"class\": \"firefox\"}'");
    let auto = TypingTool::Auto;
    assert_eq!(p.insert(Insert::Paste, auto, "a"), Outcome::Inserted);
    p.script("hyprctl", "echo '{\"class\": \"kitty\"}'");
    assert_eq!(p.insert(Insert::Paste, auto, "b"), Outcome::Inserted);
    assert_eq!(
        p.calls(),
        [
            "wtype -M ctrl -k v -m ctrl",
            "wtype -M ctrl -M shift -k v -m shift -m ctrl"
        ]
    );
}

#[test]
fn shift_insert_uses_the_selection_too() {
    let mut p = Pretend::new(HYPRLAND);
    p.tool("wtype", "");
    let insert = |p: &mut Pretend| p.insert(Insert::ShiftInsert, TypingTool::Auto, "new");
    assert_eq!(insert(&mut p), Outcome::Inserted);
    assert_eq!(p.read("at-selection"), "new");
    assert!(!p.file("selection").exists(), "it was empty before");

    fs::write(p.file("selection"), "marked").unwrap();
    assert_eq!(insert(&mut p), Outcome::Inserted);
    assert_eq!(p.read("at-selection"), "new");
    assert_eq!(p.read("selection"), "marked");
    assert_eq!(p.read("clipboard"), "old");

    p.insert(Insert::CtrlV, TypingTool::Auto, "new");
    assert_eq!(p.read("at-selection"), "marked", "only Shift+Insert does");
}

#[test]
fn shift_insert_fills_the_selection_on_gnome_too() {
    // Nobody answers on this bus, so the text waits where it was put.
    let mut p = Pretend::new(&[
        ("WAYLAND_DISPLAY", "pretend"),
        ("XDG_CURRENT_DESKTOP", "GNOME"),
        ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nowhere"),
    ]);
    let auto = TypingTool::Auto;
    assert_eq!(p.insert(Insert::CtrlV, auto, "one"), Outcome::Copied);
    assert_eq!(p.read("clipboard"), "one");
    assert!(!p.file("selection").exists(), "only Shift+Insert does");
    assert_eq!(p.insert(Insert::ShiftInsert, auto, "two"), Outcome::Copied);
    assert_eq!(
        (p.read("clipboard"), p.read("selection")),
        ("two".into(), "two".into())
    );
}

#[test]
fn x11_uses_its_own_programs() {
    let mut p = Pretend::new(X11);
    p.tool("wtype", "");
    p.tool("xdotool", "");
    p.script(
        "xclip",
        "case \"$*\" in\n\
         *TARGETS) printf 'TARGETS\\nUTF8_STRING\\n';;\n\
         *-out*) cat clipboard;;\n\
         *) cat >clipboard;;\nesac",
    );
    assert_eq!(
        p.insert(Insert::CtrlV, TypingTool::Auto, "new"),
        Outcome::Inserted
    );
    assert_eq!(p.calls(), ["xdotool key --clearmodifiers ctrl+v"]);
    assert_eq!(p.read("at-clipboard"), "new");
    assert_eq!(p.read("clipboard"), "old");
}

#[test]
fn clipboard_only_presses_nothing() {
    let mut p = Pretend::new(HYPRLAND);
    p.tool("wtype", "");
    assert_eq!(
        p.insert(Insert::None, TypingTool::Auto, TRICKY),
        Outcome::OnClipboard
    );
    assert_eq!(p.calls(), Vec::<String>::new());
    assert_eq!(p.read("clipboard"), TRICKY);
}

#[test]
fn the_script_gets_the_text_on_its_input() {
    let mut p = Pretend::new(HYPRLAND);
    p.tool("wtype", "");
    // What it leaves behind holds its output open, like wl-copy does.
    p.script(
        "mine",
        "echo \"$# $XDG_CURRENT_DESKTOP\" >how; cat >got; sleep 20 &",
    );
    let started = Instant::now();
    assert_eq!(
        p.insert(Insert::Script, TypingTool::Auto, TRICKY),
        Outcome::Inserted
    );
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(p.read("got"), TRICKY);
    assert_eq!(p.read("how"), "0 Hyprland\n");
    assert_eq!(p.calls(), Vec::<String>::new());
    assert_eq!(p.read("clipboard"), "old");
}

#[test]
fn if_the_script_does_not_work_the_text_is_copied() {
    let mut p = Pretend::new(HYPRLAND);
    p.tool("wtype", "");
    let check = |p: &mut Pretend, what: &str| {
        fs::write(p.file("clipboard"), "old").unwrap();
        let outcome = p.insert(Insert::Script, TypingTool::Auto, "text");
        assert_eq!(outcome, Outcome::Copied, "{what}");
        assert_eq!(p.read("clipboard"), "text", "{what}");
    };
    check(&mut p, "missing");
    p.script("mine", "exit 3");
    check(&mut p, "failing");
    p.desktop.times.script = Duration::from_millis(300);
    p.script("mine", "sleep 20");
    check(&mut p, "hanging");
    let mine = p.path("mine");
    fs::set_permissions(mine, fs::Permissions::from_mode(0o644)).unwrap();
    check(&mut p, "not executable");
    assert_eq!(p.calls(), Vec::<String>::new());

    let way = Way {
        insert: Insert::Script,
        tool: TypingTool::Auto,
        script: None,
        guards_lines: false,
    };
    assert_eq!(p.desktop.insert("text", &way), Outcome::Copied);
}

#[test]
fn what_was_said_is_never_in_an_error() {
    let p = Pretend::new(HYPRLAND);
    let repeat = "cat input >&2; cat input; exit 1";
    for (name, tool) in [
        ("kwtype", TypingTool::Kwtype),
        ("dotool", TypingTool::Dotool),
        ("xdotool", TypingTool::Xdotool),
    ] {
        p.tool(name, repeat);
        if name == "kwtype" {
            p.script(name, "echo --stdin; cat; [ \"$1\" = --help ]");
        }
        let error = p.desktop.type_text("secret", tool).unwrap_err();
        assert!(!error.contains("secret"), "{error}");
        assert!(error.contains(name), "{error}");
    }
    p.script("mine", "cat; cat >&2; exit 1");
    let error = p.desktop.run_script(Some(&p.path("mine")), "secret");
    assert!(!error.unwrap_err().contains("secret"));
}

const PASTES: &str = "wtype -M ctrl -k v -m ctrl";

fn says_class(p: &Pretend, class: &str) {
    p.script("hyprctl", &format!("echo '{{\"class\": \"{class}\"}}'"));
}

#[test]
fn a_spoken_line_break_never_presses_enter() {
    let mut p = Pretend::new(HYPRLAND);
    p.tool("wtype", "");
    says_class(&p, "firefox");
    for insert in [Insert::Type, Insert::Paste, Insert::CtrlV] {
        fs::write(p.file("calls"), "").unwrap();
        assert_eq!(p.insert_lines(insert, "a\nb"), Outcome::Inserted);
        assert_eq!(p.calls(), [PASTES], "{insert:?}");
        assert_eq!(p.read("at-clipboard"), "a\nb");
        assert_eq!(p.read("clipboard"), "old");
    }
    assert_eq!(p.insert_lines(Insert::CtrlV, "\n"), Outcome::Inserted);
    assert_eq!(p.read("at-clipboard"), "\n", "saying only \"new line\"");
    assert_eq!(p.read("input"), "", "nothing was typed");

    assert_eq!(p.insert_lines(Insert::Type, "one line"), Outcome::Inserted);
    assert_eq!(p.read("input"), "one line", "typed as always");
}

#[test]
fn a_terminal_gets_one_line() {
    let mut p = Pretend::new(HYPRLAND);
    p.tool("wtype", "");
    says_class(&p, "kitty");
    assert_eq!(p.insert_lines(Insert::Type, "a\n\nb"), Outcome::Inserted);
    assert_eq!(p.read("input"), "a b");
    for insert in [
        Insert::Paste,
        Insert::CtrlV,
        Insert::CtrlShiftV,
        Insert::ShiftInsert,
    ] {
        fs::write(p.file("at-clipboard"), "").unwrap();
        assert_eq!(p.insert_lines(insert, "a\nb"), Outcome::Inserted);
        assert_eq!(p.read("at-clipboard"), "a b", "{insert:?}");
    }
    let before = p.calls();
    assert_eq!(p.insert_lines(Insert::Type, "\n"), Outcome::Inserted);
    assert_eq!(p.calls(), before, "nothing is left of it");
}

#[test]
fn a_line_break_only_reaches_an_unknown_app_with_ctrl_v() {
    for desktop in [KDE, X11] {
        let mut p = Pretend::new(desktop);
        for tool in ["xclip", "xsel"] {
            p.script(tool, "exit 1");
        }
        p.tool("dotool", "");
        p.tool("xdotool", "");
        assert_eq!(p.insert_lines(Insert::Type, "a\nb"), Outcome::Inserted);
        assert!(!p.read("input").contains("enter"));
        assert!(p.read("input").contains("a b"), "{}", p.read("input"));
    }
    let mut p = Pretend::new(KDE);
    p.tool("dotool", "");
    for (insert, arrives) in [
        (Insert::Paste, "a\nb"),
        (Insert::CtrlV, "a\nb"),
        (Insert::CtrlShiftV, "a b"),
        (Insert::ShiftInsert, "a b"),
    ] {
        assert_eq!(p.insert_lines(insert, "a\nb"), Outcome::Inserted);
        assert_eq!(p.read("at-clipboard"), arrives, "{insert:?}");
    }
}

#[test]
fn without_a_clipboard_the_lines_are_typed_as_one() {
    let mut p = Pretend::new(HYPRLAND);
    p.tool("wtype", "");
    says_class(&p, "firefox");
    p.script("wl-copy", "exit 1");
    assert_eq!(p.insert_lines(Insert::Type, "a\nb"), Outcome::Inserted);
    assert_eq!(p.calls(), ["wtype -"]);
    assert_eq!(p.read("input"), "a b");
}

#[test]
fn a_script_and_the_clipboard_get_the_lines() {
    let mut p = Pretend::new(HYPRLAND);
    p.tool("mine", "");
    says_class(&p, "kitty");
    assert_eq!(p.insert_lines(Insert::Script, "a\nb"), Outcome::Inserted);
    assert_eq!(p.read("input"), "a\nb");
    assert_eq!(p.insert_lines(Insert::None, "a\nb"), Outcome::OnClipboard);
    assert_eq!(p.read("clipboard"), "a\nb");
}

#[test]
fn without_spoken_symbols_line_breaks_are_typed_as_before() {
    let mut p = Pretend::new(HYPRLAND);
    p.tool("wtype", "");
    says_class(&p, "kitty");
    p.insert(Insert::Type, TypingTool::Auto, "a\nb");
    assert_eq!(p.read("input"), "a\nb");
}
