//! Keeps what was said from getting lost while a dictation is on its way.
//!
//! A recording is in a file from its first moment, because the app may end at
//! any time, and the file only goes away once the text is at the cursor or in
//! the history. One thread writes all of it, so a slow disk or a history that
//! another program has locked never holds up the hub.

use crate::{
    audio,
    dictation::{Id, SHORTEST},
    history::History,
    paths::Paths,
};
use anyhow::{Context, Result};
use std::{
    collections::HashMap,
    fs,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::{Duration, Instant},
};

/// What couldn't be saved is tried again after this time.
const AGAIN: Duration = Duration::from_secs(10);

pub struct Said {
    /// Seconds since 1970.
    pub created: i64,
    pub pcm: Arc<Vec<f32>>,
    /// The entry it came from, when trying again.
    pub entry: Option<i64>,
}

pub enum Order {
    Begin {
        id: Id,
        created: i64,
    },
    Heard {
        id: Id,
        pcm: Vec<f32>,
    },
    /// For the history, answered with [`News::Saved`].
    Text {
        id: Id,
        said: Said,
        text: String,
        /// What it was before clean-up, if that changed it.
        original: Option<String>,
    },
    /// There is no text, or no place for it. Answered with [`News::Saved`].
    Failed {
        id: Id,
        said: Said,
        problem: String,
        /// For the notice.
        reason: String,
    },
    /// It is where it belongs, or nobody wants it.
    Forget(Id),
    /// An entry that was tried again from the history.
    Resolve {
        entry: i64,
        text: String,
        original: Option<String>,
        keep: bool,
    },
    Problem {
        entry: i64,
        problem: String,
    },
    /// Says when everything before it is done.
    Report(Sender<()>),
}

#[derive(Debug, PartialEq)]
pub enum News {
    Saved {
        /// `None` if it couldn't be saved yet.
        entry: Option<i64>,
        /// Only for failed ones.
        reason: Option<String>,
    },
    /// The history changed.
    Changed,
}

/// Something new for the history.
struct New {
    id: Id,
    said: Said,
    /// Or the problem.
    text: Result<String, String>,
    original: Option<String>,
}

struct Journal {
    path: PathBuf,
    /// `None` after the disk refused something.
    file: Option<fs::File>,
}

struct Keeper {
    history: Arc<Mutex<History>>,
    /// Whether the history still has to be opened.
    away: bool,
    paths: Paths,
    journals: HashMap<Id, Journal>,
    /// What the history didn't take, oldest first.
    waiting: Vec<New>,
    next_try: Instant,
    tell: Box<dyn Fn(News) + Send>,
}

pub fn start(
    history: Arc<Mutex<History>>,
    paths: &Paths,
    tell: impl Fn(News) + Send + 'static,
) -> Sender<Order> {
    let (tx, orders) = channel();
    let away = history
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_away();
    let keeper = Keeper {
        history,
        away,
        paths: paths.clone(),
        journals: HashMap::new(),
        waiting: Vec::new(),
        next_try: Instant::now() + AGAIN,
        tell: Box::new(tell),
    };
    std::thread::Builder::new()
        .name("history".into())
        .spawn(move || keeper.run(&orders))
        .expect("a thread can be started");
    tx
}

