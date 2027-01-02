//! How the app carries out updates. `update::run` decides about the order,
//! and nothing here ever interrupts a dictation.

use super::{Event, Hub, lock, spawn};
use crate::{
    download::Stop,
    net::{
        identity::now,
        protocol::{Manage, Update, UpdateProblem},
        reach,
    },
    paths::{Paths, write_private},
    update::{
        Times, Updater,
        run::{self, Order, Plan, Run},
    },
    view::{Stage, Step, Updates},
};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::{Duration, Instant},
};

const FINISHED: Duration = Duration::from_secs(4);
/// After starting, until the internet is there.
const FIRST_LOOK: Duration = Duration::from_secs(15);
const AFTER_A_PROBLEM: Duration = Duration::from_secs(60 * 60);
/// A new version that lives this long after everything has started works.
const PROOF: Duration = Duration::from_secs(2);
/// The last words may still be on their way to another computer.
const REST: Duration = Duration::from_secs(1);

/// What has to survive a restart.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// When GitHub was last asked.
    checked: i64,
    /// This version didn't start here. Only a click tries it again.
    refused: Option<Version>,
    /// Paired computers that were off, and the version they should get.
    owed: HashMap<String, Version>,
    /// The update this computer restarted for.
    plan: Option<Plan>,
    /// Model downloads that were interrupted by the restart.
    downloads: Vec<(String, bool)>,
}

pub struct Updating {
    updater: Option<Updater>,
    file: PathBuf,
    kept: Kept,
    run: Option<Run>,
    /// What this computer tells the ones it serves.
    told: Update,
    /// Is on this computer, ready to be started.
    waiting: Option<Version>,
    getting: bool,
    trial: bool,
    ready: bool,
    works_since: Option<Instant>,
    finished_until: Option<Instant>,
    busy_until: Instant,
    not_before: Instant,
    looked: Instant,
    /// Asked to catch up since this computer started.
    reminded: HashSet<String>,
}

impl Updating {
    pub fn load(updater: Option<Updater>, paths: &Paths) -> Self {
        let file = paths.state.join("updates.json");
        let kept = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let now = Instant::now();
        let first = updater
            .as_ref()
            .map_or(FIRST_LOOK, |u| FIRST_LOOK.min(u.times.between_checks));
        Self {
            updater,
            file,
            kept,
            run: None,
            told: Update::None,
            waiting: None,
            getting: false,
            trial: false,
            ready: false,
            works_since: None,
            finished_until: None,
            busy_until: now,
            not_before: now + first,
            looked: now,
            reminded: HashSet::new(),
        }
    }

    fn save(&self) {
        let bytes = serde_json::to_vec_pretty(&self.kept).unwrap_or_default();
        if let Err(e) = write_private(&self.file, &bytes) {
            log::warn!("{e:#}");
        }
    }

    pub fn tell(&self) -> Update {
        self.told.clone()
    }

    pub fn ready(&mut self) {
        self.ready = true;
    }

    pub fn getting(&mut self, percent: u32) {
        if let Some(this) = self.run.as_mut().and_then(Run::this)
            && matches!(this.step, Step::Working(_))
        {
            this.step = Step::Working(percent);
        }
    }

    pub fn later(&mut self) {
        if let Some(run) = &mut self.run
            && run.is_counting_down()
        {
            run.later();
        }
    }

    pub fn next_look(&self) -> Option<Instant> {
        let times = self.updater.as_ref()?.times;
        let pause = if self.trial || self.run.as_ref().is_some_and(|r| !r.is_over()) {
            Duration::from_millis(250)
        } else {
            // Also notices the end of a long sleep.
            Duration::from_secs(60)
                .min(times.idle)
                .min(times.between_checks)
        };
        Some((self.looked + pause).min(self.finished_until.unwrap_or(self.looked + pause)))
    }

    fn times(&self) -> Times {
        self.updater.as_ref().map(|u| u.times).unwrap_or_default()
    }
}

