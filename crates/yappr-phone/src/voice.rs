//! Speaking for another keyboard or app, which only borrows Yappr's microphone:
//! when listening starts, when it's over, and what they're told. The text itself
//! goes the way of every other dictation.

use crate::{Phone, State};
use serde::{Deserialize, Serialize};

/// What is known when someone tapped the microphone of another keyboard or app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opened {
    /// Android lets Yappr use the microphone.
    pub microphone: bool,
    /// The text field is for a password.
    pub password: bool,
    /// Someone waits for the text.
    pub wanted: bool,
    /// Whoever gets the text may use the microphone themselves.
    pub trusted: bool,
}

/// What happens first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum First {
    Listen,
    /// Only listen after a tap in Yappr itself. An app that may not use the
    /// microphone can't start it through Yappr either.
    Wait,
    /// Only the app can help: to pair, or to allow the microphone.
    Setup,
    Password,
    /// Nobody would get the text, so there is nothing to listen for.
    Nobody,
}

/// How it ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum End {
    /// They have the text.
    Text,
    /// It's on the clipboard, because they couldn't take it.
    Copied,
    /// Nobody spoke.
    Nothing,
    /// Stopped again at once.
    Short,
    /// The recording is in the history.
    Failed,
    Cancelled,
    /// The microphone was busy, or there was no space.
    NoRecording,
    Setup,
    Password,
    Nobody,
}

/// How to go back to whoever asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Back {
    /// For how many milliseconds a line is shown before. Without a number,
    /// someone has to tap.
    pub after: Option<u32>,
    /// What an app is told, a result of Android's `RecognizerIntent`.
    pub result: i32,
}

// From android.app.Activity and android.speech.RecognizerIntent.
const OK: i32 = -1;
const CANCELLED: i32 = 0;
const NO_MATCH: i32 = 1;
const CLIENT_ERROR: i32 = 2;
const SERVER_ERROR: i32 = 3;
const NETWORK_ERROR: i32 = 4;
const AUDIO_ERROR: i32 = 5;

/// Long enough to read a line, and short enough not to be in the way.
const READ: u32 = 3000;
const GLANCE: u32 = 1500;

impl Phone {
    pub fn voice(&self, opened: Opened) -> First {
        let paired = match self.snapshot().transcriber() {
            None => false,
            Some(c) => !matches!(c.link, State::NotPaired | State::WrongComputer),
        };
        if !opened.wanted {
            First::Nobody
        } else if opened.password {
            First::Password
        } else if !opened.microphone || !paired {
            First::Setup
        } else if opened.trusted {
            First::Listen
        } else {
            First::Wait
        }
    }

    pub fn back(&self, end: End) -> Back {
        let there = |c: &crate::Computer| c.link == State::Connected;
        let (after, result) = match end {
            End::Text => (Some(0), OK),
            End::Copied => (Some(READ), CANCELLED),
            End::Nothing => (Some(GLANCE), NO_MATCH),
            End::Short => (Some(0), NO_MATCH),
            End::Failed if self.snapshot().transcriber().is_some_and(there) => {
                (Some(READ), SERVER_ERROR)
            }
            End::Failed => (Some(READ), NETWORK_ERROR),
            End::Cancelled => (Some(0), CANCELLED),
            End::NoRecording => (Some(READ), AUDIO_ERROR),
            End::Setup => (None, CLIENT_ERROR),
            End::Password => (Some(READ), CLIENT_ERROR),
            End::Nobody => (Some(0), CLIENT_ERROR),
        };
        Back { after, result }
    }
}

/// How a keyboard's microphone button finds Yappr.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reaches {
    /// It changes to an input method for speaking: Yappr Voice.
    Method,
    /// It asks whichever app takes speech, but tries Google first.
    Request,
    /// It only knows the voice input of its own maker.
    Own,
    /// It has no such button.
    Never,
    Unknown,
}

/// By the name of its package. From the source of each, or by looking into the
/// app, see docs/decisions.md.
pub fn reaches(package: &str) -> Reaches {
    let package = [".debug", ".beta"]
        .iter()
        .find_map(|end| package.strip_suffix(end))
        .unwrap_or(package);
    match package {
        "helium314.keyboard"
        | "dev.patrickgold.florisboard"
        | "com.menny.android.anysoftkeyboard"
        | "juloo.keyboard2"
        | "org.fcitx.fcitx5.android"
        | "com.dessalines.thumbkey"
        | "org.fossify.keyboard"
        | "org.dslul.openboard.inputmethod.latin"
        | "com.android.inputmethod.latin" => Reaches::Method,
        "com.touchtype.swiftkey" => Reaches::Request,
        "com.google.android.inputmethod.latin"
        | "com.samsung.android.honeyboard"
        | "com.sec.android.inputmethod" => Reaches::Own,
        "rkr.simplekeyboard.inputmethod" => Reaches::Never,
        _ => Reaches::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboards_are_known_by_their_package() {
        for (package, how) in [
            ("helium314.keyboard", Reaches::Method),
            ("dev.patrickgold.florisboard.beta", Reaches::Method),
            ("com.touchtype.swiftkey", Reaches::Request),
            ("com.touchtype.swiftkey.beta", Reaches::Request),
            ("com.google.android.inputmethod.latin", Reaches::Own),
            ("com.samsung.android.honeyboard", Reaches::Own),
            ("org.example.keys", Reaches::Unknown),
        ] {
            assert_eq!(reaches(package), how, "{package}");
        }
    }
}
