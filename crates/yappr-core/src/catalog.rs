//! The speech models that can be installed. The list comes from Handy's
//! `@handy-computer/models` and is part of the app.

use crate::languages;
use serde::Deserialize;
use std::{collections::HashMap, sync::OnceLock};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub methodology: Methodology,
    /// Tells languages apart for models that can't.
    pub language_detector: String,
    pub models: Vec<Model>,
    pub results: HashMap<String, Results>,
}

/// The constants of Handy's ranking.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Methodology {
    pub dictation_seconds: f64,
    pub speed_trade_error_share: f64,
    pub error_offset_percent: f64,
    pub instant_wait_seconds: f64,
    pub worst_language_weight: f64,
    pub overall_max_wait_seconds: f64,
    pub max_language_error_percent: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    pub name: String,
    pub repository: String,
    pub revision: String,
    pub license: String,
    pub family: String,
    #[serde(default)]
    pub languages: Vec<String>,
    pub capabilities: Capabilities,
    #[serde(default)]
    pub max_audio_seconds: Option<f64>,
    pub quant: String,
    pub role: String,
    #[serde(default)]
    pub curated: bool,
    pub files: HashMap<String, File>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    #[serde(default)]
    pub language_detection: bool,
    /// Can write along while someone speaks.
    #[serde(default)]
    pub streaming: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct File {
    pub filename: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Deserialize)]
pub struct Results {
    #[serde(default)]
    pub accuracy: HashMap<String, Accuracy>,
    #[serde(default)]
    pub performance: Performance,
}

/// Word errors in percent.
#[derive(Debug, Deserialize)]
pub struct Accuracy {
    pub error: f64,
}

/// Seconds of speech handled per second, on the benchmark computer.
#[derive(Debug, Default, Clone, Copy, Deserialize)]
pub struct Performance {
    pub accelerated: Option<f64>,
    pub cpu: Option<f64>,
}

pub fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../../../assets/models/catalog.json"))
            .expect("the built-in model list is valid; a test makes sure")
    })
}

impl Catalog {
    pub fn get(&self, id: &str) -> Option<&Model> {
        self.models.iter().find(|m| m.id == id)
    }

    /// Everything that turns speech into text, Handy's picks first.
    pub fn speech_models(&self) -> impl Iterator<Item = &Model> {
        let speech = |curated| {
            self.models
                .iter()
                .filter(move |m| m.role == "asr" && m.curated == curated)
        };
        speech(true).chain(speech(false))
    }

    pub fn detector(&self) -> &Model {
        self.get(&self.language_detector)
            .expect("the built-in model list has a language detector; a test makes sure")
    }
}

/// How a model gets to know the language of a recording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LanguagePlan {
    /// The model knows only this one, or only one is spoken.
    Fixed(String),
    /// The model works it out by itself.
    Model,
    /// The separate detector picks one of these: `(its label, the model's code)`.
    Detector(Vec<(String, String)>),
}

impl Model {
    pub fn file(&self) -> &File {
        &self.files[&self.quant]
    }

    pub fn url(&self, host: &str) -> String {
        format!(
            "{host}/{}/resolve/{}/{}",
            self.repository,
            self.revision,
            self.file().filename
        )
    }

    pub fn non_commercial(&self) -> bool {
        self.license.to_lowercase().contains("-nc")
    }

    /// The model's own code for `language`.
    pub fn code_for(&self, language: &str) -> Option<&str> {
        let wanted = languages::identity(language);
        let same = |code: &&String| languages::identity(code) == wanted;
        self.languages
            .iter()
            .find(|c| c.eq_ignore_ascii_case(language))
            .or_else(|| self.languages.iter().find(same))
            .map(String::as_str)
    }

    pub fn knows_all(&self, languages: &[String]) -> bool {
        languages.iter().all(|l| self.code_for(l).is_some())
    }

    /// How many languages it knows, counting regional variants once.
    pub fn language_count(&self) -> usize {
        let mut codes: Vec<String> = self
            .languages
            .iter()
            .map(|l| languages::identity(l))
            .collect();
        codes.sort();
        codes.dedup();
        codes.len()
    }

    pub fn plan(&self, spoken: &[String]) -> LanguagePlan {
        let mut known: Vec<(String, String)> = Vec::new();
        // Nothing chosen means anything goes.
        let spoken = if spoken.is_empty() {
            &self.languages
        } else {
            spoken
        };
        for language in spoken {
            let identity = languages::identity(language);
            if let Some(code) = self.code_for(language)
                && !known.iter().any(|(i, _)| *i == identity)
            {
                known.push((identity, code.to_owned()));
            }
        }
        match known.as_slice() {
            // Nobody asked for a language it knows. Best to let it try.
            [] if self.capabilities.language_detection => return LanguagePlan::Model,
            [] => return LanguagePlan::Fixed(self.languages.first().cloned().unwrap_or_default()),
            [(_, only)] => return LanguagePlan::Fixed(only.clone()),
            _ if self.capabilities.language_detection => return LanguagePlan::Model,
            _ => {}
        }
        let labels = &catalog().detector().languages;
        let detectable: Vec<(String, String)> = known
            .iter()
            .filter_map(|(identity, code)| {
                let label = labels
                    .iter()
                    .find(|l| languages::identity(l) == *identity)?;
                Some((label.clone(), code.clone()))
            })
            .collect();
        if detectable.len() > 1 {
            LanguagePlan::Detector(detectable)
        } else {
            LanguagePlan::Fixed(known[0].1.clone())
        }
    }

    /// Whether every one of `spoken` can really be told apart.
    pub fn can_switch_between(&self, spoken: &[String]) -> bool {
        match self.plan(spoken) {
            LanguagePlan::Fixed(_) => spoken.len() < 2,
            LanguagePlan::Model => true,
            LanguagePlan::Detector(found) => found.len() == spoken.len(),
        }
    }

