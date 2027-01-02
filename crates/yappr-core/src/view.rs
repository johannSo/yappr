//! A picture of everything the app shows. The app makes a new one after each
//! change, so drawing never waits for anything.

pub use crate::dictation::Phase;
use crate::{
    catalog::catalog,
    gnome,
    live::Words,
    net::{
        client::{self, Link},
        protocol::{About, Download, Kind, UpdateProblem},
    },
    recommend::Machine,
    settings::{Press, Settings},
};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, sync::Arc};
use yappr_link::order::{self, Able, Who};

/// A short line in the overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// The first choice can't, so this computer does it, or the one with this
    /// name.
    Using(Option<String>),
    /// Nothing could be transcribed. The recording is in the history.
    Failed {
        entry: i64,
        reason: String,
    },
    /// Typing didn't work, so the text is on the clipboard.
    Copied,
    /// It's there because the user wants it there.
    OnClipboard,
    Microphone,
    /// The text went on without it, and without this many others.
    Plugin(crate::plugins::Trouble, usize),
}

/// An audio file that someone dropped onto the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// Tells it apart from the one before, which may have the same name.
    pub id: u64,
    pub name: String,
    pub stage: FileStage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileStage {
    Reading,
    Transcribing {
        percent: u32,
    },
    Done {
        text: Arc<str>,
        /// Some of the file couldn't be read.
        damaged: bool,
    },
    Failed {
        reason: String,
        /// A second sentence about it.
        more: &'static str,
        /// It's worth another try.
        again: bool,
        /// What was understood before that.
        text: Option<Arc<str>>,
    },
}