fn mine() -> Version {
    crate::version().parse().expect("this version is a version")
}

impl Hub {
    fn this_computer(&self, step: Step) -> crate::view::Updating {
        let about = &self.view.about;
        run::computer(None, &about.name, about.kind, step)
    }

    pub(super) fn begin_updates(&mut self) {
        for (model, take) in std::mem::take(&mut self.updating.kept.downloads) {
            if take {
                self.taking.insert(model.clone());
            }
            self.download(&model);
        }
        let plan = self.updating.kept.plan.take();
        let Some(updater) = self.updating.updater.clone() else {
            return;
        };
        let failed = updater.installed.take_failed();
        self.updating.trial = updater.installed.is_trial();
        if self.updating.trial {
            log::info!("trying version {}", crate::version());
        }
        let times = updater.times;
        if let Some(plan) = plan {
            self.updating.run = Some(Run::new(plan, times));
        }
        if let Some(version) = failed {
            log::warn!("version {version} didn't start, so this is the old one again");
            self.updating.kept.refused = Some(version.clone());
            let step = Step::Failed(UpdateProblem::DidntStart);
            let this = self.this_computer(step);
            let run = self
                .updating
                .run
                .get_or_insert_with(|| Run::quiet(version, this, times));
            if let Some(this) = run.this() {
                this.step = step;
            }
        } else if !self.updating.trial
            && let Some(run) = &mut self.updating.run
        {
            // The trial was over before anyone could write that down.
            let works = mine() >= run.plan.version;
            if let Some(this) = run.this() {
                this.step = if works {
                    Step::Updated
                } else {
                    Step::Failed(UpdateProblem::DidntStart)
                };
            }
        }
        self.updating.waiting = updater
            .installed
            .waiting()
            .filter(|v| self.updating.kept.refused.as_ref() != Some(v));
        self.updating.save();
        self.look_at_updates();
    }

    fn is_busy(&self) -> bool {
        self.view.phase != crate::view::Phase::Idle
            || self.dictation.phase() != crate::view::Phase::Idle
            || !self.jobs.is_empty()
            || self.saving > 0
            || !self.view.retrying.is_empty()
            || self.view.file.as_ref().is_some_and(|f| f.is_busy())
            || self.clean_up.is_busy()
            || self.plugins.is_busy()
            || self.worker.is_busy()
            || lock(&self.outside.server)
                .as_ref()
                .is_some_and(crate::net::server::Server::is_busy)
    }

    /// Whether a restart would be in the way of someone.
    fn is_needed(&mut self) -> bool {
        let now = Instant::now();
        if self.is_busy() {
            self.last_use = now;
            self.updating.busy_until = now + REST;
        }
        self.updating.busy_until > now
    }

    pub(super) fn look_at_updates(&mut self) {
        self.remind();
        let Some(updater) = self.updating.updater.clone() else {
            return;
        };
        let now = Instant::now();
        self.updating.looked = now;
        let busy = self.is_needed();
        if self.updating.trial {
            self.prove(&updater, now);
            return;
        }
        if self.updating.finished_until.is_some_and(|t| t <= now) {
            self.updating.finished_until = None;
            self.updating.run = None;
        }
        self.go_on(now, busy);
        self.look_for_a_version(&updater, now);
        self.update_when_idle(&updater, busy);
        self.show_updates(now);
    }

    /// The new version keeps its place once everything has started.
    fn prove(&mut self, updater: &Updater, now: Instant) {
        if !self.updating.ready || self.view.machine.is_none() {
            return;
        }
        let since = *self.updating.works_since.get_or_insert(now);
        if now.duration_since(since) < PROOF {
            return;
        }
        if let Err(e) = updater.installed.confirm() {
            // The launcher will notice and go back.
            log::error!("{e:#}");
            return;
        }
        log::info!("version {} works", crate::version());
        self.updating.trial = false;
        self.updating.kept.refused = None;
        self.updating.save();
        if let Some(this) = self.updating.run.as_mut().and_then(Run::this) {
            this.step = Step::Updated;
        }
        self.look_at_updates();
    }

