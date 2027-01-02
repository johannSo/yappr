//! What two devices say to each other.
//!
//! Computers aren't always updated at the same moment, so versions next to
//! each other have to understand each other: new fields need a default, and
//! unknown messages are ignored.

use crate::request::Problem;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const PROTOCOL: u32 = 1;

/// Whether this version can talk to another one.
pub fn compatible(other: u32) -> Result<(), Refusal> {
    match i64::from(other) - i64::from(PROTOCOL) {
        -1..=1 => Ok(()),
        ..-1 => Err(Refusal::YouAreTooOld),
        _ => Err(Refusal::IAmTooOld),
    }
}

/// Larger messages end the connection. Audio comes in small pieces.
pub const LARGEST_MESSAGE: usize = 256 << 10;
/// Samples per audio message at most: half a second.
pub const AUDIO_CHUNK: usize = 8_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Laptop,
    /// Older versions take it for a computer.
    Phone,
    #[default]
    #[serde(other)]
    Computer,
}

impl Kind {
    /// "laptop", "phone" or "computer", as in "this laptop".
    pub fn noun(self) -> &'static str {
        match self {
            Self::Laptop => "laptop",
            Self::Phone => "phone",
            Self::Computer => "computer",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    pub name: String,
    #[serde(default)]
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum ToServer {
    Hello {
        protocol: u32,
        version: String,
    },
    Pair {
        secret: String,
        about: About,
    },
    SignIn {
        client: String,
        token: String,
        about: About,
    },
    /// Audio for `id` follows. Anything already sent for it is forgotten.
    Start {
        id: u64,
        languages: Vec<String>,
        /// It's part of an audio file, so dictations go first. Older servers
        /// treat it like a dictation.
        #[serde(default)]
        can_wait: bool,
    },
    /// That was all of it: this many samples.
    Finish {
        id: u64,
        samples: u64,
    },
    Cancel {
        id: u64,
    },
    Manage(Manage),
    /// Puts text at the server's cursor. Sent once and never again, so that
    /// nothing is there twice. Only where [`Status::typing`] allows it.
    Insert {
        id: u64,
        text: String,
    },
    #[serde(other)]
    Unknown,
}

/// What a client may change on the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "kebab-case")]
pub enum Manage {
    Download {
        model: String,
    },
    StopDownload {
        model: String,
    },
    Use {
        model: String,
    },
    Delete {
        model: String,
    },
    /// Add a word to those that are always written right, see [`Status::words`].
    Teach {
        word: String,
    },
    Unteach {
        word: String,
    },
    /// Update to exactly this version, which the server gets by itself.
    Update {
        version: String,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum ToClient {
    Hello {
        protocol: u32,
        version: String,
    },
    Refused {
        reason: Refusal,
    },
    Welcome {
        server: String,
        about: About,
        addresses: Vec<String>,
        /// Only after pairing.
        #[serde(default)]
        credentials: Option<Credentials>,
    },
    Status(Box<Status>),
    /// The whole recording has arrived.
    Received {
        id: u64,
    },
    Text {
        id: u64,
        text: Option<String>,
    },
    Failed {
        id: u64,
        problem: Problem,
    },
    /// What became of [`ToServer::Insert`].
    Inserted {
        id: u64,
        outcome: Inserted,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Inserted {
    Typed,
    /// It's on the server's clipboard, because the user wants it there or
    /// because typing didn't work.
    Copied,
    NotAllowed,
    /// The text could have ended up in the field for the password.
    Locked,
    #[serde(other)]
    Failed,
}

/// Whether a client may put text at the server's cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Typing {
    Allowed,
    NotAllowed,
    /// The server is older than this.
    #[default]
    #[serde(other)]
    Impossible,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credentials {
    pub client: String,
    pub token: String,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Credentials({})", self.client)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Refusal {
    /// From the server's point of view: the client needs an update.
    YouAreTooOld,
    IAmTooOld,
    /// The code was wrong, used, or too old.
    BadCode,
    /// Never paired, or removed.
    NotPaired,
    TooManyAttempts,
    #[serde(other)]
    Other,
}

impl Refusal {
    /// For the person at the computer that was refused.
    pub fn explain(self) -> &'static str {
        match self {
            Self::YouAreTooOld => "This computer needs a newer Yappr first.",
            Self::IAmTooOld => "The other computer needs a newer Yappr first.",
            Self::BadCode => {
                "That code has expired. Codes work once, for 10 minutes. Copy a new one."
            }
            Self::NotPaired => {
                "It doesn’t know this computer any more. Pair it again with a new code."
            }
            Self::TooManyAttempts => "Too many wrong codes. Wait 5 minutes and try again.",
            Self::Other => "The other computer said no. Copy a new code there and try again.",
        }
    }
}

/// What a computer can do. Paired computers tell each other.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Machine {
    /// Speed compared to the benchmark computer's processor.
    pub cpu: f64,
    /// Speed compared to the benchmark computer's graphics.
    pub gpu: Option<f64>,
    /// Bytes a model may use in main memory.
    pub memory: u64,
    /// And on the graphics card.
    pub gpu_memory: u64,
    pub disk: u64,
    /// Seconds of speech per second, for models measured here.
    pub measured: HashMap<String, f64>,
}

impl Default for Machine {
    fn default() -> Self {
        Self {
            cpu: 0.5,
            gpu: None,
            memory: 8 << 30,
            gpu_memory: 0,
            disk: 50 << 30,
            measured: HashMap::new(),
        }
    }
}

/// What a server shows its clients about itself.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    pub version: String,
    pub machine: Machine,
    pub models: Vec<String>,
    pub model: Option<String>,
    pub downloads: Vec<Download>,
    pub update: Update,
    /// Different for each client.
    pub typing: Typing,
    /// The words that are always written right, such as names. Only phones get
    /// them, for their keyboard. `None` if the server is older than this.
    pub words: Option<Vec<String>>,
}

/// So many fit into one message in any case.
pub const WORDS_AT_MOST: usize = 500;
const LONGEST_WORD: usize = 60;

/// A word that someone may add, or `None` if it's none.
pub fn clean_word(word: &str) -> Option<String> {
    let word = word.split_whitespace().collect::<Vec<_>>().join(" ");
    let fine = !word.is_empty() && word.chars().count() <= LONGEST_WORD;
    (fine && !word.contains(char::is_control)).then_some(word)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Download {
    pub model: String,
    pub have: u64,
    pub size: u64,
    #[serde(default)]
    pub problem: Option<DownloadProblem>,
}

impl Download {
    pub fn percent(&self) -> u32 {
        (self.have as f64 / self.size.max(1) as f64 * 100.).floor() as u32
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DownloadProblem {
    DiskFull,
    Connection,
    #[serde(other)]
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum Update {
    #[default]
    None,
    Downloading {
        version: String,
        percent: u32,
    },
    Restarting {
        version: String,
    },
    Failed {
        version: String,
        problem: UpdateProblem,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpdateProblem {
    DiskFull,
    Connection,
    /// Unsigned or damaged.
    NotGenuine,
    /// The new version didn't start, so the old one is back.
    DidntStart,
    /// Installed by the package manager, or no key built in.
    NotPossible,
    #[serde(other)]
    Failed,
}

/// An audio message: the dictation's id, then 16-bit samples.
pub fn encode_audio(id: u64, pcm: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(8 + pcm.len() * 2);
    bytes.extend(id.to_le_bytes());
    bytes.extend(crate::audio::to_i16(pcm).flat_map(i16::to_le_bytes));
    bytes
}

pub fn decode_audio(bytes: &[u8]) -> Option<(u64, Vec<f32>)> {
    let (id, samples) = bytes.split_first_chunk::<8>()?;
    let (samples, []) = samples.as_chunks::<2>() else {
        return None;
    };
    let pcm = samples
        .iter()
        .map(|b| crate::audio::from_i16(i16::from_le_bytes(*b)))
        .collect();
    Some((u64::from_le_bytes(*id), pcm))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbouring_versions_get_along() {
        assert_eq!(compatible(PROTOCOL), Ok(()));
        assert_eq!(compatible(PROTOCOL + 1), Ok(()));
        assert_eq!(compatible(PROTOCOL - 1), Ok(()));
        assert_eq!(compatible(PROTOCOL + 2), Err(Refusal::IAmTooOld));
        assert_eq!(i64::from(PROTOCOL + 5) - i64::from(PROTOCOL), 5);
    }

    #[test]
    fn messages_from_a_newer_version_are_understood_or_ignored() {
        let parse = |s: &str| serde_json::from_str::<ToClient>(s).unwrap();
        assert_eq!(parse(r#"{"type":"sing","song":"x"}"#), ToClient::Unknown);
        assert_eq!(
            parse(r#"{"type":"received","id":3,"extra":[1]}"#),
            ToClient::Received { id: 3 }
        );
        assert_eq!(
            parse(r#"{"type":"failed","id":3,"problem":"new-problem"}"#),
            ToClient::Failed {
                id: 3,
                problem: Problem::Failed
            }
        );
        let ToClient::Status(status) =
            parse(r#"{"type":"status","version":"9","update":{"state":"dreaming"}}"#)
        else {
            panic!();
        };
        assert_eq!(
            (status.version.as_str(), &status.update),
            ("9", &Update::Unknown)
        );
        let parse = |s: &str| serde_json::from_str::<ToServer>(s).unwrap();
        assert_eq!(
            parse(r#"{"type":"manage","action":"paint"}"#),
            ToServer::Manage(Manage::Unknown)
        );
        assert_eq!(
            parse(r#"{"type":"hello","protocol":2,"version":"1.1","about":{}}"#),
            ToServer::Hello {
                protocol: 2,
                version: "1.1".into()
            }
        );
    }

    #[test]
    fn older_neighbours_see_a_phone_as_a_computer_and_never_type() {
        assert_eq!(serde_json::to_string(&Kind::Phone).unwrap(), r#""phone""#);
        let kind: Kind = serde_json::from_str(r#""wrist-watch""#).unwrap();
        assert_eq!(kind, Kind::Computer);
        let status: Status = serde_json::from_str(r#"{"version":"1.0.0"}"#).unwrap();
        assert_eq!(status.typing, Typing::Impossible);
    }

    #[test]
    fn messages_survive_the_trip() {
        for message in [
            ToServer::Start {
                id: u64::MAX,
                languages: vec!["de".into()],
                can_wait: true,
            },
            ToServer::Insert {
                id: 7,
                text: "Grüße".into(),
            },
            ToServer::Manage(Manage::Update {
                version: "1.2.3".into(),
            }),
        ] {
            let text = serde_json::to_string(&message).unwrap();
            assert_eq!(serde_json::from_str::<ToServer>(&text).unwrap(), message);
        }
    }

    #[test]
    fn what_older_neighbours_send_never_waits() {
        let start = r#"{"type":"start","id":7,"languages":["de"]}"#;
        let start: ToServer = serde_json::from_str(start).unwrap();
        assert!(matches!(
            start,
            ToServer::Start {
                id: 7,
                can_wait: false,
                ..
            }
        ));
    }

    #[test]
    fn older_neighbours_say_nothing_about_words() {
        let status: Status = serde_json::from_str(r#"{"version":"1.2.0"}"#).unwrap();
        assert_eq!(status.words, None);
        let words = vec!["\u{1f600}".repeat(LONGEST_WORD); WORDS_AT_MOST];
        let status = Status {
            words: Some(words),
            ..Status::default()
        };
        let text = serde_json::to_string(&ToClient::Status(Box::new(status))).unwrap();
        assert!(text.len() < LARGEST_MESSAGE, "{}", text.len());
    }

    #[test]
    fn a_word_is_one_line_and_not_too_long() {
        assert_eq!(
            clean_word(" Sanity \n Ventures "),
            Some("Sanity Ventures".into())
        );
        assert_eq!(clean_word(" "), None);
        assert_eq!(clean_word("a\u{7}b"), None);
        assert_eq!(clean_word(&"a".repeat(LONGEST_WORD + 1)), None);
    }

    #[test]
    fn audio_survives_the_trip() {
        let pcm = [0., 0.5, -0.5, 1., -1.];
        let (id, back) = decode_audio(&encode_audio(77, &pcm)).unwrap();
        assert_eq!(id, 77);
        assert!(back.iter().zip(pcm).all(|(a, b)| (a - b).abs() < 1e-3));
        assert_eq!(decode_audio(&[0; 7]), None);
        assert_eq!(decode_audio(&[0; 9]), None);
        assert_eq!(decode_audio(&[0; 8]), Some((0, vec![])));
    }
}
