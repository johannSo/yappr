//! Which computers transcribe, and which one is next if the first one can't.
//!
//! The rules are in [`yappr_link::order`], since the desktop has the same ones.
//! Whose cursor is meant is another question, see [`Phone::choose`].

use crate::{Inner, Job, Phone, To, lock};
use std::{sync::Arc, time::Instant};
use yappr_link::{
    client::Link,
    order::{self, Able, Round, Who},
    paired::Server,
    request::Problem,
};

/// What it is until someone sorts it: the chosen computer first, and then the
/// one paired first. That is how it was before there was an order.
fn usual(servers: &[Server], chosen: Option<&String>) -> Vec<Who> {
    let (mut first, others): (Vec<_>, Vec<_>) = servers
        .iter()
        .map(|s| s.id.clone())
        .partition(|id| Some(id) == chosen);
    first.extend(others);
    first.into_iter().map(Who::Computer).collect()
}

impl Inner {
    pub(crate) fn able(&self, who: &Who) -> Able {
        match who {
            Who::Here => Able::No,
            // Without a connection yet, one is about to begin.
            Who::Computer(id) => {
                let able = self.remotes.get(id).map_or(Able::Perhaps, |r| {
                    let view = r.view();
                    order::able(view.link, &view.status)
                });
                // It won't know this phone when it comes back either.
                if able < Able::Yes && self.forgotten.contains(id) {
                    Able::No
                } else {
                    able
                }
            }
        }
    }

    fn speed(&self, who: &Who) -> Option<f64> {
        order::speed(&self.remotes.get(who.computer()?)?.view().status)
    }

    /// Who has what is being said or written, if that isn't who was asked
    /// first.
    pub(crate) fn stepped_in(&self) -> Option<String> {
        let mut jobs: Vec<_> = self.jobs.iter().collect();
        jobs.sort_by_key(|(id, _)| **id);
        let is_it = |j: &&Job| j.to != To::History && !j.answered && j.round.went_on();
        let job = jobs.into_iter().map(|(_, j)| j).rfind(is_it)?;
        job.round.who().computer().map(str::to_owned)
    }

    /// When to stop waiting, if someone else is there.
    fn due(&self, job: &Job) -> Option<Instant> {
        let speed = self.speed(job.round.who());
        Some(job.round.due(job.finished?, job.recording.length(), speed))
    }
}

impl Phone {
    /// The first choice first. Empty only if nobody is paired.
    pub(crate) fn order(&self, inner: &Inner) -> Vec<Who> {
        let servers = self.0.servers.list();
        let mut order = inner.settings.order.clone().unwrap_or_default();
        order.retain(|w| match w {
            // The phone has no model.
            Who::Here => false,
            Who::Computer(id) => servers.iter().any(|s| s.id == *id),
        });
        if order.is_empty() {
            order = usual(&servers, inner.settings.computer.as_ref());
        }
        order
    }

    /// Settings from before there was an order keep doing the same.
    pub(crate) fn settle_order(&self) {
        let mut inner = lock(&self.0.inner);
        let servers = self.0.servers.list();
        let usual = usual(&servers, inner.settings.computer.as_ref());
        inner.settings.order.get_or_insert(usual);
    }

    /// Whoever isn't in it is left out, until it's all of them.
    pub fn sort(&self, mut order: Vec<Who>) {
        let mut seen = std::collections::HashSet::new();
        order.retain(|w| seen.insert(w.clone()));
        self.change_settings(|s| s.order = Some(order));
    }

    /// A new round begins with whoever is first and there.
    pub(crate) fn first_round(&self, inner: &Inner) -> Option<Round> {
        let order = self.order(inner);
        for who in &order {
            // It may have come back since the last look.
            if let Some(remote) = who.computer().and_then(|id| inner.remotes.get(id))
                && remote.view().link == Link::Off
            {
                remote.connect_now();
            }
        }
        order::first(&order, |w| inner.able(w))
            .cloned()
            .map(Round::new)
    }

    /// Looks again when whoever has this recording takes too long.
    pub(crate) fn mind(&self, id: u64) {
        let due = {
            let inner = lock(&self.0.inner);
            inner.jobs.get(&id).and_then(|job| inner.due(job))
        };
        let Some(due) = due else {
            return;
        };
        let shared = Arc::downgrade(&self.0);
        self.0.runtime.spawn(async move {
            tokio::time::sleep_until(due.into()).await;
            if let Some(shared) = shared.upgrade() {
                Phone(shared).look_at_late();
            }
        });
    }

    /// Passes on what is with someone who takes too long or has gone, if
    /// someone else is there. Any news about the computers leads here, too.
    pub(crate) fn look_at_late(&self) {
        let late: Vec<_> = {
            let inner = lock(&self.0.inner);
            let order = self.order(&inner);
            let is_late = |job: &&Job| {
                let gone = inner.able(job.round.who()) < Able::Perhaps;
                let due = || inner.due(job).is_some_and(|d| d <= Instant::now());
                !job.answered && (gone || due()) && job.round.has_another(&order, |w| inner.able(w))
            };
            let jobs = inner.jobs.iter().filter(|(_, job)| is_late(job));
            jobs.map(|(id, job)| (*id, job.round.token().clone()))
                .collect()
        };
        for (id, token) in late {
            self.answered(id, &token, Err(Problem::Unreachable));
        }
    }
}
