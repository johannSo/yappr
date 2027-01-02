//! What was dictated on this computer, and the last few recordings.

use crate::{
    audio,
    paths::{Paths, private_dir},
};
use anyhow::{Context, Result};
use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, params};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

/// Recordings kept for playing, besides those of failed dictations.
const RECORDINGS: usize = 10;

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: i64,
    /// Seconds since 1970.
    pub created: i64,
    pub seconds: f64,
    /// `None`: it couldn't be transcribed yet.
    pub text: Option<String>,
    /// What it would be without clean-up and plugins, if that's another one.
    pub original: Option<String>,
    /// What to tell the user about a failed one.
    pub problem: Option<String>,
    pub has_recording: bool,
}

/// A deleted entry, for undoing.
#[derive(Debug)]
pub struct Deleted {
    entry: Entry,
    recording: Option<Vec<u8>>,
}

pub struct History {
    db: Connection,
    recordings: PathBuf,
    away: bool,
}

fn create(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE dictation (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             created INTEGER NOT NULL,
             seconds REAL NOT NULL,
             text TEXT,
             original TEXT,
             problem TEXT,
             recording INTEGER NOT NULL DEFAULT 0
         );
         CREATE TABLE speed (
             model TEXT NOT NULL,
             processor TEXT NOT NULL,
             realtime REAL NOT NULL,
             PRIMARY KEY (model, processor)
         );
         PRAGMA user_version = 1;",
    )
}

/// Recordings that a new list doesn't know are from one that is gone. They are
/// still good.
fn take_over(db: &Connection, recordings: &Path) -> Result<()> {
    for file in fs::read_dir(recordings)?.flatten() {
        let file = file.path();
        let id: Option<i64> = file
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.parse().ok());
        let Some(id) = id.filter(|_| file.extension().is_some_and(|e| e == "wav")) else {
            continue;
        };
        let pcm = match audio::read_wav(&file) {
            Ok(pcm) => pcm,
            Err(e) => {
                log::warn!("a recording can't be taken over: {e:#}");
                continue;
            }
        };
        let created = fs::metadata(&file)?
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map_or(0, |t| t.as_secs() as i64);
        db.execute(
            "INSERT INTO dictation (id, created, seconds, problem, recording)
             VALUES (?, ?, ?, 'the history was damaged', 1)",
            params![id, created, audio::seconds(pcm.len())],
        )?;
    }
    Ok(())
}

const COLUMNS: &str = "id, created, seconds, text, original, problem, recording";

impl History {
    pub fn open(paths: &Paths) -> Result<Self> {
        let history = match Self::connect(paths) {
            Err(e) if is_damaged(&e) => {
                log::error!("the history is damaged and starts anew: {e:#}");
                Self::start_over(paths)?
            }
            history => history?,
        };
        // Untidy files are no reason not to start.
        if let Err(e) = history.sweep() {
            log::warn!("the recordings can't be sorted out: {e:#}");
        }
        Ok(history)
    }

    /// An empty one that keeps nothing if the real one can't be opened, for
    /// example because the disk is full. Without it nobody could dictate.
    pub fn open_or_away(paths: &Paths) -> Result<Self> {
        Self::open(paths).or_else(|e| {
            log::error!("it goes on without the history: {e:#}");
            let db = Connection::open_in_memory()?;
            create(&db)?;
            Ok(Self {
                db,
                recordings: paths.recordings(),
                away: true,
            })
        })
    }

    /// Whether this only stands in for the real one.
    pub fn is_away(&self) -> bool {
        self.away
    }

    /// Sets a damaged list aside.
    fn start_over(paths: &Paths) -> Result<Self> {
        let path = paths.database();
        for end in ["", "-wal", "-shm"] {
            let named = |stem: &str| path.with_file_name(format!("{stem}{end}"));
            match fs::rename(named("yappr.db"), named("yappr-damaged.db")) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        Self::connect(paths)
    }

    fn connect(paths: &Paths) -> Result<Self> {
        let path = paths.database();
        let db =
            Connection::open(&path).with_context(|| format!("can't open {}", path.display()))?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "secure_delete", "ON")?;
        let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        private_dir(&paths.recordings())?;
        if version < 1 {
            // Both or nothing: tidying up deletes recordings that aren't listed.
            let change = db.unchecked_transaction()?;
            create(&db)?;
            take_over(&db, &paths.recordings())?;
            change.commit()?;
        }
        // Without a new version number: an older Yappr gets along with it.
        if db.prepare("SELECT original FROM dictation").is_err() {
            db.execute_batch("ALTER TABLE dictation ADD COLUMN original TEXT")?;
        }
        // Finds out now whether the list can be read and written at all. If
        // not, it stays like that until it's opened again.
        db.query_row("SELECT COUNT(text) FROM dictation", [], |_| Ok(()))?;
        db.busy_timeout(std::time::Duration::ZERO)?;
        match db.execute_batch("BEGIN IMMEDIATE; ROLLBACK") {
            Err(e) if e.sqlite_error_code() == Some(ErrorCode::DatabaseBusy) => {}
            result => result?,
        }
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        Ok(Self {
            db,
            recordings: paths.recordings(),
            away: false,
        })
    }