    fn go_on(&mut self, now: Instant, busy: bool) {
        let Some(run) = &mut self.updating.run else {
            return;
        };
        let here = self.updating.updater.as_ref().is_some_and(|u| {
            !self.updating.getting && u.installed.version(&run.plan.version).is_dir()
        });
        let order = run.go_on(now, &self.view.remotes, here, busy);
        let version = run.plan.version.clone();
        match order {
            Some(Order::Ask(id)) => {
                if let Some(remote) = self.remotes.get(&id) {
                    let version = version.to_string();
                    remote.manage(Manage::Update { version });
                }
            }
            Some(Order::Get) => self.get(version),
            Some(Order::Restart) => self.restart(&version),
            None => {}
        }
        let Some(run) = &self.updating.run else {
            return;
        };
        for off in run.plan.computers.iter().filter(|c| c.step == Step::Off) {
            if let Some(id) = &off.id
                && self.updating.kept.owed.get(id) != Some(&run.plan.version)
            {
                let version = run.plan.version.clone();
                self.updating.kept.owed.insert(id.clone(), version);
                self.updating.save();
            }
        }
        let Some(run) = &self.updating.run else {
            return;
        };
        if run.is_over() && self.updating.finished_until.is_none() {
            match run.show(now).stage {
                Stage::Finished => self.updating.finished_until = Some(now + FINISHED),
                Stage::Failed => {}
                _ => self.updating.run = None,
            }
        }
    }

    fn look_for_a_version(&mut self, updater: &Updater, now: Instant) {
        let checked = Duration::from_secs(
            self.updating
                .kept
                .checked
                .abs_diff(crate::net::identity::now()),
        );
        if self.updating.getting
            || self.updating.run.as_ref().is_some_and(|r| !r.is_over())
            || self.updating.not_before > now
            || checked < updater.times.between_checks
        {
            return;
        }
        self.updating.getting = true;
        let (events, source) = (self.events.clone(), updater.source.clone());
        spawn("look for updates", move || {
            let _ = events.send(Event::Released(source.latest()));
        });
    }

    pub(super) fn released(&mut self, result: Result<Option<Version>, UpdateProblem>) {
        self.updating.getting = false;
        let found = match result {
            Ok(found) => found,
            Err(_) => {
                self.updating.not_before = Instant::now() + AFTER_A_PROBLEM;
                return;
            }
        };
        self.updating.kept.checked = now();
        self.updating.save();
        if let Some(version) = found
            && version > mine()
            && self.updating.kept.refused.as_ref() != Some(&version)
            && self.updating.waiting.as_ref() != Some(&version)
        {
            self.get(version);
        }
    }

    /// Downloads and checks a version for this computer.
    fn get(&mut self, version: Version) {
        let Some(updater) = self.updating.updater.clone() else {
            return;
        };
        if self.updating.getting {
            // Asks again as soon as the other thing is done.
            if let Some(this) = self.updating.run.as_mut().and_then(Run::this) {
                this.step = Step::Next;
            }
            return;
        }
        log::info!("getting version {version}");
        self.updating.getting = true;
        let events = self.events.clone();
        spawn("update", move || {
            let mut progress = |percent| {
                let _ = events.send(Event::Getting(percent));
            };
            let stop = Stop::default();
            let result = updater
                .source
                .install(&version, &updater.installed, &stop, &mut progress);
            let _ = events.send(Event::Got(version, result));
        });
    }

