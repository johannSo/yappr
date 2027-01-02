//! Everything the user can choose, in one TOML file.

use crate::{
    net::protocol::{WORDS_AT_MOST, clean_word},
    paths::{Paths, write_private},
};
use anyhow::{Context, Result};
use serde::{
    Deserialize, Serialize,
    de::{
        IntoDeserializer,
        value::{self, StrDeserializer},
    },
};
use std::{collections::HashSet, fs, path::Path};
use yappr_link::order::Who;

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Whether the first-run questions have been answered.
    pub setup_done: bool,
    /// The languages spoken, best first. Never empty after setup.
    pub languages: Vec<String>,
    /// Always this one, instead of detecting which is spoken.
    pub language: Option<String>,
    /// The speech model on this computer.
    pub model: Option<String>,
    pub theme: ThemeChoice,
    pub dictation: Dictation,
    pub computers: Computers,
    pub vocabulary: Vocabulary,
    pub output: Output,
    pub plugins: Plugins,
    /// Where the first-run questions were left.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setup: Option<crate::setup::Progress>,
}

/// The colours of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    Light,
    Dark,
    Cream,
    Rose,
    Ocean,
    Plum,
    /// Light or dark, whatever the desktop is set to. Also what a name from a
    /// later version means, so that going back doesn't lose all settings.
    #[default]
    #[serde(other)]
    System,
}

impl ThemeChoice {
    /// In the order they are offered.
    pub const ALL: [Self; 7] = [
        Self::System,
        Self::Light,
        Self::Dark,
        Self::Cream,
        Self::Rose,
        Self::Ocean,
        Self::Plum,
    ];

    /// By its name in the settings file.
    pub fn named(name: &str) -> Self {
        let name: StrDeserializer<'_, value::Error> = name.into_deserializer();
        Self::deserialize(name).unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dictation {
    /// In Hyprland's spelling, such as "SUPER + CTRL + space".
    pub key: String,
    /// `None` is Shift and the key.
    pub cancel_key: Option<String>,
    pub press: Press,
    /// `None` is the system's default microphone.
    pub microphone: Option<String>,
    /// What it's called, for when it isn't plugged in.
    pub microphone_name: Option<String>,
    pub insert: Insert,
    /// What types and presses keys.
    pub typing_tool: TypingTool,
    /// The user's own script, for `Insert::Script`.
    pub script: Option<String>,
    /// Have a model on this computer take out fillers and fix the grammar.
    pub clean_up: bool,
    pub keep_history: bool,
    pub overlay: bool,
    /// Show in it what is being said, with models that can write along.
    pub live_text: bool,
    /// Pause music and videos during a recording.
    pub pause_media: bool,
    /// "new line" and "at sign" become what they name.
    pub spoken_symbols: bool,
    pub numbers: Numbers,
    pub max_seconds: u32,
    pub unload_model_after_seconds: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Press {
    Hold,
    Once,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Insert {
    Type,
    /// With the keys that the focused app pastes with.
    Paste,
    CtrlV,
    CtrlShiftV,
    ShiftInsert,
    /// A script of the user's own gets the text.
    Script,
    /// The text only goes to the clipboard.
    None,
}

/// The program that types and presses keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TypingTool {
    /// Whatever works on this desktop.
    #[default]
    Auto,
    Wtype,
    Kwtype,
    Dotool,
    Ydotool,
    Xdotool,
}

/// How numbers are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Numbers {
    /// As the model wrote them.
    #[default]
    AsHeard,
    /// "3"
    Digits,
    /// "three"
    Words,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "SavedComputers", into = "SavedComputers")]
pub struct Computers {
    /// Who transcribes, the first choice first. Whoever isn't in it is left
    /// out. Without anyone it's this computer.
    pub order: Vec<Who>,
    /// Let paired computers use this one.
    pub share: bool,
    pub port: u16,
}

/// [`Computers`] in the file. Yappr up to 1.4 only knows one other computer. It
/// still finds what it knows, should someone go back to it, and what it wrote
/// becomes the order that does the same.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct SavedComputers {
    /// Yappr 1.4 doesn't know this and leaves it out when it saves.
    order: Option<Vec<Who>>,
    /// The first one in the order, or `None` for this computer.
    transcribe_on: Option<String>,
    /// Whether this computer is in the order.
    step_in: bool,
    share: bool,
    port: u16,
}

