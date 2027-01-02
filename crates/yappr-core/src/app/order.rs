//! Going down the list of computers until one of them has the text.
//!
//! The rules are in [`yappr_link::order`], since the phone has the same ones.
//! This is about dictations, about trying again from the history and about
//! audio files.

use super::*;
use crate::order::{Able, Round, Who};

/// An entry of the history that is being transcribed again.
pub(super) struct Again {
    recording: Arc<Recording>,
    round: Round,
    since: Instant,
    /// Someone asked for this computer and no other.
    only_here: bool,
}

impl Again {
    pub(super) fn cancel(&self) {
        self.round.token().cancel();
    }
}

impl Hub {
    /// Whoever is first and there begins.
    pub(super) fn first_round(&self) -> Round {
        for who in self.view.order() {
            // It may have come back since the last look.
            if self.view.able(&who) == Able::Off
                && let Some(remote) = who.computer().and_then(|id| self.remotes.get(id))
            {
                remote.connect_now();
            }
        }
        Round::new(self.view.transcriber())
    }

    /// Says on the pill who has stepped in for the first choice.
    pub(super) fn say_who(&mut self, who: &Who) {
        let name = who.computer().map(|_| self.view.name(who));
        self.note(Notice::Using(name), None);
    }

    pub(super) fn ask(
        &self,
        round: &Round,
        recording: &Arc<Recording>,
        can_wait: bool,
        event: impl FnOnce(CancelToken, Answer) -> Event + Send + 'static,
    ) {
        let (events, token) = (self.events.clone(), round.token().clone());
        let request = Request {
            recording: recording.clone(),
            languages: self.view.settings.listen_for(),
            can_wait,
            cancel: token.clone(),
            answer: Box::new(move |answer| {
                let _ = events.send(event(token, answer));
            }),
        };
        match round.who() {
            Who::Here => self.worker.transcribe(request),
            Who::Computer(id) => match self.remotes.get(id) {
                Some(remote) => remote.transcribe(request),
                None => (request.answer)(Err(Problem::Unreachable)),
            },
        }
    }

    pub(super) fn request(&self, id: Id, job: &Current) {
        self.ask(&job.round, &job.recording, false, move |token, answer| {
            Event::Answered { id, token, answer }
        });
    }

    /// Notes why the current one has no text, and says who is next.
    pub(super) fn after(&self, round: &mut Round, problem: &Problem) -> Option<Who> {
        let name = self.view.name(round.who());
        round.failed(problem, &name);
        round.next(&self.view.order(), |w| self.view.able(w))
    }

    /// Gives a dictation to the next one, or says that there is none.
    pub(super) fn ask_next(&mut self, id: Id, problem: &Problem) -> bool {
        let Some(mut job) = self.jobs.remove(&id) else {
            return false;
        };
        let next = self.after(&mut job.round, problem);
        if let Some(who) = &next {
            log::info!("someone else has to transcribe it ({problem:?})");
            job.round.pass_on(who.clone());
            self.say_who(who);
            self.request(id, &job);
        }
        let speaking = !job.recording.is_finished();
        let spoken = job.spoken.clone();
        self.jobs.insert(id, job);
        match next {
            Some(Who::Here) => self.write_along(id),
            // Only this computer writes along.
            Some(Who::Computer(_)) if speaking && self.live == Some(id) => {
                spoken.cancel();
                self.show_live(None);
            }
            _ => {}
        }
        next.is_some()
    }

    /// Someone may be there by now, although nobody was while the recording
    /// was still going on.
    pub(super) fn look_once_more(&mut self, id: Id) -> bool {
        let Some(job) = self.jobs.get_mut(&id) else {
            return false;
        };
        let (order, view) = (self.view.order(), &self.view);
        let Some(who) = job.round.next(&order, |w| view.able(w)) else {
            return false;
        };
        job.round.pass_on(who.clone());
        self.say_who(&who);
        if let Some(job) = self.jobs.get(&id) {
            self.request(id, job);
        }
        true
    }

    // --- Those that are gone, or there but don't answer ---

    /// When to look whether someone takes too long.
    pub(super) fn next_late(&self) -> Option<Instant> {
        let now = Instant::now();
        let dictations = self.jobs.values().filter_map(|j| {
            let finished = j.waiting_since.filter(|_| j.heard.is_none())?;
            Some(self.due(&j.round, finished, &j.recording))
        });
        let entries = self.agains.values();
        let entries = entries.map(|a| self.due(&a.round, a.since, &a.recording));
        // Past that, nobody else was there. Any news leads to another look.
        dictations.chain(entries).filter(|t| *t > now).min()
    }