    pub(super) fn got(&mut self, version: &Version, result: Result<(), UpdateProblem>) {
        self.updating.getting = false;
        let problem = match result {
            Ok(()) => {
                log::info!("version {version} is ready");
                self.updating.waiting = Some(version.clone());
                // An earlier attempt on this computer no longer matters.
                if let Some(run) = &mut self.updating.run
                    && run.is_over()
                {
                    run.later();
                }
                return;
            }
            Err(problem) => problem,
        };
        log::warn!("version {version} can't be installed: {problem:?}");
        if problem == UpdateProblem::DidntStart {
            self.updating.kept.refused = Some(version.clone());
            self.updating.save();
        }
        let step = Step::Failed(problem);
        if let Some(run) = &mut self.updating.run {
            // One that is still to begin had no part in this, and gets its turn.
            if run.plan.version == *version
                && let Some(this) = run.this()
                && this.step != Step::Next
            {
                this.step = step;
            }
        } else if problem == UpdateProblem::Connection {
            // Nobody asked for it, so nobody has to know. Later, then.
            self.updating.kept.checked = 0;
            self.updating.not_before = Instant::now() + AFTER_A_PROBLEM;
        } else {
            let this = self.this_computer(step);
            let times = self.updating.times();
            self.updating.run = Some(Run::quiet(version.clone(), this, times));
        }
    }

    fn update_when_idle(&mut self, updater: &Updater, busy: bool) {
        let answering = self.view.settings.setup.is_some();
        // A failed run for some other version doesn't stand in the way.
        let taken =
            |r: &Run| !r.is_over() || Some(&r.plan.version) == self.updating.waiting.as_ref();
        if self.updating.run.as_ref().is_some_and(taken)
            || busy
            || answering
            || !self.stops.is_empty()
            || self.moving_in.is_some()
            // Its text is nowhere else, and nobody asked for the update.
            || self.view.file.is_some()
            || self.last_use.elapsed() < updater.times.idle
        {
            return;
        }
        if let Some(version) = self.updating.waiting.clone() {
            log::info!("nobody is dictating, so version {version} starts now");
            let this = self.this_computer(Step::Next);
            self.updating.run = Some(Run::quiet(version, this, updater.times));
        }
    }