impl Default for SavedComputers {
    fn default() -> Self {
        Self {
            order: None,
            transcribe_on: None,
            step_in: true,
            share: false,
            port: DEFAULT_PORT,
        }
    }
}

impl From<SavedComputers> for Computers {
    fn from(saved: SavedComputers) -> Self {
        let old = || {
            let other = saved.transcribe_on.map(Who::Computer);
            let here = saved.step_in.then_some(Who::Here);
            other.into_iter().chain(here).collect()
        };
        let mut order: Vec<Who> = saved.order.unwrap_or_else(old);
        let mut seen = HashSet::new();
        order.retain(|w| seen.insert(w.clone()));
        Self {
            order,
            share: saved.share,
            port: saved.port,
        }
    }
}

impl From<Computers> for SavedComputers {
    fn from(computers: Computers) -> Self {
        let first = computers.order.first();
        Self {
            transcribe_on: first.and_then(Who::computer).map(str::to_owned),
            step_in: computers.order.contains(&Who::Here),
            order: Some(computers.order),
            share: computers.share,
            port: computers.port,
        }
    }
}

impl Computers {
    /// The others stay in their order.
    pub fn put_first(&mut self, who: Who) {
        self.leave_out(&who);
        self.order.insert(0, who);
    }

    pub fn leave_out(&mut self, who: &Who) {
        self.order.retain(|w| w != who);
    }
}

pub const DEFAULT_PORT: u16 = 7411;

/// Names and jargon to correct in every transcript.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Vocabulary {
    pub enabled: bool,
    /// Matched loosely: a term survives being slightly misheard.
    pub terms: Vec<String>,
    /// Matched exactly, for short words that loose matching would confuse.
    pub replacements: Vec<Replacement>,
    /// The share of a term that may be wrong and still match.
    pub max_error_ratio: f64,
    pub min_term_chars: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Replacement {
    pub from: String,
    pub to: String,
}

/// How a text comes out. See [`crate::output`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Output {
    /// Whether `words` are left out.
    pub leave_out: bool,
    pub words: Vec<String>,
    pub letters: Letters,
    pub full_stop: FullStop,
    /// So the next text doesn't stick to this one.
    pub space_after: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Letters {
    /// As the model wrote them.
    #[default]
    AsHeard,
    CapitalStart,
    Small,
}

/// The one at the end of the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FullStop {
    #[default]
    AsHeard,
    Always,
    Never,
}

/// Programs of the user's own that change every text.
#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plugins {
    /// The names of those that are on, in the order they run. A file that is
    /// new in the folder is never in here by itself.
    pub on: Vec<String>,
}

/// Why a word or a replacement wasn't added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Empty, or far too long.
    Odd,
    /// It's there already, spelled the same.
    Known,
    /// There are too many.
    Full,
}

impl Default for Dictation {
    fn default() -> Self {
        Self {
            key: "F8".into(),
            cancel_key: None,
            press: Press::Hold,
            microphone: None,
            microphone_name: None,
            insert: Insert::Type,
            typing_tool: TypingTool::Auto,
            script: None,
            clean_up: false,
            keep_history: true,
            overlay: true,
            live_text: true,
            pause_media: false,
            spoken_symbols: false,
            numbers: Numbers::AsHeard,
            max_seconds: 300,
            unload_model_after_seconds: 600,
        }
    }
}

impl Default for Computers {
    fn default() -> Self {
        SavedComputers::default().into()
    }
}

impl Default for Vocabulary {
    fn default() -> Self {
        Self {
            enabled: true,
            terms: Vec::new(),
            replacements: Vec::new(),
            max_error_ratio: 0.25,
            min_term_chars: 5,
        }
    }
}

impl Default for Output {
    fn default() -> Self {
        // "er" isn't among them, because it's a word in German. The window
        // shows the last one first.
        let words = ["öhm", "ähm", "äh", "hm", "erm", "uhm", "uh", "um"];
        Self {
            leave_out: false,
            words: words.map(str::to_owned).into(),
            letters: Letters::AsHeard,
            full_stop: FullStop::AsHeard,
            space_after: false,
        }
    }
}