    fn due(&self, round: &Round, finished: Instant, recording: &Recording) -> Instant {
        round.due(finished, recording.length(), self.view.speed(round.who()))
    }

    /// Passes on what is with someone who takes too long or has gone, if
    /// someone else is there. If one goes while someone speaks, the next one
    /// can load its model and listen along until the end.
    pub(super) fn look_at_late(&mut self) {
        let now = Instant::now();
        let order = self.view.order();
        let is_late = |round: &Round, finished: Option<Instant>, recording: &Recording| {
            let gone = self.view.able(round.who()) < Able::Perhaps;
            let due = finished.map(|f| self.due(round, f, recording));
            (gone || due.is_some_and(|d| d <= now))
                && round.has_another(&order, |w| self.view.able(w))
        };
        let dictations = self.jobs.iter().filter(|(_, j)| {
            // The others have their answer.
            let speaking = !j.recording.is_finished() && j.early.is_none();
            (speaking || j.waiting_since.is_some())
                && j.heard.is_none()
                && is_late(&j.round, j.waiting_since, &j.recording)
        });
        let dictations: Vec<_> = dictations
            .map(|(id, j)| (*id, j.round.token().clone()))
            .collect();
        let entries = self
            .agains
            .iter()
            .filter(|(_, a)| !a.only_here && is_late(&a.round, Some(a.since), &a.recording));
        let entries: Vec<_> = entries
            .map(|(entry, a)| (*entry, a.round.token().clone()))
            .collect();
        // A piece of a file may have to wait for dictations over there, so that
        // it takes long means nothing.
        let file = self.opened.as_ref().and_then(|o| {
            let round = o
                .round
                .as_ref()
                .filter(|r| is_late(r, None, &o.recording))?;
            Some((o.id, round.token().clone()))
        });
        if let Some((id, token)) = file {
            self.file_answered(id, &token, Err(Problem::Unreachable));
        }
        for (id, token) in dictations {
            self.answered(id, &token, Err(Problem::Unreachable));
        }
        for (entry, token) in entries {
            self.retried(entry, &token, Err(Problem::Unreachable));
        }
    }

    // --- Trying again from the history ---

    pub(super) fn retry(&mut self, entry: i64, only_here: bool) {
        if !self.view.retrying.insert(entry) {
            return;
        }
        let pcm = match self.recording(entry) {
            Ok(pcm) => pcm,
            Err(e) => {
                log::warn!("{e:#}");
                self.view.retrying.remove(&entry);
                let problem = "the recording is gone".to_owned();
                let _ = self.keeper.send(Order::Problem { entry, problem });
                return;
            }
        };
        let again = Again {
            recording: Recording::complete(pcm),
            round: if only_here {
                Round::new(Who::Here)
            } else {
                self.first_round()
            },
            since: Instant::now(),
            only_here,
        };
        self.request_again(entry, &again);
        self.prepare_clean_up();
        self.agains.insert(entry, again);
    }

    fn request_again(&self, entry: i64, again: &Again) {
        self.ask(
            &again.round,
            &again.recording,
            false,
            move |token, answer| Event::Retried {
                entry,
                token,
                answer,
            },
        );
    }

    pub(super) fn retried(&mut self, entry: i64, token: &CancelToken, answer: Answer) {
        let expected = self.agains.get(&entry);
        if !expected.is_some_and(|a| a.round.is_waiting_for(token)) {
            return;
        }
        let Some(mut again) = self.agains.remove(&entry) else {
            return;
        };
        let problem = match answer {
            Ok(Some(text)) if !text.trim().is_empty() => {
                return self.clean_up(For::Entry(entry), text, token);
            }
            // Someone may have been quiet. Then there is nothing to keep.
            Ok(_) => "nobody spoke".into(),
            Err(why) => {
                let next = self.after(&mut again.round, &why);
                if let Some(who) = next.filter(|_| !again.only_here) {
                    again.round.pass_on(who);
                    self.request_again(entry, &again);
                    self.agains.insert(entry, again);
                    return;
                }
                again.round.problem().unwrap_or_default()
            }
        };
        self.retry_ended(entry, Order::Problem { entry, problem });
    }

    /// The text of one that was tried again.
    pub(super) fn tried_again(&mut self, entry: i64, text: String, original: Option<String>) {
        let order = Order::Resolve {
            entry,
            text,
            original,
            keep: self.view.settings.dictation.keep_history,
        };
        self.retry_ended(entry, order);
    }

    fn retry_ended(&mut self, entry: i64, order: Order) {
        self.view.retrying.remove(&entry);
        let _ = self.keeper.send(order);
    }
}