    pub fn needs_detector(&self, spoken: &[String]) -> bool {
        matches!(self.plan(spoken), LanguagePlan::Detector(_))
    }

    /// Whether `search` is in the name or one of the languages. "Live text"
    /// finds the models that can do it.
    pub fn matches(&self, search: &str) -> bool {
        let search = search.trim().to_lowercase();
        search.split_whitespace().all(|word| {
            self.name.to_lowercase().contains(word)
                || (self.capabilities.streaming && ["live", "text"].contains(&word))
                || self
                    .languages
                    .iter()
                    .filter_map(|l| languages::find(l))
                    .any(|l| {
                        l.name.to_lowercase().starts_with(word)
                            || l.native.to_lowercase().starts_with(word)
                    })
        })
    }
}

/// "886 MB", "1.14 GB".
pub fn size(bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    if mb < 999.5 {
        format!("{mb:.0} MB")
    } else if mb < 9_950. {
        format!(
            "{} GB",
            format!("{:.2}", mb / 1000.)
                .trim_end_matches('0')
                .trim_end_matches('.')
        )
    } else {
        format!("{:.0} GB", mb / 1000.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn langs(codes: &[&str]) -> Vec<String> {
        codes.iter().map(|c| c.to_string()).collect()
    }

    #[test]
    fn every_speech_model_can_be_downloaded() {
        let c = catalog();
        let models: Vec<_> = c.speech_models().collect();
        assert_eq!(models.len(), 78);
        assert_eq!(models.iter().filter(|m| m.curated).count(), 31);
        assert!(models[..31].iter().all(|m| m.curated));
        for m in models.into_iter().chain([c.detector()]) {
            let f = m.file();
            assert!(f.size > 1_000_000, "{}", m.id);
            assert!(f.sha256.len() == 64 && f.sha256.chars().all(|c| c.is_ascii_hexdigit()));
            assert!(f.filename.ends_with(".gguf") && !f.filename.contains(['/', '\\']));
            assert_eq!(m.revision.len(), 40, "{}", m.id);
            assert!(
                m.id.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
            );
            assert!(!m.languages.is_empty());
        }
    }

    #[test]
    fn every_language_has_a_name() {
        for m in catalog().speech_models() {
            for l in &m.languages {
                assert!(languages::find(l).is_some(), "{l} in {}", m.id);
            }
        }
        for l in languages::ALL {
            assert!(
                catalog()
                    .speech_models()
                    .any(|m| m.code_for(l.code).is_some()),
                "{}",
                l.name
            );
        }
    }

    #[test]
    fn one_language_fixes_the_model_to_it() {
        let m = catalog().get("whisper-small").unwrap();
        assert_eq!(m.plan(&langs(&["nb"])), LanguagePlan::Fixed("no".into()));
        assert_eq!(m.plan(&langs(&["en", "de"])), LanguagePlan::Model);
        let m = catalog().get("nemotron-3.5-asr-streaming-0.6b").unwrap();
        assert_eq!(
            m.plan(&langs(&["pt-PT"])),
            LanguagePlan::Fixed("pt-PT".into())
        );
    }

    /// Live text only works with those that never need it.
    #[test]
    fn models_with_live_text_do_without_the_detector() {
        let live: Vec<_> = catalog()
            .speech_models()
            .filter(|m| m.capabilities.streaming)
            .collect();
        assert!(live.iter().any(|m| m.code_for("en").is_some()));
        assert!(live.iter().any(|m| m.code_for("de").is_some()));
        for m in catalog().speech_models() {
            assert_eq!(m.matches("live text"), m.capabilities.streaming, "{}", m.id);
        }
        for m in live {
            for languages in [&[][..], &["en"], &["de", "en"], &["ja", "de"]] {
                let plan = m.plan(&langs(languages));
                assert!(!matches!(plan, LanguagePlan::Detector(_)), "{}", m.id);
            }
        }
    }

    #[test]
    fn the_detector_helps_models_that_cannot_tell_languages_apart() {
        let m = catalog().get("canary-180m-flash").unwrap();
        let pair = |l: &str| (l.to_owned(), l.to_owned());
        assert_eq!(
            m.plan(&langs(&["en", "de", "pl"])),
            LanguagePlan::Detector(vec![pair("en"), pair("de")])
        );
        assert!(!m.can_switch_between(&langs(&["en", "de", "pl"])));
        assert!(m.can_switch_between(&langs(&["en", "de"])));
        assert_eq!(m.plan(&langs(&["de"])), LanguagePlan::Fixed("de".into()));
        assert_eq!(m.plan(&langs(&["pl"])), LanguagePlan::Fixed("en".into()));
    }

    #[test]
    fn models_are_found_by_name_and_language() {
        let m = catalog().get("whisper-large-v3-turbo").unwrap();
        for search in [
            "",
            "turbo",
            "WHISPER large",
            "germ",
            "deutsch",
            "whisper polish",
        ] {
            assert!(m.matches(search), "{search}");
        }
        assert!(!m.matches("canary") && !m.matches("klingon"));
    }

    #[test]
    fn sizes_are_short() {
        assert_eq!(size(886_000_000), "886 MB");
        assert_eq!(size(1_144_000_000), "1.14 GB");
        assert_eq!(size(2_400_000_000), "2.4 GB");
        assert_eq!(size(25_810_000_000), "26 GB");
    }

    #[test]
    fn non_commercial_licences_are_recognised() {
        let nc: Vec<_> = catalog()
            .speech_models()
            .filter(|m| m.non_commercial())
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(nc, ["canary-1b", "granite-speech-5.0-470m-turboctc-nc"]);
    }
}
