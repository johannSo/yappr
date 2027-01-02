//! Sends finished texts through the user's plugins, as the last step before
//! they're used.
//!
//! Every text of this computer's user comes by here exactly once. What is
//! transcribed for a paired computer or phone doesn't: it has plugins of its
//! own, or none.

use super::{Event, For, Hub, NOTICE, Put, spawn};
use crate::{
    dictation::Input,
    engine::CancelToken,
    insert::Way,
    paths::{Paths, private_dir},
    plugins::{self, Done, Found, Runner, Task, Times},
    settings::Settings,
    view::Notice,
};
use std::{path::PathBuf, time::Instant};

pub(super) enum News {
    Found(Vec<Found>),
    /// With what it would be without clean-up.
    Done(For, Option<String>, Done),
}

pub(super) struct Plugins {
    folder: PathBuf,
    runner: Runner,
    /// Texts on their way through.
    running: usize,
}

impl Plugins {
    pub(super) fn start(paths: &Paths) -> Self {
        let folder = paths.plugins();
        // One that is there may be a link to a folder with rights of its own.
        if !folder.exists()
            && let Err(e) = private_dir(&folder)
        {
            log::warn!("there is no folder for plugins: {e:#}");
        }
        Self {
            runner: Runner::start(folder.clone(), Times::default()),
            folder,
            running: 0,
        }
    }

    pub(super) fn shown(&self) -> plugins::Shown {
        plugins::Shown {
            folder: self.folder.clone(),
            ..Default::default()
        }
    }

    pub(super) fn is_busy(&self) -> bool {
        self.running > 0
    }
}

impl Hub {
    /// Sends `text` on its way through the plugins. Without any it's
    /// [`Self::written`] at once. `original` is what it would be without
    /// clean-up, if that's another one.
    pub(super) fn write(&mut self, goes: For, text: String, original: Option<String>) {
        let cancel = match &goes {
            For::Dictation(id) => {
                // It may have been cancelled meanwhile.
                let Some(job) = self.jobs.get_mut(id) else {
                    return;
                };
                job.original = original.clone();
                job.round.token().clone()
            }
            For::Entry(_) | For::Phone(_) => CancelToken::new(),
        };
        let settings = &self.view.settings;
        if settings.plugins.on.is_empty() || text.trim().is_empty() {
            return self.written(goes, text, original);
        }
        if let For::Dictation(id) = &goes
            && let Some(job) = self.jobs.get_mut(id)
        {
            job.before = Some(text.clone());
        }
        let events = self.events.clone();
        self.plugins.running += 1;
        self.plugins.runner.run(Task {
            text,
            plugins: settings.plugins.on.clone(),
            context: plugins::context(settings),
            cancel,
            answer: Box::new(move |done| {
                let _ = events.send(Event::Plugins(News::Done(goes, original, done)));
            }),
        });
    }

    /// The text is ready.
    fn written(&mut self, goes: For, text: String, original: Option<String>) {
        match goes {
            For::Dictation(id) => {
                let text = Some(text);
                self.ended(id, Input::Transcribed { id, text });
            }
            For::Entry(entry) => self.tried_again(entry, text, original),
            For::Phone(answer) => {
                self.last_use = Instant::now();
                let way = Way::from(&self.view.settings.dictation);
                // It came on one line, and stays on one whatever the way.
                let text = plugins::on_one_line(&text).into_owned();
                let _ = self.inserter.send(Put::FromPhone { text, way, answer });
            }
        }
    }

    pub(super) fn plugins_said(&mut self, news: News) {
        match news {
            News::Found(found) => self.view.plugins.found = Some(found),
            News::Done(goes, original, done) => {
                self.plugins.running -= 1;
                if let For::Dictation(id) = &goes
                    && !self.jobs.contains_key(id)
                {
                    // Cancelled in the meantime.
                    return;
                }
                self.judge(&done);
                self.written(goes, done.text, original.or(Some(done.before)));
            }
        }
    }

    /// Remembers which plugins failed, and says so.
    fn judge(&mut self, done: &Done) {
        let ran = |name: &String| {
            done.worked.contains(name) || done.troubles.iter().any(|t| t.name == *name)
        };
        let troubles = &mut self.view.plugins.troubles;
        troubles.retain(|t| !ran(&t.name));
        troubles.extend(done.troubles.iter().cloned());
        if let Some(first) = done.troubles.first() {
            let more = done.troubles.len() - 1;
            self.note(Notice::Plugin(first.clone(), more), Some(NOTICE));
        }
    }

    pub(super) fn look_at_plugins(&self) {
        let (folder, events) = (self.plugins.folder.clone(), self.events.clone());
        spawn("look at plugins", move || {
            let found = plugins::list(&folder);
            let _ = events.send(Event::Plugins(News::Found(found)));
        });
    }

    pub(super) fn plugins_changed(&mut self, now: &Settings) {
        let on = &now.plugins.on;
        // One that is switched on again starts afresh.
        self.view.plugins.troubles.retain(|t| on.contains(&t.name));
    }

    /// Nothing they started may outlive Yappr.
    pub(super) fn stop_plugins(&mut self) {
        self.plugins.runner.finish();
    }
}