    /// Reads along while Yappr itself has the history open.
    pub fn look(paths: &Paths) -> Result<Self> {
        let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY;
        Ok(Self {
            db: Connection::open_with_flags(paths.database(), flags)?,
            recordings: paths.recordings(),
            away: false,
        })
    }

    fn recording_path(&self, id: i64) -> PathBuf {
        recording_path(&self.recordings, id)
    }

    /// Adds a finished dictation.
    pub fn add(&self, created: i64, pcm: &[f32], text: &str) -> Result<i64> {
        let id = self.insert(created, pcm, Some(text), None)?;
        // It is in there. An error would have it added a second time.
        if let Err(e) = self.prune() {
            log::warn!("old recordings can't be deleted: {e:#}");
        }
        Ok(id)
    }

    /// Keeps a recording that couldn't be transcribed, whatever the settings
    /// say about history.
    pub fn add_failed(&self, created: i64, pcm: &[f32], problem: &str) -> Result<i64> {
        self.insert(created, pcm, None, Some(problem))
    }

    fn insert(
        &self,
        created: i64,
        pcm: &[f32],
        text: Option<&str>,
        problem: Option<&str>,
    ) -> Result<i64> {
        let change = self.db.unchecked_transaction()?;
        self.db.execute(
            "INSERT INTO dictation (created, seconds, text, problem, recording)
             VALUES (?, ?, ?, ?, 1)",
            params![created, audio::seconds(pcm.len()), text, problem],
        )?;
        let id = self.db.last_insert_rowid();
        let path = self.recording_path(id);
        audio::write_wav(&path, pcm)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        change.commit()?;
        Ok(id)
    }

    /// A failed dictation was transcribed after all.
    pub fn resolve(&self, id: i64, text: &str, keep: bool) -> Result<()> {
        if keep {
            self.db.execute(
                "UPDATE dictation SET text = ?, problem = NULL WHERE id = ?",
                params![text, id],
            )?;
            self.prune()
        } else {
            self.delete(id).map(drop)
        }
    }

    /// Remembers what a text would be without clean-up and plugins, if that's
    /// another one.
    pub fn keep_original(&self, id: i64, original: &str) -> Result<()> {
        self.db.execute(
            "UPDATE dictation SET original = ?1 WHERE id = ?2 AND text IS NOT ?1",
            params![original, id],
        )?;
        Ok(())
    }

    pub fn set_problem(&self, id: i64, problem: &str) -> Result<()> {
        self.db.execute(
            "UPDATE dictation SET problem = ? WHERE id = ? AND text IS NULL",
            params![problem, id],
        )?;
        Ok(())
    }