impl File {
    pub fn is_busy(&self) -> bool {
        matches!(
            self.stage,
            FileStage::Reading | FileStage::Transcribing { .. }
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Remote {
    pub id: String,
    pub link: Link,
    pub about: About,
    pub status: crate::net::protocol::Status,
}

impl Remote {
    pub fn new(id: &str, view: client::View) -> Self {
        Self {
            id: id.to_owned(),
            link: view.link,
            about: view.about,
            status: view.status,
        }
    }

    pub fn is_connected(&self) -> bool {
        self.link == Link::Connected
    }

    pub fn able(&self) -> Able {
        order::able(self.link, &self.status)
    }

    fn speed(&self) -> Option<f64> {
        order::speed(&self.status)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Client {
    pub id: String,
    pub about: About,
    pub last_used: i64,
    pub connected: bool,
    /// Whether it may put text at this computer's cursor.
    pub may_type: bool,
}

/// What the update widget shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Updates {
    /// "1.1.0"
    pub version: String,
    pub stage: Stage,
    /// In the order they are updated, this one last.
    pub computers: Vec<Updating>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Stage {
    #[default]
    None,
    Ready,
    Running {
        name: String,
        percent: u32,
    },
    /// This computer is about to restart.
    Restarting {
        seconds: u32,
    },
    Finished,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Updating {
    /// `None` is this computer.
    pub id: Option<String>,
    pub name: String,
    pub kind: Kind,
    pub step: Step,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Step {
    Next,
    Working(u32),
    Restarting,
    Updated,
    /// Gets its update when it's back.
    Off,
    Failed(UpdateProblem),
}

/// Which commands the keys have sent so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Keys {
    pub start: u32,
    pub stop: u32,
    pub toggle: u32,
    pub cancel: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub settings: Settings,
    pub about: About,
    pub phase: Phase,
    pub notice: Option<Notice>,
    /// Speech models on this computer.
    pub installed: Vec<String>,
    pub downloads: Vec<Download>,
    /// `None` while the hardware is still being looked at.
    pub machine: Option<Machine>,
    pub remotes: Vec<Remote>,
    pub clients: Vec<Client>,
    /// Why sharing doesn't work although it is on.
    pub sharing_problem: Option<String>,
    /// Counts up when the history changes.
    pub history: u64,
    /// Entries being transcribed again.
    pub retrying: HashSet<i64>,
    pub file: Option<File>,
    pub keys: Keys,
    /// Counts up when someone asks for the window.
    pub show: u64,
    /// The last text spoken while trying out, in the setup.
    pub tried: Option<String>,
    /// What is being said right now, as far as it was understood.
    pub live: Option<Words>,
    pub autostart: bool,
    /// The old Yappr is still running and in the way.
    pub old_app: bool,
    /// `None` on every other desktop.
    pub gnome: Option<gnome::State>,
    pub clean_up: crate::app::CleanUp,
    pub updates: Updates,
    pub handy: crate::handy::Shown,
    pub plugins: crate::plugins::Shown,
    pub quitting: bool,
    /// Quitting only to come back as another version.
    pub restarting: bool,
}

impl View {
    /// The key to talk with. GNOME may have given Yappr another one.
    pub fn key(&self) -> &str {
        match self.gnome.as_ref().map(|g| &g.shortcut) {
            Some(gnome::Shortcut::On { key: Some(key), .. }) => key,
            _ => &self.settings.dictation.key,
        }
    }

    /// The key that cancels. GNOME may have given another one here as well.
    pub fn cancel_key(&self) -> String {
        match self.gnome.as_ref().map(|g| &g.shortcut) {
            Some(gnome::Shortcut::On {
                cancel: Some(key), ..
            }) => key.clone(),
            _ => self.settings.dictation.cancel_combination().to_string(),
        }
    }

    /// How the key works. A shortcut added to GNOME by hand can't tell when
    /// it's let go.
    pub fn press(&self) -> Press {
        match self.gnome.as_ref().map(|g| &g.shortcut) {
            Some(gnome::Shortcut::Missing | gnome::Shortcut::Refused) => Press::Once,
            _ => self.settings.dictation.press,
        }
    }

    /// "laptop" or "computer", for "this laptop".
    pub fn noun(&self) -> &'static str {
        self.about.kind.noun()
    }

    pub fn is_laptop(&self) -> bool {
        self.about.kind == Kind::Laptop
    }

    /// Who transcribes, the first choice first. There is always someone.
    pub fn order(&self) -> Vec<Who> {
        let mut order = self.settings.computers.order.clone();
        order.retain(|w| *w == Who::Here || self.computer(w).is_some());
        if order.is_empty() {
            order.push(Who::Here);
        }
        order
    }

    pub fn computer(&self, who: &Who) -> Option<&Remote> {
        let id = who.computer()?;
        self.remotes.iter().find(|r| r.id == id)
    }

    /// The other computer that should transcribe, if it's the first choice.
    pub fn chosen(&self) -> Option<&Remote> {
        self.computer(self.order().first()?)
    }

    pub fn able(&self, who: &Who) -> Able {
        match (who, self.computer(who)) {
            (Who::Here, _) if self.works_alone() => Able::Yes,
            (_, Some(remote)) => remote.able(),
            _ => Able::No,
        }
    }

    /// Who would transcribe right now.
    pub fn transcriber(&self) -> Who {
        let order = self.order();
        let first = order::first(&order, |w| self.able(w));
        first.cloned().unwrap_or(Who::Here)
    }

    /// Who fills in for the first choice, if that one can't transcribe.
    pub fn stepping_in(&self) -> Option<Who> {
        let who = self.transcriber();
        (Some(&who) != self.order().first() && self.able(&who) > Able::Off).then_some(who)
    }

    /// The other computer that works for this one right now, or should.
    pub fn partner(&self) -> Option<&Remote> {
        let stepping_in = self.stepping_in();
        let other = stepping_in.as_ref().and_then(|w| self.computer(w));
        other.or_else(|| self.chosen())
    }

    /// "desktop" or "this laptop".
    pub fn name(&self, who: &Who) -> String {
        match (who, self.computer(who)) {
            (_, Some(remote)) => remote.about.name.clone(),
            (Who::Here, _) => format!("this {}", self.noun()),
            _ => "the other computer".to_owned(),
        }
    }

    /// Seconds of speech per second, if that was ever measured.
    pub fn speed(&self, who: &Who) -> Option<f64> {
        if let Some(remote) = self.computer(who) {
            return remote.speed();
        }
        let measured = &self.machine.as_ref()?.measured;
        measured.get(self.settings.model.as_ref()?).copied()
    }

    /// Whether this computer can transcribe by itself.
    pub fn works_alone(&self) -> bool {
        self.settings
            .model
            .as_ref()
            .is_some_and(|m| self.installed.contains(m))
    }

    /// Whether the model on this computer can write along while someone
    /// speaks.
    pub fn can_write_along(&self) -> bool {
        let model = self.settings.model.as_ref();
        let model = model.filter(|_| self.works_alone());
        model.is_some_and(|m| catalog().get(m).is_some_and(|m| m.capabilities.streaming))
    }

    pub fn download(&self, model: &str) -> Option<&Download> {
        self.downloads.iter().find(|d| d.model == model)
    }
}

/// A model's name, or its id if a newer Yappr knows more than this one.
pub fn model_name(id: &str) -> String {
    catalog()
        .get(id)
        .map_or_else(|| id.to_owned(), |m| m.name.clone())
}
