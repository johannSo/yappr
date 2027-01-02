//! What was said on this phone. A recording is in a file from its first
//! moment, because Android may end the app at any time, and it only goes away
//! once its text is saved.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use yappr_link::{
    audio,
    files::{private_dir, write_private},
    recording::Recording,
};

/// Shorter recordings are an accidental tap.
pub const SHORTEST: f64 = 0.3;
/// Texts beyond these are forgotten, oldest first. Recordings never are.
const MOST: usize = 2_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Also when it was said, in milliseconds.
    pub id: u64,
    #[serde(default)]
    pub text: Option<String>,
    /// Why there is no text. The recording is still there then.
    #[serde(default)]
    pub problem: Option<String>,
    /// The computer whose cursor it went to.
    #[serde(default)]
    pub typed_on: Option<String>,
    /// Being recorded or transcribed right now.
    #[serde(default)]
    pub busy: bool,
    /// Someone shared it from another app instead of saying it here.
    #[serde(default)]
    pub shared: bool,
    /// Its text is never written down. It's gone once its page is closed, or
    /// with the app.
    #[serde(skip)]
    pub passing: bool,
}

impl Entry {
    fn new(id: u64) -> Self {
        Self {
            id,
            text: None,
            problem: None,
            typed_on: None,
            busy: true,
            shared: false,
            passing: false,
        }
    }
}

pub struct History {
    dir: PathBuf,
    /// Newest first.
    entries: Vec<Entry>,
    /// The last number given out. None is used twice, not even that of an entry
    /// that is gone: a late answer would be taken for one about the new one.
    last: u64,
}

impl History {
    /// Whatever was under way when the app ended is a recording to try again.
    pub fn load(dir: &Path) -> Result<Self> {
        private_dir(dir)?;
        private_dir(&dir.join("recordings"))?;
        let entries = match fs::read(dir.join("history.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                // Kept aside, and the recordings are found again below.
                log::error!("the history is damaged: {e}");
                let _ = fs::rename(dir.join("history.json"), dir.join("history.damaged"));
                Vec::new()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e).context("can't read the history"),
        };
        let mut history = Self {
            dir: dir.to_owned(),
            entries,
            last: 0,
        };
        history.pick_up()?;
        history.last = history.entries.first().map_or(0, |e| e.id);
        Ok(history)
    }