    /// Newest first. `search` matches anywhere in the text.
    pub fn list(&self, search: &str, limit: usize) -> Result<Vec<Entry>> {
        let search = search.trim();
        let mut query = self.db.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM dictation ORDER BY created DESC, id DESC"
        ))?;
        // SQLite only ignores case for ASCII, so the comparing happens here.
        let needle = search.to_lowercase();
        let mut found = Vec::new();
        for entry in query.query_map([], read)? {
            let entry = entry?;
            let matches = needle.is_empty()
                || entry
                    .text
                    .as_ref()
                    .is_some_and(|t| t.to_lowercase().contains(&needle));
            if matches {
                found.push(entry);
                if found.len() == limit {
                    break;
                }
            }
        }
        Ok(found)
    }

    /// A complete copy of the list, without the recordings.
    pub fn copy_to(&self, file: &Path) -> Result<()> {
        // An empty copy could replace the real one later.
        anyhow::ensure!(!self.away, "the history can't be opened");
        self.db
            .execute("VACUUM INTO ?1", [file.to_string_lossy()])
            .context("the history can't be backed up")?;
        fs::set_permissions(file, fs::Permissions::from_mode(0o600))?;
        Ok(())
    }

    pub fn count(&self) -> Result<usize> {
        let count: i64 = self
            .db
            .query_row("SELECT COUNT(*) FROM dictation", [], |r| r.get(0))?;
        Ok(count as usize)
    }

    pub fn get(&self, id: i64) -> Result<Option<Entry>> {
        Ok(self
            .db
            .query_row(
                &format!("SELECT {COLUMNS} FROM dictation WHERE id = ?"),
                [id],
                read,
            )
            .optional()?)
    }

    /// The recording's file, for playing.
    pub fn recording_file(&self, id: i64) -> Option<PathBuf> {
        Some(self.recording_path(id)).filter(|p| p.exists())
    }

    pub fn recording(&self, id: i64) -> Result<Vec<f32>> {
        read_recording(&self.recordings, id)
    }

    pub fn delete(&self, id: i64) -> Result<Option<Deleted>> {
        let Some(entry) = self.get(id)? else {
            return Ok(None);
        };
        let path = self.recording_path(id);
        let recording = fs::read(&path).ok();
        self.db
            .execute("DELETE FROM dictation WHERE id = ?", [id])?;
        if recording.is_some() {
            fs::remove_file(&path)?;
        }
        Ok(Some(Deleted { entry, recording }))
    }

    pub fn restore(&self, deleted: &Deleted) -> Result<()> {
        let e = &deleted.entry;
        if let Some(recording) = &deleted.recording {
            crate::paths::write_private(&self.recording_path(e.id), recording)?;
        }
        self.db.execute(
            "INSERT OR IGNORE INTO dictation (id, created, seconds, text, original, problem,
                                              recording)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![
                e.id,
                e.created,
                e.seconds,
                e.text,
                e.original,
                e.problem,
                deleted.recording.is_some()
            ],
        )?;
        Ok(())
    }

    /// Deletes everything, including failed dictations.
    pub fn clear(&self) -> Result<()> {
        self.db.execute("DELETE FROM dictation", [])?;
        self.forget_damaged();
        self.sweep()
    }

    /// Deletes everything that has been transcribed, for turning history off.
    pub fn clear_transcribed(&self) -> Result<()> {
        self.db
            .execute("DELETE FROM dictation WHERE text IS NOT NULL", [])?;
        self.forget_damaged();
        self.sweep()
    }

    /// The list that was set aside still has texts in it.
    fn forget_damaged(&self) {
        for end in ["", "-wal", "-shm"] {
            let path = self
                .recordings
                .with_file_name(format!("yappr-damaged.db{end}"));
            if let Err(e) = fs::remove_file(path)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                log::warn!("the damaged history can't be deleted: {e}");
            }
        }
    }

    /// Drops all but the newest recordings of successful dictations.
    fn prune(&self) -> Result<()> {
        self.db.execute(
            "UPDATE dictation SET recording = 0 WHERE text IS NOT NULL AND recording = 1
             AND id NOT IN (SELECT id FROM dictation WHERE text IS NOT NULL AND recording = 1
                            ORDER BY created DESC, id DESC LIMIT ?)",
            [RECORDINGS as i64],
        )?;
        self.sweep()
    }

    /// Makes the files match the database.
    fn sweep(&self) -> Result<()> {
        let mut query = self
            .db
            .prepare_cached("SELECT id FROM dictation WHERE recording = 1")?;
        let wanted: std::collections::HashSet<i64> = query
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for file in fs::read_dir(&self.recordings)?.flatten() {
            let path = file.path();
            let id = path
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| s.parse().ok());
            if path.extension().is_some_and(|e| e == "wav")
                && !id.is_some_and(|id| wanted.contains(&id))
            {
                fs::remove_file(&path)?;
            }
        }
        for id in wanted {
            if !self.recording_path(id).exists() {
                self.db
                    .execute("UPDATE dictation SET recording = 0 WHERE id = ?", [id])?;
            }
        }
        Ok(())
    }

    /// Remembers how many seconds of speech `model` handles per second.
    pub fn set_speed(&self, model: &str, processor: &str, realtime: f64) -> Result<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO speed (model, processor, realtime) VALUES (?, ?, ?)",
            params![model, processor, realtime],
        )?;
        Ok(())
    }

    /// `(model, processor, realtime)` for everything measured here.
    pub fn speeds(&self) -> Result<Vec<(String, String, f64)>> {
        let mut query = self
            .db
            .prepare("SELECT model, processor, realtime FROM speed")?;
        let rows = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

fn recording_path(folder: &Path, id: i64) -> PathBuf {
    folder.join(format!("{id}.wav"))
}

/// Without the list, for whoever can't wait for it.
pub fn read_recording(folder: &Path, id: i64) -> Result<Vec<f32>> {
    audio::read_wav(&recording_path(folder, id))
}

fn is_damaged(e: &anyhow::Error) -> bool {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
    let code = e
        .downcast_ref::<rusqlite::Error>()
        .and_then(rusqlite::Error::sqlite_error_code);
    matches!(code, Some(DatabaseCorrupt | NotADatabase))
}

fn read(row: &Row) -> rusqlite::Result<Entry> {
    Ok(Entry {
        id: row.get(0)?,
        created: row.get(1)?,
        seconds: row.get(2)?,
        text: row.get(3)?,
        original: row.get(4)?,
        problem: row.get(5)?,
        has_recording: row.get(6)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::testing::Temp;

    fn open() -> (Temp, History) {
        let temp = Temp::new();
        let history = History::open(&temp.paths()).unwrap();
        (temp, history)
    }

    fn pcm() -> Vec<f32> {
        vec![0.25; audio::samples(0.5)]
    }

    fn files(history: &History) -> usize {
        fs::read_dir(&history.recordings).unwrap().count()
    }

    #[test]
    fn only_the_last_ten_recordings_are_kept() {
        let (_temp, h) = open();
        let failed = h.add_failed(0, &pcm(), "Desktop is off").unwrap();
        for n in 1..=14 {
            h.add(n, &pcm(), &format!("number {n}")).unwrap();
        }
        let all = h.list("", 100).unwrap();
        assert_eq!(all.len(), 15);
        assert_eq!(all[0].text.as_deref(), Some("number 14"));
        assert!(all[..10].iter().all(|e| e.has_recording));
        assert!(all[10..14].iter().all(|e| !e.has_recording));
        assert!(all[14].id == failed && all[14].has_recording);
        assert_eq!(files(&h), 11);
    }

    #[test]
    fn deleting_can_be_undone_with_text_and_recording() {
        let (_temp, h) = open();
        let id = h.add(5, &pcm(), "Grüße").unwrap();
        h.keep_original(id, "Ähm, Grüße").unwrap();
        let before = h.get(id).unwrap();
        let deleted = h.delete(id).unwrap().unwrap();
        assert_eq!((h.get(id).unwrap(), files(&h)), (None, 0));
        h.restore(&deleted).unwrap();
        assert_eq!(h.get(id).unwrap(), before);
        assert_eq!(h.recording(id).unwrap().len(), pcm().len());
        assert!(h.delete(999).unwrap().is_none());
    }

    #[test]
    fn with_history_off_only_failed_dictations_stay() {
        let (_temp, h) = open();
        let id = h.add_failed(2, &pcm(), "no").unwrap();
        assert_eq!(h.list("", 9).unwrap().len(), 1);
        h.resolve(id, "worked", false).unwrap();
        assert_eq!((h.list("", 9).unwrap().len(), files(&h)), (0, 0));
    }

    #[test]
    fn a_failed_dictation_can_be_resolved() {
        let (_temp, h) = open();
        let id = h.add_failed(2, &pcm(), "no").unwrap();
        h.resolve(id, "worked", true).unwrap();
        let entry = h.get(id).unwrap().unwrap();
        assert_eq!(
            (entry.text.as_deref(), entry.problem),
            (Some("worked"), None)
        );
    }

    #[test]
    fn turning_history_off_keeps_failed_dictations() {
        let (_temp, h) = open();
        h.add(1, &pcm(), "done").unwrap();
        h.add_failed(2, &pcm(), "no").unwrap();
        h.clear_transcribed().unwrap();
        assert_eq!((h.list("", 9).unwrap().len(), files(&h)), (1, 1));
        h.clear().unwrap();
        assert_eq!((h.list("", 9).unwrap().len(), files(&h)), (0, 0));
    }

    #[test]
    fn searching_ignores_case_in_every_language() {
        let (_temp, h) = open();
        h.add(1, &pcm(), "Über 100% Ärger").unwrap();
        h.add(2, &pcm(), "something else").unwrap();
        for (search, hits) in [
            ("über", 1),
            ("ÄRGER", 1),
            ("0% ä", 1),
            ("%", 1),
            ("_", 0),
            ("E", 2),
        ] {
            assert_eq!(h.list(search, 9).unwrap().len(), hits, "{search}");
        }
    }

    #[test]
    fn a_changed_text_keeps_what_it_was() {
        let (_temp, h) = open();
        let id = h.add(1, &pcm(), "HELLO").unwrap();
        h.keep_original(id, "HELLO").unwrap();
        assert_eq!(h.get(id).unwrap().unwrap().original, None);
        h.keep_original(id, "hello").unwrap();
        let entry = h.get(id).unwrap().unwrap();
        assert_eq!(entry.original.as_deref(), Some("hello"));
        h.delete(id).unwrap();
        // Deleted while the plugins still had it.
        h.keep_original(id, "hello").unwrap();
        assert_eq!(h.count().unwrap(), 0);
    }

    #[test]
    fn a_history_from_before_clean_up_keeps_working_both_ways() {
        let temp = Temp::new();
        let db = Connection::open(temp.paths().database()).unwrap();
        // As version 1.4.0 made it.
        db.execute_batch(
            "CREATE TABLE dictation (
                 id INTEGER PRIMARY KEY AUTOINCREMENT, created INTEGER NOT NULL,
                 seconds REAL NOT NULL, text TEXT, problem TEXT,
                 recording INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE speed (
                 model TEXT NOT NULL, processor TEXT NOT NULL, realtime REAL NOT NULL,
                 PRIMARY KEY (model, processor)
             );
             INSERT INTO dictation (created, seconds, text) VALUES (1, 2, 'old');
             PRAGMA user_version = 1;",
        )
        .unwrap();
        for _ in 0..2 {
            let h = History::open(&temp.paths()).unwrap();
            let old = h.list("", 9).unwrap().pop().unwrap();
            assert_eq!((old.text.as_deref(), old.original), (Some("old"), None));
            h.keep_original(old.id, "um, old").unwrap();
            let old = h.get(old.id).unwrap().unwrap();
            assert_eq!(old.original.as_deref(), Some("um, old"));
            h.db.execute("UPDATE dictation SET original = NULL", [])
                .unwrap();
        }
        // What 1.4.0 does with it after going back.
        db.execute_batch(
            "INSERT INTO dictation (created, seconds, text, problem, recording)
             VALUES (3, 4, 'new', NULL, 0);",
        )
        .unwrap();
        let h = History::open(&temp.paths()).unwrap();
        assert_eq!(h.list("", 9).unwrap().len(), 2);
    }

    #[test]
    fn stray_and_missing_recordings_are_sorted_out_on_opening() {
        let (temp, h) = open();
        let id = h.add(1, &pcm(), "x").unwrap();
        fs::remove_file(h.recording_path(id)).unwrap();
        fs::write(h.recording_path(77), "stray").unwrap();
        drop(h);
        let h = History::open(&temp.paths()).unwrap();
        assert!(!h.get(id).unwrap().unwrap().has_recording);
        assert_eq!(files(&h), 0);
    }

    #[test]
    fn what_cant_be_tidied_is_no_reason_not_to_open() {
        let (temp, h) = open();
        h.add(1, &pcm(), "hi").unwrap();
        fs::create_dir(h.recordings.join("99.wav")).unwrap();
        drop(h);
        let h = History::open(&temp.paths()).unwrap();
        assert_eq!(h.count().unwrap(), 1);
    }

    #[test]
    fn a_damaged_history_is_set_aside_and_the_recordings_stay() {
        let (temp, h) = open();
        let id = h.add_failed(1, &pcm(), "no").unwrap();
        drop(h);
        let paths = temp.paths();
        fs::write(paths.database(), "nothing that belongs here".repeat(99)).unwrap();
        let h = History::open(&paths).unwrap();
        let all = h.list("", 9).unwrap();
        assert_eq!((all.len(), all[0].id), (1, id));
        assert!(all[0].has_recording && all[0].created > 1_700_000_000);
        assert_eq!(h.recording(id).unwrap().len(), pcm().len());
        assert!(paths.data.join("yappr-damaged.db").exists());
        // From here on it's one like any other.
        assert!(h.add(2, &pcm(), "hi").unwrap() > id);
        h.clear().unwrap();
        assert!(!paths.data.join("yappr-damaged.db").exists());
    }

    /// As if there was no space for a new list after the damaged one was moved.
    #[test]
    fn without_a_list_the_recordings_are_taken_over_and_not_deleted() {
        let (temp, h) = open();
        let id = h.add_failed(1, &pcm(), "no").unwrap();
        drop(h);
        fs::remove_file(temp.paths().database()).unwrap();
        let h = History::open(&temp.paths()).unwrap();
        assert!(h.get(id).unwrap().is_some_and(|e| e.has_recording));
        assert_eq!(h.recording(id).unwrap().len(), pcm().len());
    }
}
