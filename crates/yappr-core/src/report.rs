//! What to send along when something doesn't work. It says what the app and
//! the computer are like, never what was said, and no names or addresses.

use crate::{
    engine,
    insert::{installed_tools, tools},
    net::client::Link,
    subprocess::is_installed,
    view::View,
};
use std::fmt::Write;

pub fn write(view: &View) -> String {
    let mut out = String::new();
    let mut line = |name: &str, value: String| {
        let _ = writeln!(out, "{name}: {value}");
    };
    let s = &view.settings;
    line("Yappr", crate::version().to_owned());
    line(
        "Desktop",
        std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "unknown".into()),
    );
    line(
        "Kernel",
        std::fs::read_to_string("/proc/sys/kernel/osrelease")
            .unwrap_or_default()
            .trim()
            .to_owned(),
    );
    for device in engine::describe_devices() {
        line("Processor", device);
    }
    if let Some(m) = &view.machine {
        line(
            "Memory",
            format!(
                "{} MB for models, {} MB on the graphics card",
                m.memory >> 20,
                m.gpu_memory >> 20
            ),
        );
        line("Free space", format!("{} MB", m.disk >> 20));
        let mut speeds: Vec<_> = m
            .measured
            .iter()
            .map(|(id, s)| format!("{id} {s:.1}x"))
            .collect();
        speeds.sort();
        line("Measured", speeds.join(", "));
    }
    line("Models", view.installed.join(", "));
    line("In use", s.model.clone().unwrap_or_else(|| "none".into()));
    let trouble = view.clean_up.trouble.as_ref();
    line(
        "Clean-up",
        format!(
            "{}, model {}{}",
            if s.dictation.clean_up { "on" } else { "off" },
            if view.clean_up.installed {
                "here"
            } else {
                "missing"
            },
            trouble.map_or_else(String::new, |t| format!(", {t}")),
        ),
    );
    line(
        "Languages",
        format!(
            "{} ({})",
            s.languages.join(", "),
            s.language.as_deref().unwrap_or("detect")
        ),
    );
    line(
        "Text",
        format!(
            "{:?} with {:?}, tools {}, wl-copy {}",
            s.dictation.insert,
            s.dictation.typing_tool,
            match installed_tools().as_slice() {
                [] => "missing".into(),
                all => all
                    .iter()
                    .map(|t| tools::name(*t))
                    .collect::<Vec<_>>()
                    .join(" "),
            },
            found("wl-copy")
        ),
    );
    // Which words are left out is nobody's business.
    line(
        "Comes out",
        format!(
            "fillers left out {}, letters {:?}, full stop {:?}, space after {}",
            s.output.leave_out, s.output.letters, s.output.full_stop, s.output.space_after
        ),
    );
    line(
        "Spoken symbols",
        format!(
            "{}, numbers {:?}",
            s.dictation.spoken_symbols, s.dictation.numbers
        ),
    );
    line("Plugins", format!("{} on", s.plugins.on.len()));
    line(
        "Microphone",
        if s.dictation.microphone.is_some() {
            "chosen"
        } else {
            "system default"
        }
        .into(),
    );
    line(
        "Sharing",
        format!("{}, {} paired", s.computers.share, view.clients.len()),
    );
    if let Some(problem) = &view.sharing_problem {
        line("Sharing problem", problem.clone());
    }
    for remote in &view.remotes {
        let link = match remote.link {
            Link::Connecting => "connecting",
            Link::Connected => "connected",
            Link::Off => "off",
            Link::Refused(_) => "refused",
            Link::WrongCertificate => "wrong certificate",
        };
        line(
            "Other computer",
            format!(
                "{link}, Yappr {}, model {}",
                remote.status.version,
                remote.status.model.as_deref().unwrap_or("none")
            ),
        );
    }
    line("Keys", format!("{:?}", view.keys));
    if let Some(gnome) = &view.gnome {
        line("GNOME", format!("{gnome:?}"));
    }
    out
}

fn found(program: &str) -> &'static str {
    if is_installed(program) {
        "found"
    } else {
        "missing"
    }
}