impl Output {
    /// Adds a word to leave out. Case doesn't matter.
    pub fn skip(&mut self, word: &str) -> Result<(), Refused> {
        let quotes_and_marks = |c: char| "\"'“”„‚‘’«».,;:!?…".contains(c);
        let word = clean_word(word.trim().trim_matches(quotes_and_marks)).ok_or(Refused::Odd)?;
        // Anything else is never found as a word.
        if !word
            .chars()
            .all(|c| c.is_alphanumeric() || " -'’".contains(c))
        {
            return Err(Refused::Odd);
        }
        let small = word.to_lowercase();
        if self.words.iter().any(|w| w.to_lowercase() == small) {
            return Err(Refused::Known);
        }
        if self.words.len() >= WORDS_AT_MOST {
            return Err(Refused::Full);
        }
        self.words.push(word);
        Ok(())
    }
}

impl Vocabulary {
    /// What paired phones get to see.
    pub fn shared(&self) -> Vec<String> {
        let fine = |t: &&String| clean_word(t).is_some_and(|c| c == **t);
        let terms = self.terms.iter().filter(fine);
        terms.take(WORDS_AT_MOST).cloned().collect()
    }

    /// What is spelled exactly as the user wants it.
    pub fn fixed(&self) -> Vec<&str> {
        if !self.enabled {
            return Vec::new();
        }
        let new = self.replacements.iter().map(|r| r.to.as_str());
        self.terms.iter().map(String::as_str).chain(new).collect()
    }

    /// Adds a word. In another spelling it takes the place of the old one.
    pub fn teach(&mut self, word: &str) -> Result<(), Refused> {
        let word = clean_word(word).ok_or(Refused::Odd)?;
        if self.terms.contains(&word) {
            return Err(Refused::Known);
        }
        let small = word.to_lowercase();
        let full = self.terms.len() >= WORDS_AT_MOST;
        match self.terms.iter_mut().find(|t| t.to_lowercase() == small) {
            Some(term) => *term = word,
            None if !full => self.terms.push(word),
            None => return Err(Refused::Full),
        }
        Ok(())
    }

    pub fn unteach(&mut self, word: &str) {
        self.terms.retain(|t| t != word);
    }

    /// Adds a replacement. Case doesn't matter in what is heard, so there is
    /// one for each, and a new one takes the place of the old one.
    pub fn replace(&mut self, from: &str, to: &str) -> Result<(), Refused> {
        // Nothing at all would be found between any two letters.
        let from = clean_word(from).ok_or(Refused::Odd)?;
        let to = to.trim().to_owned();
        if to.is_empty() {
            return Err(Refused::Odd);
        }
        let new = Replacement { from, to };
        if self.replacements.contains(&new) {
            return Err(Refused::Known);
        }
        let small = new.from.to_lowercase();
        let mut all = self.replacements.iter_mut();
        match all.find(|r| r.from.to_lowercase() == small) {
            Some(old) => *old = new,
            None => self.replacements.push(new),
        }
        Ok(())
    }
}

impl Plugins {
    /// Switches one on, as the last one, or off.
    pub fn switch(&mut self, name: &str, on: bool) {
        self.on.retain(|n| n != name);
        if on {
            self.on.push(name.to_owned());
        }
    }

    /// Lets it run before the one that ran before it.
    pub fn move_up(&mut self, name: &str) {
        if let Some(at @ 1..) = self.on.iter().position(|n| n == name) {
            self.on.swap(at, at - 1);
        }
    }

    /// Someone may have written one down twice.
    fn tidy(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.on.retain(|name| seen.insert(name.clone()));
    }
}

const HEADER: &str =
    "# Yappr's settings. The app rewrites this file when you change something in it.\n\n";

impl Settings {
    /// What to listen for. Empty means any language.
    pub fn listen_for(&self) -> Vec<String> {
        match &self.language {
            Some(language) => vec![language.clone()],
            // Someone who picks "Detect" with one language expects more.
            None if self.languages.len() == 1 => Vec::new(),
            None => self.languages.clone(),
        }
    }

    fn parse(text: &str) -> Result<Self> {
        let mut settings: Self = toml::from_str(text)?;
        let d = &mut settings.dictation;
        d.max_seconds = d.max_seconds.clamp(5, 1800);
        d.tidy_keys();
        settings.plugins.tidy();
        Ok(settings)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_private(
            path,
            (HEADER.to_owned() + &toml::to_string_pretty(self)?).as_bytes(),
        )
    }
}

