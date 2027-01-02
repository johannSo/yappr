//! Audio files dropped onto the window. One at a time, piece by piece, and
//! dictations go first. The text only goes to the window: it's usually what
//! someone else said, so it's neither typed nor kept.

use super::{Event, Hub, capital, spawn};
use crate::{
    audio_file::{self, Contents, LONGEST, Unusable},
    engine::{CancelToken, segments},
    order::Round,
    recording::Recording,
    view::{File, FileStage},
    vocab,
    worker::{Answer, Problem},
};
use std::{path::PathBuf, sync::Arc, time::Instant};

/// The file the window shows.
pub(super) struct Opened {
    /// Tells late answers for an earlier file apart.
    pub(super) id: u64,
    /// Stops reading it.
    cancel: CancelToken,
    /// `None` until it's read.
    contents: Option<Contents>,
    /// What was said in the pieces that are done.
    texts: Vec<String>,
    /// The next piece to transcribe.
    next: usize,
    /// Who is on it, if someone is.
    pub(super) round: Option<Round>,
    /// What they got.
    pub(super) recording: Arc<Recording>,
}

impl Drop for Opened {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(round) = &self.round {
            round.token().cancel();
        }
    }
}

impl Hub {
    pub(super) fn open_file(&mut self, path: PathBuf) {
        if self.view.file.as_ref().is_some_and(File::is_busy) {
            return;
        }
        self.files += 1;
        let (id, cancel) = (self.files, CancelToken::new());
        let name = path.file_name().unwrap_or(path.as_os_str());
        self.view.file = Some(File {
            id,
            name: name.to_string_lossy().into_owned(),
            stage: FileStage::Reading,
        });
        self.opened = Some(Opened {
            id,
            cancel: cancel.clone(),
            contents: None,
            texts: Vec::new(),
            next: 0,
            round: None,
            recording: Recording::new(),
        });
        let events = self.events.clone();
        spawn("read a file", move || {
            let result = audio_file::read(&path, Some(LONGEST), &cancel);
            let _ = events.send(Event::FileRead { id, result });
        });
    }

    /// Stops it if it isn't done, and forgets the text if it is.
    pub(super) fn close_file(&mut self) {
        self.opened = None;
        self.view.file = None;
    }

    pub(super) fn file_read(&mut self, id: u64, result: Result<Contents, Unusable>) {
        let Some(opened) = self.opened.as_mut().filter(|o| o.id == id) else {
            return;
        };
        match result {
            Ok(contents) => {
                opened.contents = Some(contents);
                self.show_file(FileStage::Transcribing { percent: 0 });
            }
            Err(e) => self.file_useless(e),
        }
    }

    /// Hands over the next piece, as soon as nobody dictates.
    pub(super) fn go_on_with_file(&mut self) {
        let working = matches!(
            self.view.file,
            Some(File {
                stage: FileStage::Transcribing { .. },
                ..
            })
        );
        if !working || !self.jobs.is_empty() || !self.view.retrying.is_empty() {
            return;
        }
        let Some(opened) = self.opened.as_mut().filter(|o| o.round.is_none()) else {
            return;
        };
        let Some(contents) = &opened.contents else {
            return;
        };
        let Some(pcm) = contents.piece(opened.next) else {
            let damaged = contents.damaged;
            return self.file_done(damaged);
        };
        opened.recording = Recording::complete(pcm);
        self.ask_for_piece(self.first_round());
    }

    fn ask_for_piece(&mut self, round: Round) {
        let Some(opened) = &self.opened else {
            return;
        };
        let id = opened.id;
        self.ask(&round, &opened.recording, true, move |token, answer| {
            Event::FileAnswered { id, token, answer }
        });
        if let Some(opened) = &mut self.opened {
            opened.round = Some(round);
        }
    }

    pub(super) fn file_answered(&mut self, id: u64, token: &CancelToken, answer: Answer) {
        let Some(opened) = self.opened.as_mut().filter(|o| o.id == id) else {
            return;
        };
        let Some(mut round) = opened.round.take_if(|r| r.is_waiting_for(token)) else {
            return;
        };
        match answer {
            Ok(text) => {
                let text = text.map(|t| vocab::apply(&self.view.settings.vocabulary, &t).text);
                opened.texts.extend(text);
                opened.next += 1;
                let contents = opened.contents.as_ref();
                let percent = contents.map_or(0, |c| c.percent(opened.next));
                self.show_file(FileStage::Transcribing { percent });
            }
            Err(problem) => {
                let next = self.after(&mut round, &problem);
                if let Some(who) = next.filter(|_| problem != Problem::Cancelled) {
                    log::info!("someone else has to transcribe the file ({problem:?})");
                    round.pass_on(who);
                    self.ask_for_piece(round);
                    return;
                }
                let reason = round.problem().unwrap_or_default();
                let text = self.file_text();
                self.show_file(FileStage::Failed {
                    reason: capital(&reason),
                    more: match &text {
                        Some(_) => "This is the text up to there",
                        None => "The file is fine, so it’s worth another try",
                    },
                    again: true,
                    text,
                });
            }
        }
    }

    /// Goes on where it failed.
    pub(super) fn try_file_again(&mut self) {
        let Some(opened) = &self.opened else {
            return;
        };
        if let Some(contents) = &opened.contents {
            let percent = contents.percent(opened.next);
            self.show_file(FileStage::Transcribing { percent });
        }
    }

    fn file_done(&mut self, damaged: bool) {
        self.last_use = Instant::now();
        match self.file_text() {
            Some(text) => {
                // The audio is no longer needed, the text is in the view.
                self.opened = None;
                self.show_file(FileStage::Done { text, damaged });
            }
            None if damaged => self.file_useless(Unusable::Broken),
            None => self.file_useless(Unusable::Silent),
        }
    }

    fn file_useless(&mut self, why: Unusable) {
        self.opened = None;
        self.show_file(FileStage::Failed {
            reason: why.to_string(),
            more: why.more(),
            again: false,
            text: None,
        });
    }

    fn file_text(&self) -> Option<Arc<str>> {
        let text = segments::join(&self.opened.as_ref()?.texts);
        (!text.is_empty()).then(|| text.into())
    }

    fn show_file(&mut self, stage: FileStage) {
        if let Some(file) = &mut self.view.file {
            file.stage = stage;
        }
    }
}