    /// Someone clicked "Update" or "Retry". Says which version it will be, or
    /// why nothing happens.
    pub(super) fn update_everything(&mut self) -> Result<Version, &'static str> {
        if self.updating.updater.is_none() && reach::in_container() {
            return Err(
                "Yappr doesn't update itself in a container; get the new image, and start a new container with the same volume",
            );
        }
        if self.updating.updater.is_none() {
            return Err("this Yappr doesn't update itself; use what you installed it with");
        }
        let times = self.updating.times();
        let waiting = self.updating.waiting.as_ref();
        if let Some(run) = &self.updating.run
            && (!run.is_over() || waiting.is_none_or(|w| *w <= run.plan.version))
        {
            let version = run.plan.version.clone();
            if run.is_over() && run.show(Instant::now()).stage == Stage::Failed {
                self.updating.kept.refused = None;
                self.updating.run = Some(run.again());
            }
            return Ok(version);
        }
        let Some(version) = self.updating.waiting.clone() else {
            return Err("there is no newer version yet");
        };
        let mut computers: Vec<_> = self
            .view
            .remotes
            .iter()
            .filter(|r| !run::is_at_least(&r.status.version, &version))
            .map(|r| run::computer(Some(&r.id), &r.about.name, r.about.kind, Step::Next))
            .collect();
        computers.push(self.this_computer(Step::Next));
        let plan = Plan {
            version: version.clone(),
            computers,
        };
        self.updating.run = Some(Run::new(plan, times));
        Ok(version)
    }

    pub(super) fn describe_updates(&self) -> Option<String> {
        let updates = &self.view.updates;
        let version = &updates.version;
        Some(match &updates.stage {
            Stage::None => return None,
            Stage::Ready => format!("Yappr {version} is ready; install it with: yappr update"),
            Stage::Running { name, percent } => format!("Updating {name}: {percent} %"),
            Stage::Restarting { seconds } => format!("Restarts in {seconds} s"),
            Stage::Finished => format!("Updated to Yappr {version}"),
            Stage::Failed => {
                let failed = updates.computers.iter().filter_map(|c| match c.step {
                    Step::Failed(problem) => Some(format!("{} ({problem:?})", c.name)),
                    _ => None,
                });
                let failed = failed.collect::<Vec<_>>().join(", ");
                format!("The update to {version} failed on {failed}; try again with: yappr update")
            }
        })
    }

    /// A paired computer asks this one to update.
    pub(super) fn update_to(&mut self, version: &str) {
        let refuse = |problem| Update::Failed {
            version: version.to_owned(),
            problem,
        };
        let Ok(wanted) = version.parse::<Version>() else {
            return;
        };
        // Never back to an older one, whatever anyone says.
        if wanted <= mine() || !wanted.pre.is_empty() {
            return;
        }
        if self.updating.updater.is_none() {
            self.updating.told = refuse(UpdateProblem::NotPossible);
            return;
        }
        match &mut self.updating.run {
            Some(run) if !run.is_over() => {
                if run.plan.version == wanted {
                    run.hurry();
                }
            }
            _ => {
                self.updating.kept.refused = None;
                self.updating.finished_until = None;
                let this = self.this_computer(Step::Next);
                let times = self.updating.times();
                self.updating.run = Some(Run::quiet(wanted, this, times));
            }
        }
    }

    /// Computers that were off during an update get it when they are back.
    fn remind(&mut self) {
        if self.updating.kept.owed.is_empty() {
            return;
        }
        let mut done = Vec::new();
        for (id, version) in &self.updating.kept.owed {
            let Some(remote) = self.view.remotes.iter().find(|r| r.id == *id) else {
                done.push(id.clone());
                continue;
            };
            if !remote.is_connected() || remote.status.version.is_empty() {
                continue;
            }
            // One that didn't start there isn't tried at every start of this
            // computer again.
            let hopeless = matches!(&remote.status.update, Update::Failed {
                version: failed,
                problem: UpdateProblem::DidntStart | UpdateProblem::NotPossible,
            } if *failed == version.to_string());
            if hopeless || run::is_at_least(&remote.status.version, version) {
                done.push(id.clone());
            } else if self.updating.reminded.insert(id.clone())
                && let Some(remote) = self.remotes.get(id)
            {
                let version = version.to_string();
                remote.manage(Manage::Update { version });
            }
        }
        if !done.is_empty() {
            self.updating.kept.owed.retain(|id, _| !done.contains(id));
            self.updating.save();
        }
    }

    fn restart(&mut self, version: &Version) {
        let (Some(updater), Some(run)) = (&self.updating.updater, &mut self.updating.run) else {
            return;
        };
        let prepared = updater
            .installed
            .prepare_trial(version, &self.paths, &lock(&self.history));
        if let Err(e) = prepared {
            log::error!("the update can't be started: {e:#}");
            if let Some(this) = run.this() {
                this.step = Step::Failed(UpdateProblem::Failed);
            }
            return;
        }
        log::info!("restarting as version {version}");
        self.updating.kept.plan = Some(run.plan.clone());
        self.updating.kept.downloads = self
            .stops
            .keys()
            .map(|model| (model.clone(), self.taking.contains(model)))
            .collect();
        self.updating.save();
        self.view.restarting = true;
        self.quit();
    }

    fn show_updates(&mut self, now: Instant) {
        let updating = &mut self.updating;
        let refused = matches!(
            updating.told,
            Update::Failed {
                problem: UpdateProblem::NotPossible,
                ..
            }
        );
        if let Some(run) = &updating.run {
            updating.told = run.tell();
            self.view.updates = run.show(now);
            return;
        }
        if !refused {
            updating.told = Update::None;
        }
        self.view.updates = match &updating.waiting {
            Some(version) => Updates {
                version: version.to_string(),
                stage: Stage::Ready,
                computers: Vec::new(),
            },
            None => Updates::default(),
        };
    }
}