/// How the settings came to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    Loaded,
    New,
    /// Taken over from the old Yappr. Its file was backed up under this name.
    Migrated(std::path::PathBuf),
    /// The file couldn't be read and was moved here.
    Damaged(std::path::PathBuf),
}

/// Loads the settings, taking over the old app's on the first start.
pub fn load(paths: &Paths) -> Result<(Settings, Origin)> {
    let path = paths.settings();
    match fs::read_to_string(&path) {
        Ok(text) => match Settings::parse(&text) {
            Ok(settings) => return Ok((settings, Origin::Loaded)),
            Err(e) => {
                log::error!("{} can't be read: {e:#}", path.display());
                let kept = unused_name(&path, "damaged");
                fs::rename(&path, &kept)?;
                let settings = Settings::default();
                settings.save(&path)?;
                return Ok((settings, Origin::Damaged(kept)));
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("can't read {}", path.display())),
    }
    for old in paths.old_settings() {
        let Ok(text) = fs::read_to_string(&old) else {
            continue;
        };
        let settings = migrate(&text);
        let backup = unused_name(&old, "before-1.0");
        write_private(&backup, text.as_bytes())?;
        settings.save(&path)?;
        return Ok((settings, Origin::Migrated(backup)));
    }
    let settings = Settings::default();
    settings.save(&path)?;
    Ok((settings, Origin::New))
}

pub(crate) fn unused_name(path: &Path, suffix: &str) -> std::path::PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    (0..)
        .map(|n| match n {
            0 => path.with_file_name(format!("{name}.{suffix}")),
            n => path.with_file_name(format!("{name}.{suffix}-{n}")),
        })
        .find(|p| !p.exists())
        .expect("some name is free")
}