impl Keeper {
    fn run(mut self, orders: &Receiver<Order>) {
        loop {
            let order = if self.waiting.is_empty() && !self.away {
                orders.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                orders.recv_timeout(self.next_try.saturating_duration_since(Instant::now()))
            };
            match order {
                Ok(order) => self.carry_out(order),
                Err(RecvTimeoutError::Timeout) => self.try_again(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn carry_out(&mut self, order: Order) {
        match order {
            Order::Begin { id, created } => {
                match Journal::begin(&self.paths.recordings(), id, created) {
                    Ok(journal) => drop(self.journals.insert(id, journal)),
                    // It goes on in memory.
                    Err(e) => log::error!("{e:#}"),
                }
            }
            Order::Heard { id, pcm } => {
                if let Some(journal) = self.journals.get_mut(&id) {
                    journal.add(&pcm);
                }
            }
            Order::Text {
                id,
                said,
                text,
                original,
            } => {
                let new = New {
                    id,
                    said,
                    text: Ok(text),
                    original,
                };
                self.save(new, None);
            }
            Order::Failed {
                id,
                said,
                problem,
                reason,
            } => {
                let new = New {
                    id,
                    said,
                    text: Err(problem),
                    original: None,
                };
                self.save(new, Some(reason));
            }
            Order::Forget(id) => {
                // Not if the history is still missing it.
                if !self.waiting.iter().any(|new| new.id == id) {
                    self.forget(id);
                }
            }
            Order::Resolve {
                entry,
                text,
                original,
                keep,
            } => {
                self.change(|history| {
                    history.resolve(entry, &text, keep)?;
                    original.map_or(Ok(()), |o| history.keep_original(entry, &o))
                });
            }
            Order::Problem { entry, problem } => {
                self.change(|history| history.set_problem(entry, &problem));
            }
            Order::Report(done) => drop(done.send(())),
        }
    }

    fn change(&self, f: impl FnOnce(&History) -> Result<()>) {
        let result = f(&self.history.lock().unwrap_or_else(PoisonError::into_inner));
        if let Err(e) = result {
            log::error!("the history can't be changed: {e:#}");
        }
        (self.tell)(News::Changed);
    }

    /// Puts the real history in its place.
    fn come_back(&mut self) -> Result<()> {
        if self.away {
            // Opening it may take a while, so nobody has to wait for that.
            let history = History::open(&self.paths)?;
            let under_way: Vec<_> = self.journals.values().map(|j| j.path.clone()).collect();
            pick_up(&history, &self.paths, &under_way);
            *self.history.lock().unwrap_or_else(PoisonError::into_inner) = history;
            self.away = false;
            (self.tell)(News::Changed);
        }
        Ok(())
    }

    fn write(&self, new: &New) -> Result<i64> {
        let history = self.history.lock().unwrap_or_else(PoisonError::into_inner);
        let said = &new.said;
        let entry = match (said.entry, &new.text) {
            (Some(entry), Ok(text)) => history.resolve(entry, text, true).map(|()| entry),
            (Some(entry), Err(problem)) => history.set_problem(entry, problem).map(|()| entry),
            (None, Ok(text)) => history.add(said.created, &said.pcm, text),
            (None, Err(problem)) => history.add_failed(said.created, &said.pcm, problem),
        }?;
        // The text is in there. An error would have it added a second time.
        if let Some(original) = &new.original
            && let Err(e) = history.keep_original(entry, original)
        {
            log::warn!("the history can't keep the original: {e:#}");
        }
        Ok(entry)
    }

    fn save(&mut self, new: New, reason: Option<String>) {
        let entry = match self.come_back().and_then(|()| self.write(&new)) {
            Ok(entry) => {
                self.forget(new.id);
                // Whatever was in the way seems to be gone.
                self.next_try = Instant::now();
                Some(entry)
            }
            Err(e) => {
                log::error!("the history can't be saved: {e:#}");
                self.next_try = Instant::now() + AGAIN;
                // One that was tried again is still there as it was.
                let entry = new.said.entry;
                if entry.is_none() {
                    self.waiting.push(new);
                }
                entry
            }
        };
        (self.tell)(News::Saved { entry, reason });
    }

    fn try_again(&mut self) {
        if let Err(e) = self.come_back() {
            log::warn!("the history still can't be opened: {e:#}");
            self.next_try = Instant::now() + AGAIN;
            return;
        }
        while let Some(new) = self.waiting.first() {
            if let Err(e) = self.write(new) {
                log::warn!("the history still can't be saved: {e:#}");
                self.next_try = Instant::now() + AGAIN;
                return;
            }
            let id = self.waiting.remove(0).id;
            self.forget(id);
            (self.tell)(News::Changed);
        }
    }

    fn forget(&mut self, id: Id) {
        if let Some(journal) = self.journals.remove(&id)
            && let Err(e) = fs::remove_file(&journal.path)
        {
            log::warn!("a recording can't be deleted: {e}");
        }
    }
}

impl Journal {
    fn begin(recordings: &Path, id: Id, created: i64) -> Result<Self> {
        let name = format!("{created}-{}-{}.pcm", std::process::id(), id.0);
        let path = recordings.join(name);
        let file = fs::OpenOptions::new()
            .create_new(true)
            .append(true)
            .mode(0o600)
            .open(&path)
            .context("the recording can't be saved while it grows")?;
        Ok(Self {
            path,
            file: Some(file),
        })
    }

    fn add(&mut self, pcm: &[f32]) {
        let bytes: Vec<u8> = audio::to_i16(pcm).flat_map(i16::to_le_bytes).collect();
        if let Some(file) = &mut self.file
            && let Err(e) = file.write_all(&bytes)
        {
            // The beginning is better than nothing.
            log::error!("the recording can't be saved while it grows: {e}");
            self.file = None;
        }
    }
}

/// Moves the recordings of dictations that were under way when the app ended
/// to the history, where they can be tried again. Leaves those in `under_way`.
pub fn pick_up(history: &History, paths: &Paths, under_way: &[PathBuf]) {
    for file in fs::read_dir(paths.recordings())
        .into_iter()
        .flatten()
        .flatten()
    {
        let path = file.path();
        if path.extension().is_none_or(|e| e != "pcm") || under_way.contains(&path) {
            continue;
        }
        let name = file.file_name();
        let created = name
            .to_str()
            .and_then(|n| n.split('-').next()?.parse().ok())
            .unwrap_or_default();
        let saved = fs::read(&path).map_err(Into::into).and_then(|bytes| {
            let (samples, _) = bytes.as_chunks::<2>();
            let pcm: Vec<f32> = samples
                .iter()
                .map(|b| audio::from_i16(i16::from_le_bytes(*b)))
                .collect();
            if audio::seconds(pcm.len()) >= SHORTEST.as_secs_f64() {
                history.add_failed(created, &pcm, "Yappr was closed too early")?;
            }
            fs::remove_file(&path)?;
            anyhow::Ok(())
        });
        if let Err(e) = saved {
            log::error!("a recording can't be moved to the history: {e:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::testing::Temp;

    fn speech(seconds: f64) -> Vec<f32> {
        vec![0.25; audio::samples(seconds)]
    }

    struct Desk {
        paths: Paths,
        history: Arc<Mutex<History>>,
        orders: Sender<Order>,
        news: Receiver<News>,
        _temp: Temp,
    }

    impl Desk {
        fn new() -> Self {
            let temp = Temp::new();
            let paths = temp.paths();
            let history = Arc::new(Mutex::new(History::open(&paths).unwrap()));
            let (tx, news) = channel();
            let orders = start(history.clone(), &paths, move |n| {
                let _ = tx.send(n);
            });
            Self {
                paths,
                history,
                orders,
                news,
                _temp: temp,
            }
        }

        fn record(&self, id: u64) -> Said {
            let id = Id(id);
            let created = 1_700_000_000;
            self.orders.send(Order::Begin { id, created }).unwrap();
            for pcm in speech(0.5).chunks(480) {
                let pcm = pcm.to_vec();
                self.orders.send(Order::Heard { id, pcm }).unwrap();
            }
            Said {
                created,
                pcm: Arc::new(speech(0.5)),
                entry: None,
            }
        }

        fn journals(&self) -> usize {
            let files = fs::read_dir(self.paths.recordings()).unwrap().flatten();
            files
                .filter(|f| f.path().extension().is_some_and(|e| e == "pcm"))
                .count()
        }

        /// Waits until everything so far has been carried out.
        fn catch_up(&self) {
            let problem = String::new();
            let nobody = Order::Problem { entry: 0, problem };
            self.orders.send(nobody).unwrap();
            while self.news.recv().unwrap() != News::Changed {}
        }
    }

    #[test]
    fn a_recording_is_on_disk_until_its_text_is_safe() {
        let desk = Desk::new();
        let said = desk.record(1);
        desk.record(2);
        desk.catch_up();
        assert_eq!(desk.journals(), 2);
        let text = Order::Text {
            id: Id(1),
            said,
            text: "hi".into(),
            original: Some("um, hi".into()),
        };
        desk.orders.send(text).unwrap();
        assert!(matches!(
            desk.news.recv().unwrap(),
            News::Saved { entry: Some(_), .. }
        ));
        assert_eq!(desk.journals(), 1);
        let saved = desk.history.lock().unwrap().list("", 9).unwrap().remove(0);
        assert_eq!(saved.original.as_deref(), Some("um, hi"));
        desk.orders.send(Order::Forget(Id(2))).unwrap();
        desk.catch_up();
        assert_eq!(desk.journals(), 0);
    }

    #[test]
    fn what_was_under_way_is_in_the_history_after_a_crash() {
        let desk = Desk::new();
        desk.record(1);
        let tap = desk.record(2).created;
        desk.catch_up();
        // Only a tap.
        let short = desk.paths.recordings().join(format!("{tap}-1-9.pcm"));
        fs::write(short, [0; 64]).unwrap();
        let history = desk.history.lock().unwrap();
        pick_up(&history, &desk.paths, &[]);
        let found = history.list("", 9).unwrap();
        assert_eq!((found.len(), desk.journals()), (2, 0));
        assert_eq!(found[0].created, 1_700_000_000);
        assert!(found[0].problem.is_some() && found[0].text.is_none());
        let pcm = history.recording(found[0].id).unwrap();
        assert_eq!(pcm.len(), speech(0.5).len());
        assert!((pcm[0] - 0.25).abs() < 1e-3);
    }
}