    fn pick_up(&mut self) -> Result<()> {
        for file in fs::read_dir(self.dir.join("recordings"))?.flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            if name.ends_with(".part") {
                // Half a voice message would look like a whole one. The app it
                // came from still has it.
                let _ = fs::remove_file(file.path());
            }
            let id = name.strip_suffix(".pcm").and_then(|n| n.parse().ok());
            if let Some(id) = id
                && self.get(id).is_none()
            {
                self.entries.push(Entry::new(id));
            }
        }
        for id in self.entries.iter().map(|e| e.id).collect::<Vec<_>>() {
            let long_enough = self.length(id) >= SHORTEST;
            let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) else {
                continue;
            };
            entry.busy = false;
            if entry.text.is_some() {
                // The app ended between saving the text and deleting this.
                let _ = fs::remove_file(self.file(id));
            } else if !long_enough {
                self.entries.retain(|e| e.id != id);
                let _ = fs::remove_file(self.file(id));
            } else if entry.problem.is_none() {
                entry.problem = Some("Yappr was closed too early".into());
            }
        }
        self.entries.sort_by_key(|e| std::cmp::Reverse(e.id));
        self.save()
    }

    pub fn file(&self, id: u64) -> PathBuf {
        self.dir.join("recordings").join(format!("{id}.pcm"))
    }

    fn save(&self) -> Result<()> {
        let lasting: Vec<&Entry> = self.entries.iter().filter(|e| !e.passing).collect();
        write_private(
            &self.dir.join("history.json"),
            &serde_json::to_vec(&lasting)?,
        )
    }

    pub fn list(&self) -> &[Entry] {
        &self.entries
    }

    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Makes an entry and the file its recording goes to.
    pub fn begin(&mut self, now: u64) -> Result<(u64, Journal)> {
        let id = self.next(now);
        let file = create(&self.file(id))?;
        self.insert(Entry::new(id)).inspect_err(|_| {
            let _ = fs::remove_file(self.file(id));
        })?;
        Ok((id, Journal(file)))
    }

    /// The same for one that is shared from another app. Until all of it has
    /// arrived it isn't a recording yet.
    pub fn receive(&mut self, now: u64) -> Result<(u64, Arriving)> {
        let id = self.next(now);
        let whole = self.file(id);
        let part = whole.with_extension("part");
        let journal = Journal(create(&part)?);
        let arriving = Arriving {
            journal,
            part,
            whole,
        };
        self.insert(Entry {
            shared: true,
            ..Entry::new(id)
        })?;
        Ok((id, arriving))
    }

    fn next(&mut self, now: u64) -> u64 {
        self.last = now.max(self.last + 1);
        self.last
    }

    fn insert(&mut self, entry: Entry) -> Result<()> {
        let id = entry.id;
        self.entries.insert(0, entry);
        let mut texts = 0;
        self.entries.retain(|e| {
            texts += usize::from(e.text.is_some());
            e.text.is_none() || texts <= MOST
        });
        // Nothing will ever come of one that couldn't begin.
        self.save()
            .inspect_err(|_| self.entries.retain(|e| e.id != id))
    }

    /// Writes the whole recording again if its file couldn't keep up, for
    /// example while there was no space.
    pub fn complete(&self, id: u64, recording: &Recording) -> Result<()> {
        let (pcm, _) = recording.read(0, usize::MAX);
        let saved = fs::metadata(self.file(id)).map_or(0, |m| m.len());
        if saved == pcm.len() as u64 * 2 {
            return Ok(());
        }
        let bytes: Vec<u8> = audio::to_i16(&pcm).flat_map(i16::to_le_bytes).collect();
        write_private(&self.file(id), &bytes)
    }

    /// Changes an entry. The recording goes only after the text is safe.
    pub fn change(&mut self, id: u64, f: impl FnOnce(&mut Entry)) -> Result<()> {
        let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) else {
            return Ok(());
        };
        f(entry);
        let done = entry.text.is_some();
        self.save()?;
        if done {
            let _ = fs::remove_file(self.file(id));
        }
        Ok(())
    }

    pub fn remove(&mut self, id: u64) -> Result<()> {
        self.entries.retain(|e| e.id != id);
        self.save()?;
        let _ = fs::remove_file(self.file(id));
        Ok(())
    }

    /// Everything but what is still under way.
    pub fn clear(&mut self) -> Result<()> {
        let gone: Vec<u64> = self
            .entries
            .iter()
            .filter(|e| !e.busy)
            .map(|e| e.id)
            .collect();
        self.entries.retain(|e| e.busy);
        self.save()?;
        for id in gone {
            let _ = fs::remove_file(self.file(id));
        }
        Ok(())
    }

    /// In seconds.
    fn length(&self, id: u64) -> f64 {
        fs::metadata(self.file(id)).map_or(0., |m| audio::seconds(m.len() as usize / 2))
    }
}

fn create(path: &Path) -> Result<fs::File> {
    fs::OpenOptions::new()
        .create_new(true)
        .append(true)
        .open(path)
        .context("the recording can't be saved")
}

/// The file a recording goes to while it grows.
pub struct Journal(fs::File);

impl Journal {
    pub fn add(&mut self, pcm: &[u8]) -> std::io::Result<()> {
        self.0.write_all(pcm)
    }
}

/// The file of a shared recording while it's decoded. It's gone again if it
/// never becomes a whole one.
pub struct Arriving {
    journal: Journal,
    part: PathBuf,
    whole: PathBuf,
}

impl Arriving {
    pub fn add(&mut self, pcm: &[u8]) -> std::io::Result<()> {
        self.journal.add(pcm)
    }

    /// From now on it's a recording like any other.
    pub fn arrived(&self) -> std::io::Result<()> {
        fs::rename(&self.part, &self.whole)
    }
}

impl Drop for Arriving {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.part);
    }
}

/// All of a recording. It may be half an hour, so nobody should wait for it.
pub fn read(file: &Path) -> Result<Vec<f32>> {
    let bytes = fs::read(file).context("the recording is gone")?;
    Ok(samples(&bytes))
}

/// 16-bit samples, as Android's microphone gives them.
pub fn samples(bytes: &[u8]) -> Vec<f32> {
    let (samples, _) = bytes.as_chunks::<2>();
    samples
        .iter()
        .map(|b| audio::from_i16(i16::from_le_bytes(*b)))
        .collect()
}