/// Takes over what still exists in this version: microphone, recording limit,
/// insertion method, light or dark, and vocabulary. Each is read on its own, so
/// one odd value doesn't lose the others.
fn migrate(old: &str) -> Settings {
    let mut new = Settings::default();
    let Ok(old) = toml::from_str::<toml::Table>(old) else {
        log::warn!("the old settings can't be read; starting with the defaults");
        return new;
    };
    let get = |section: &str, key: &str| old.get(section).and_then(|s| s.get(key));

    new.dictation.microphone = get("audio", "device")
        .and_then(toml::Value::as_str)
        .filter(|name| !name.is_empty() && *name != "default")
        .map(str::to_owned);
    if let Some(seconds) = get("audio", "max_seconds").and_then(toml::Value::as_integer) {
        new.dictation.max_seconds = seconds.clamp(5, 1800) as u32;
    }
    // Every other method went through the clipboard.
    new.dictation.insert = match get("inject", "backend").and_then(toml::Value::as_str) {
        None | Some("wtype") => Insert::Type,
        Some(_) => Insert::Paste,
    };
    // The old one's other themes are gone.
    new.theme = match get("ui", "theme").and_then(toml::Value::as_str) {
        Some("yappr-light") => ThemeChoice::Light,
        Some("yappr-dark") => ThemeChoice::Dark,
        _ => ThemeChoice::System,
    };
    if let Some(vocabulary) = old.get("vocabulary") {
        match vocabulary.clone().try_into() {
            Ok(vocabulary) => new.vocabulary = vocabulary,
            Err(e) => log::warn!("the old vocabulary can't be read: {e}"),
        }
    }
    new
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::testing::Temp;

    const OLD: &str = r#"
[audio]
device = "alsa_input.usb-Blue_Yeti"
max_seconds = 90
vad_padding_ms = 200

[asr]
model = "parakeet-tdt-v3"

[inject]
backend = "ydotool"
trailing_space = false

[ui]
theme = "yappr-light"

[vocabulary]
enabled = true
terms = ["Hyprland", "sanity.ventures"]
max_error_ratio = 0.3
min_term_chars = 6

[[vocabulary.replacements]]
from = "squi"
to = "GUI"
"#;

    #[test]
    fn plugins_stay_in_the_order_the_user_gave_them() {
        assert!(Settings::default().plugins.on.is_empty());
        let mut plugins = Settings::parse("[plugins]\non = [\"a\", \"b\", \"a\"]")
            .unwrap()
            .plugins;
        plugins.switch("c", true);
        assert_eq!(plugins.on, ["a", "b", "c"]);
        plugins.move_up("c");
        plugins.move_up("a");
        plugins.move_up("missing");
        assert_eq!(plugins.on, ["a", "c", "b"]);
        plugins.switch("a", false);
        assert_eq!(plugins.on, ["c", "b"]);
    }

    fn check_migrated(paths: &Paths, old: &Path) {
        let (settings, origin) = load(paths).unwrap();
        assert_eq!(
            settings.dictation.microphone.as_deref(),
            Some("alsa_input.usb-Blue_Yeti")
        );
        assert_eq!(settings.dictation.max_seconds, 90);
        assert_eq!(settings.dictation.insert, Insert::Paste);
        assert_eq!(settings.theme, ThemeChoice::Light);
        assert_eq!(settings.vocabulary.terms, ["Hyprland", "sanity.ventures"]);
        assert_eq!(settings.vocabulary.replacements[0].to, "GUI");
        assert_eq!(settings.vocabulary.min_term_chars, 6);
        assert!(!settings.setup_done);
        let Origin::Migrated(backup) = origin else {
            panic!("{origin:?}");
        };
        assert_eq!(fs::read_to_string(backup).unwrap(), OLD);
        assert_eq!(fs::read_to_string(old).unwrap(), OLD);
        // Only once.
        assert_eq!(load(paths).unwrap(), (settings, Origin::Loaded));
    }

    #[test]
    fn old_settings_are_taken_over_from_the_state_folder() {
        let temp = Temp::new();
        let paths = temp.paths();
        let old = paths.state.join("config.toml");
        fs::write(&old, OLD).unwrap();
        // The older place loses.
        fs::write(
            paths.config.join("config.toml"),
            "[audio]\nmax_seconds = 7\n",
        )
        .unwrap();
        check_migrated(&paths, &old);
    }

    #[test]
    fn old_settings_are_taken_over_from_the_config_folder() {
        let temp = Temp::new();
        let paths = temp.paths();
        let old = paths.config.join("config.toml");
        fs::write(&old, OLD).unwrap();
        check_migrated(&paths, &old);
    }

    #[test]
    fn one_odd_old_value_does_not_lose_the_others() {
        let settings = migrate(
            "[audio]\ndevice = 5\nmax_seconds = 60\n[inject]\nbackend = \"wtype\"\n\
             [vocabulary]\nterms = \"oops\"\n",
        );
        assert_eq!(settings.dictation.microphone, None);
        assert_eq!(settings.dictation.max_seconds, 60);
        assert_eq!(settings.dictation.insert, Insert::Type);
        assert_eq!(settings.vocabulary, Vocabulary::default());
        assert_eq!(migrate("not toml ["), Settings::default());
    }

    #[test]
    fn a_new_installation_starts_with_the_defaults() {
        let temp = Temp::new();
        let paths = temp.paths();
        let (settings, origin) = load(&paths).unwrap();
        assert_eq!((settings, origin), (Settings::default(), Origin::New));
        assert!(paths.settings().exists());
    }

    #[test]
    fn live_text_is_on_until_someone_turns_it_off() {
        assert!(Settings::default().dictation.live_text);
        let before = Settings::parse("[dictation]\noverlay = true\n").unwrap();
        assert!(
            before.dictation.live_text,
            "settings from before it existed"
        );
        let off = Settings::parse("[dictation]\nlive_text = false\n").unwrap();
        assert!(!off.dictation.live_text);
    }

    #[test]
    fn a_damaged_file_is_kept_and_replaced() {
        let temp = Temp::new();
        let paths = temp.paths();
        fs::write(paths.settings(), "languages = 3").unwrap();
        let (settings, origin) = load(&paths).unwrap();
        assert_eq!(settings, Settings::default());
        let Origin::Damaged(kept) = origin else {
            panic!("{origin:?}");
        };
        assert_eq!(fs::read_to_string(kept).unwrap(), "languages = 3");
    }

    #[test]
    fn settings_from_another_version_still_load() {
        let settings = Settings::parse(
            "languages = [\"de\"]\nfrom_the_future = 1\n[dictation]\nkey = \"F7\"\n",
        )
        .unwrap();
        assert_eq!(settings.languages, ["de"]);
        assert_eq!(settings.dictation.key, "F7");
        assert_eq!(settings.dictation.cancel_key, None);
        assert_eq!(settings.dictation.max_seconds, 300);
        assert!(!settings.dictation.pause_media);
    }

    #[test]
    fn a_theme_is_kept_under_its_name() {
        let temp = Temp::new();
        let paths = temp.paths();
        for (name, theme) in [
            ("system", ThemeChoice::System),
            ("light", ThemeChoice::Light),
            ("dark", ThemeChoice::Dark),
            ("cream", ThemeChoice::Cream),
            ("rose", ThemeChoice::Rose),
            ("ocean", ThemeChoice::Ocean),
            ("plum", ThemeChoice::Plum),
        ] {
            assert!(ThemeChoice::ALL.contains(&theme));
            assert_eq!(ThemeChoice::named(name), theme);
            let settings = Settings {
                theme,
                ..Settings::default()
            };
            settings.save(&paths.settings()).unwrap();
            let text = fs::read_to_string(paths.settings()).unwrap();
            assert!(text.contains(&format!("\ntheme = \"{name}\"\n")), "{text}");
            assert_eq!(load(&paths).unwrap(), (settings, Origin::Loaded));
        }
    }

    #[test]
    fn a_theme_from_a_later_version_does_not_lose_the_other_settings() {
        let settings = Settings::parse("theme = \"sunset\"\nlanguages = [\"de\"]\n").unwrap();
        assert_eq!(settings.theme, ThemeChoice::System);
        assert_eq!(settings.languages, ["de"]);
        // Nor does having none.
        assert_eq!(Settings::parse("").unwrap().theme, ThemeChoice::System);
    }

    #[test]
    fn an_old_theme_that_is_gone_becomes_the_default() {
        let theme = |name| migrate(&format!("[ui]\ntheme = \"{name}\"\n")).theme;
        assert_eq!(theme("yappr-dark"), ThemeChoice::Dark);
        assert_eq!(theme("system"), ThemeChoice::System);
        assert_eq!(theme("catppuccin-mocha"), ThemeChoice::System);
    }

    #[test]
    fn keys_written_by_hand_are_spelled_like_everyone_expects() {
        let keys = |key: &str, cancel: &str| {
            let text = format!("[dictation]\nkey = '{key}'\ncancel_key = '{cancel}'\n");
            let d = Settings::parse(&text).unwrap().dictation;
            (d.key, d.cancel_key)
        };
        assert_eq!(
            keys("ctrl+super+Space", "Super + Esc"),
            ("SUPER + CTRL + space".into(), Some("SUPER + Escape".into()))
        );
        assert_eq!(keys("banana", "banana"), ("F8".into(), None));
    }

    #[test]
    fn settings_survive_a_round_trip() {
        let mut settings = Settings::default();
        settings.computers.order = vec![Who::Computer("abc".into()), Who::Here];
        settings.dictation.press = Press::Once;
        settings.dictation.key = "SUPER + CTRL + space".into();
        settings.dictation.cancel_key = Some("SUPER + Escape".into());
        settings.vocabulary.replacements.push(Replacement {
            from: "a \"b\"".into(),
            to: "ü\n".into(),
        });
        let text = toml::to_string_pretty(&settings).unwrap();
        assert_eq!(Settings::parse(&text).unwrap(), settings);
    }

    /// `[computers]` as Yappr 1.4 writes it.
    fn old(transcribe_on: &str, step_in: bool) -> String {
        format!("[computers]\n{transcribe_on}\nstep_in = {step_in}\nshare = true\nport = 7411\n")
    }

    #[test]
    fn the_chosen_computer_becomes_an_order_that_does_the_same() {
        let order = |text: &str| Settings::parse(text).unwrap().computers.order;
        let desktop = || Who::Computer("abc".into());
        let chosen = "transcribe_on = \"abc\"";
        assert_eq!(order(&old(chosen, true)), [desktop(), Who::Here]);
        assert_eq!(order(&old(chosen, false)), [desktop()]);
        assert_eq!(order(&old("", true)), [Who::Here]);
        assert_eq!(order(&old("", false)), []);
        assert_eq!(order(""), [Who::Here]);
        assert!(Settings::parse(&old(chosen, true)).unwrap().computers.share);
    }

    #[test]
    fn going_back_to_the_older_version_finds_what_it_knows() {
        /// What Yappr 1.4 reads and writes.
        #[derive(Debug, PartialEq, Serialize, Deserialize)]
        struct Old {
            transcribe_on: Option<String>,
            step_in: bool,
            share: bool,
            port: u16,
        }
        #[derive(Serialize, Deserialize)]
        struct File {
            computers: Old,
        }
        let computer = |id: &str| Who::Computer(id.into());
        for (order, transcribe_on, step_in, again) in [
            (
                vec![computer("a"), computer("b"), Who::Here],
                Some("a"),
                true,
                vec![computer("a"), Who::Here],
            ),
            (
                vec![computer("b"), computer("a")],
                Some("b"),
                false,
                vec![computer("b")],
            ),
            (vec![Who::Here, computer("a")], None, true, vec![Who::Here]),
            (vec![], None, false, vec![]),
        ] {
            let mut settings = Settings::default();
            settings.computers.order = order;
            let text = toml::to_string_pretty(&settings).unwrap();
            assert_eq!(Settings::parse(&text).unwrap(), settings);
            let file: File = toml::from_str(&text).unwrap();
            assert_eq!(file.computers.transcribe_on.as_deref(), transcribe_on);
            assert_eq!(file.computers.step_in, step_in);
            // It changes something, and later there is an update again.
            let text = toml::to_string_pretty(&file).unwrap();
            assert_eq!(Settings::parse(&text).unwrap().computers.order, again);
        }
    }

    #[test]
    fn nobody_is_in_the_order_twice() {
        let text = "[computers]\norder = [\"a\", \"here\", \"a\"]\n";
        let mut computers = Settings::parse(text).unwrap().computers;
        let a = || Who::Computer("a".into());
        assert_eq!(computers.order, [a(), Who::Here]);
        computers.put_first(Who::Here);
        assert_eq!(computers.order, [Who::Here, a()]);
        computers.leave_out(&a());
        assert_eq!(computers.order, [Who::Here]);
    }

    #[test]
    fn older_settings_leave_every_text_as_it_is() {
        let old = "[vocabulary]\nterms = [\"Hyprland\"]\n";
        let output = Settings::parse(old).unwrap().output;
        assert_eq!(output, Output::default());
        assert!(!output.leave_out && !output.space_after);
        assert_eq!(output.letters, Letters::AsHeard);
        assert_eq!(output.full_stop, FullStop::AsHeard);
        assert!(output.words.contains(&"um".into()));
    }

    #[test]
    fn how_a_text_comes_out_keeps_its_names() {
        let written = "[output]\nleave_out = true\nwords = []\nletters = \"capital_start\"\n\
            full_stop = \"never\"\nspace_after = true\n";
        let mut settings = Settings::parse(written).unwrap();
        let expected = Output {
            leave_out: true,
            words: Vec::new(),
            letters: Letters::CapitalStart,
            full_stop: FullStop::Never,
            space_after: true,
        };
        assert_eq!(settings.output, expected);
        let text = toml::to_string_pretty(&settings).unwrap();
        assert!(text.contains(written), "{text}");

        settings.output.letters = Letters::Small;
        settings.output.full_stop = FullStop::Always;
        let text = toml::to_string_pretty(&settings).unwrap();
        assert!(text.contains("\"small\"") && text.contains("\"always\""));
        assert_eq!(Settings::parse(&text).unwrap(), settings);
    }

    #[test]
    fn a_word_to_leave_out_is_there_once() {
        let mut output = Output::default();
        let before = output.words.len();
        assert_eq!(output.skip(" “You  know,” "), Ok(()));
        assert_eq!(output.words[before..], ["You know"]);
        assert_eq!(output.skip("you know"), Err(Refused::Known));
        assert_eq!(output.skip("Um..."), Err(Refused::Known));
        for odd in ["", " ", "...", "c++", "a@b", &"a".repeat(500)] {
            assert_eq!(output.skip(odd), Err(Refused::Odd), "{odd}");
        }
        assert_eq!(output.words.len(), before + 1);
    }

    #[test]
    fn a_word_is_there_once_in_the_latest_spelling() {
        let mut v = Vocabulary::default();
        assert_eq!(v.teach("  hyprland "), Ok(()));
        assert_eq!(v.teach("Kubernetes"), Ok(()));
        assert_eq!(v.teach("Hyprland"), Ok(()));
        assert_eq!(v.terms, ["Hyprland", "Kubernetes"]);
        assert_eq!(v.teach("Hyprland"), Err(Refused::Known));
        assert_eq!(v.teach(" "), Err(Refused::Odd));
        assert_eq!(v.teach(&"a".repeat(500)), Err(Refused::Odd));
        assert_eq!(v.terms.len(), 2);
    }

    #[test]
    fn a_full_list_of_words_still_takes_another_spelling() {
        let mut v = Vocabulary {
            terms: (0..WORDS_AT_MOST).map(|n| format!("word{n}")).collect(),
            ..Vocabulary::default()
        };
        assert_eq!(v.teach("another"), Err(Refused::Full));
        assert_eq!(v.teach("Word7"), Ok(()));
        assert_eq!(v.terms.len(), WORDS_AT_MOST);
        assert_eq!(v.terms[7], "Word7");
    }

    #[test]
    fn what_is_heard_has_one_replacement() {
        let mut v = Vocabulary::default();
        assert_eq!(v.replace("k8", "k8s"), Ok(()));
        assert_eq!(v.replace("vs  coat", " VS Code "), Ok(()));
        assert_eq!(v.replace("K8", "Kubernetes"), Ok(()));
        let all: Vec<_> = v.replacements.iter().map(|r| (&*r.from, &*r.to)).collect();
        assert_eq!(all, [("K8", "Kubernetes"), ("vs coat", "VS Code")]);
        assert_eq!(v.replace("K8", "Kubernetes"), Err(Refused::Known));
        assert_eq!(v.replace("", "x"), Err(Refused::Odd));
        assert_eq!(v.replace("x", "  "), Err(Refused::Odd));
        assert_eq!(v.replacements.len(), 2);
    }

    #[test]
    fn ways_to_insert_keep_their_names() {
        let read = |line: &str| Settings::parse(&format!("[dictation]\n{line}\n")).unwrap();
        for (name, insert) in [
            ("type", Insert::Type),
            ("paste", Insert::Paste),
            ("ctrl_v", Insert::CtrlV),
            ("ctrl_shift_v", Insert::CtrlShiftV),
            ("shift_insert", Insert::ShiftInsert),
            ("script", Insert::Script),
            ("none", Insert::None),
        ] {
            let mut settings = read(&format!("insert = \"{name}\""));
            assert_eq!(settings.dictation.insert, insert);
            settings.dictation.script = Some("~/bin/insert".into());
            let text = toml::to_string_pretty(&settings).unwrap();
            assert!(text.contains(&format!("insert = \"{name}\"")), "{text}");
            assert_eq!(Settings::parse(&text).unwrap(), settings);
        }
        for (name, tool) in [
            ("auto", TypingTool::Auto),
            ("wtype", TypingTool::Wtype),
            ("kwtype", TypingTool::Kwtype),
            ("dotool", TypingTool::Dotool),
            ("ydotool", TypingTool::Ydotool),
            ("xdotool", TypingTool::Xdotool),
        ] {
            let settings = read(&format!("typing_tool = \"{name}\""));
            assert_eq!(settings.dictation.typing_tool, tool);
            let text = toml::to_string_pretty(&settings).unwrap();
            assert!(
                text.contains(&format!("typing_tool = \"{name}\"")),
                "{text}"
            );
        }
    }

    #[test]
    fn settings_from_before_there_were_tools_behave_the_same() {
        let settings = Settings::parse("[dictation]\ninsert = \"paste\"\n").unwrap();
        assert_eq!(settings.dictation.insert, Insert::Paste);
        assert_eq!(settings.dictation.typing_tool, TypingTool::Auto);
        assert_eq!(settings.dictation.script, None);
        assert_eq!(Settings::default().dictation.insert, Insert::Type);
    }

    #[test]
    fn symbols_and_numbers_stay_as_heard_until_someone_changes_that() {
        let mut settings = Settings::parse("[dictation]\ninsert = \"paste\"\n").unwrap();
        assert!(!settings.dictation.spoken_symbols);
        assert_eq!(settings.dictation.numbers, Numbers::AsHeard);
        settings.dictation.spoken_symbols = true;
        for (numbers, name) in [
            (Numbers::AsHeard, "as_heard"),
            (Numbers::Digits, "digits"),
            (Numbers::Words, "words"),
        ] {
            settings.dictation.numbers = numbers;
            let text = toml::to_string_pretty(&settings).unwrap();
            assert!(text.contains(&format!("numbers = \"{name}\"")), "{text}");
            assert_eq!(Settings::parse(&text).unwrap(), settings);
        }
    }
}
