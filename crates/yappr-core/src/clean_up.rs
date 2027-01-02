//! Optional clean-up: a language model on this computer takes out fillers,
//! repetitions and false starts and fixes the grammar, in English and German.
//!
//! Nobody trusts it. It runs in a process of its own (`helper.rs`, kept by
//! `process.rs`), has a time limit, and every sentence it writes is compared
//! with what was said (`check.rs`). Whatever goes wrong, the text is used as it
//! was spoken. The hub's part is `app/clean_up.rs`.

mod check;
mod helper;
mod process;
mod qwen;
mod tokens;
mod words;

use crate::{
    catalog::File,
    download::{DownloadError, Stop, fetch, part_path},
    engine::CancelToken,
};
use std::{
    fs, io,
    ops::Range,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    time::{Duration, Instant},
};

pub use helper::run as help;
pub use process::{COMMAND, Helper};

/// What the model is called in the window.
pub const NAME: &str = "Utter 1.7B";
/// Qwen3 1.7B, trained further to clean up dictations. docs/decisions.md says
/// why it's this one.
const REPO: &str = "hpal007/utter-dictation-cleanup-GGUF";
const REVISION: &str = "68bbbf5589c85cbb18818c3a0609cfc90eb63dd5";
const FILE: &str = "utter-dictation-cleanup-qwen-q6_k.gguf";
/// Its size in bytes.
pub const SIZE: u64 = 1_417_754_272;
const SHA256: &str = "be8d99f4659337227885b1708d4a0f0a64f634ca061fe8e2d445ffe49c3b1b0d";

/// With fewer words there is nothing to clean up, and the model has too little
/// to go by.
const FEWEST_WORDS: usize = 4;
/// Sentences go to the model together until they have this many words.
const PIECE: usize = 60;
/// A sentence with more words than this stays as it was spoken. Hardly anyone
/// speaks one, and there is no good place to cut it.
const LONGEST_SENTENCE: usize = 150;

/// How long the model may take for a text: this, and more for every word. The
/// first part is enough to load it from a slow disk.
const TIME: Duration = Duration::from_secs(5);
const TIME_PER_WORD: Duration = Duration::from_millis(200);

pub fn time_for(said: &str) -> Duration {
    TIME + TIME_PER_WORD * said.split_whitespace().count() as u32
}

/// Why the model didn't help.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Trouble {
    #[error("it took too long")]
    Slow,
    #[error("the helper crashed")]
    Crashed,
    #[error("there isn't enough free memory")]
    NoMemory,
    /// Only this text is too much for it.
    #[error("the model has no answer: {0}")]
    Refused(String),
    #[error("{0}")]
    Failed(String),
}

/// The language model, or something in its place in tests.
pub trait Model: Send {
    /// Gets ready, because a text will come soon. Doesn't wait for it.
    fn prepare(&mut self, model: &Path);
    fn answer(&mut self, model: &Path, text: &str, until: Instant) -> Result<String, Trouble>;
    /// Gives its memory back.
    fn release(&mut self);
}

/// The model's file, in the folder with the speech models.
#[derive(Debug, Clone)]
pub struct Kept {
    path: PathBuf,
    url: String,
    file: File,
}

impl Kept {
    pub fn new(folder: &Path, host: &str) -> Self {
        Self {
            path: folder.join(FILE),
            url: format!("{host}/{REPO}/resolve/{REVISION}/{FILE}"),
            file: File {
                filename: FILE.into(),
                size: SIZE,
                sha256: SHA256.into(),
            },
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Only a checked file gets its final name, so its size is enough.
    pub fn is_installed(&self) -> bool {
        fs::metadata(&self.path).is_ok_and(|m| m.len() == self.file.size)
    }

    pub fn download(
        &self,
        agent: &ureq::Agent,
        stop: &Stop,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), DownloadError> {
        if self.is_installed() {
            return Ok(());
        }
        fetch(agent, &self.url, &self.file, &self.path, stop, progress)
    }

    /// Deletes it, or what an interrupted download left.
    pub fn delete(&self) -> io::Result<()> {
        for path in [&part_path(&self.path), &self.path] {
            match fs::remove_file(path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        Ok(())
    }
}

/// What became of a text.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Cleaned {
    /// `None` if it stays as it was spoken.
    pub text: Option<String>,
    pub trouble: Option<Trouble>,
}

pub struct Request {
    pub model: PathBuf,
    pub said: String,
    pub cancel: CancelToken,
    /// Nobody waits for the answer after this.
    pub until: Instant,
    pub answer: Box<dyn FnOnce(Cleaned) + Send>,
}

enum Order {
    Prepare(PathBuf),
    Clean(Request),
    ReleaseAfter(Duration),
    Release,
}

/// The thread that waits for the model, so nobody else has to. It cleans up
/// one text after the other, in the order they came.
pub struct Cleaner(Sender<Order>);

impl Cleaner {
    /// `idle` is how long the model is kept without a text.
    pub fn start(model: Box<dyn Model>, idle: Duration) -> io::Result<Self> {
        let (send, orders) = channel();
        std::thread::Builder::new()
            .name("clean-up".into())
            .spawn(move || work(model, idle, &orders))?;
        Ok(Self(send))
    }

    pub fn prepare(&self, model: &Path) {
        let _ = self.0.send(Order::Prepare(model.to_owned()));
    }

    /// Whether it will answer.
    pub fn clean(&self, request: Request) -> bool {
        self.0.send(Order::Clean(request)).is_ok()
    }

    pub fn release_after(&self, idle: Duration) {
        let _ = self.0.send(Order::ReleaseAfter(idle));
    }

    pub fn release(&self) {
        let _ = self.0.send(Order::Release);
    }
}

fn work(mut model: Box<dyn Model>, mut idle: Duration, orders: &Receiver<Order>) {
    let mut loaded = false;
    loop {
        let order = if loaded {
            orders.recv_timeout(idle)
        } else {
            orders.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match order {
            Ok(Order::Prepare(file)) => {
                model.prepare(&file);
                loaded = true;
            }
            Ok(Order::Clean(r)) => {
                loaded = true;
                // A mistake in here must not cost anyone the text.
                let result = catch_unwind(AssertUnwindSafe(|| {
                    clean(&mut *model, &r.model, &r.said, r.until, &r.cancel)
                }));
                (r.answer)(result.unwrap_or(Cleaned {
                    text: None,
                    trouble: Some(Trouble::Crashed),
                }));
            }
            Ok(Order::ReleaseAfter(time)) => idle = time,
            Ok(Order::Release) | Err(RecvTimeoutError::Timeout) => {
                model.release();
                loaded = false;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Cleans up a text piece by piece. What the model has done when the time is up
/// is used, and the rest stays as it was spoken.
fn clean(
    model: &mut dyn Model,
    file: &Path,
    said: &str,
    until: Instant,
    cancel: &CancelToken,
) -> Cleaned {
    let until = until.min(Instant::now() + time_for(said));
    let mut text = String::with_capacity(said.len());
    let mut from = 0;
    let mut trouble = None;
    let mut helped = false;
    for piece in pieces(said) {
        let words = words::of(&said[piece.clone()]);
        if !(FEWEST_WORDS..=LONGEST_SENTENCE).contains(&words.len())
            || !words::is_known_language(&words)
        {
            continue;
        }
        if cancel.is_cancelled() {
            return Cleaned::default();
        }
        match model.answer(file, &said[piece.clone()], until) {
            Ok(answer) => {
                helped = true;
                if let Some(better) = check::checked(&said[piece.clone()], &answer) {
                    text.push_str(&said[from..piece.start]);
                    text.push_str(&better);
                    from = piece.end;
                }
            }
            Err(Trouble::Refused(why)) => log::info!("clean-up: {why}"),
            Err(why) => {
                log::warn!("clean-up: {why}");
                // A long text on a slow computer isn't a problem.
                trouble = Some(why).filter(|why| !helped || *why != Trouble::Slow);
                break;
            }
        }
    }
    text.push_str(&said[from..]);
    Cleaned {
        text: Some(text).filter(|t| t != said),
        trouble,
    }
}

/// Cuts a text into what the model gets at once: whole sentences, and never
/// across a line break. What's between two pieces is only space.
fn pieces(text: &str) -> Vec<Range<usize>> {
    let mut pieces: Vec<Range<usize>> = Vec::new();
    // The sentence that isn't over yet, and its words.
    let mut sentence: Option<Range<usize>> = None;
    let (mut in_piece, mut in_sentence) = (0, 0);
    let mut tokens = text.split_whitespace().peekable();
    let place = |token: &str| token.as_ptr() as usize - text.as_ptr() as usize;
    while let Some(token) = tokens.next() {
        let (start, end) = (place(token), place(token) + token.len());
        let from = sentence.as_ref().map_or(start, |s| s.start);
        sentence = Some(from..end);
        in_sentence += 1;
        let next = tokens.peek().map(|next| place(next));
        let new_line = next.is_none_or(|next| text[end..next].contains('\n'));
        let word = token.trim_end_matches(['"', '”', '“', '’', ')', '»', '«']);
        // "Mr." and "z. B." don't end one.
        let full_stop = word.ends_with(['.', '!', '?', '…']) && word.chars().count() > 4;
        if !full_stop && !new_line {
            continue;
        }
        match pieces.last_mut() {
            Some(piece) if in_piece > 0 && in_piece + in_sentence <= PIECE => piece.end = end,
            _ => {
                pieces.push(from..end);
                in_piece = 0;
            }
        }
        in_piece = if new_line { 0 } else { in_piece + in_sentence };
        (sentence, in_sentence) = (None, 0);
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    /// Does to each text what it's told to, and remembers what it got.
    struct Pretended<F> {
        answer: F,
        asked: Vec<String>,
    }

    impl<F: FnMut(&str) -> Result<String, Trouble> + Send> Model for Pretended<F> {
        fn prepare(&mut self, _: &Path) {}
        fn answer(&mut self, _: &Path, text: &str, _: Instant) -> Result<String, Trouble> {
            self.asked.push(text.to_owned());
            (self.answer)(text)
        }
        fn release(&mut self) {}
    }

    fn with<F: FnMut(&str) -> Result<String, Trouble> + Send>(
        said: &str,
        answer: F,
    ) -> (Cleaned, Vec<String>) {
        let mut model = Pretended {
            answer,
            asked: Vec::new(),
        };
        let until = Instant::now() + Duration::from_secs(60);
        let cleaned = clean(&mut model, Path::new(""), said, until, &CancelToken::new());
        (cleaned, model.asked)
    }

    fn without_um(text: &str) -> Result<String, Trouble> {
        Ok(text.replace("um, ", ""))
    }

    fn cut(text: &str) -> Vec<&str> {
        pieces(text).into_iter().map(|p| &text[p]).collect()
    }

    #[test]
    fn a_text_is_cleaned_up_and_keeps_the_space_around_it() {
        let (cleaned, asked) = with(" We need, um, a new door. ", without_um);
        assert_eq!(cleaned.text.as_deref(), Some(" We need, a new door. "));
        assert_eq!(cleaned.trouble, None);
        assert_eq!(asked, ["We need, um, a new door."]);
    }

    #[test]
    fn a_text_that_was_fine_has_no_other_version() {
        let (cleaned, _) = with("We need a new door.", without_um);
        assert_eq!(cleaned, Cleaned::default());
    }

    #[test]
    fn short_texts_and_other_languages_never_get_there() {
        for said in [
            "",
            "  ",
            "Um, yes please.",
            "Il faut que nous prenions une décision avant la semaine prochaine, euh, demain.",
        ] {
            let (cleaned, asked) = with(said, |_| Ok("Nonsense.".into()));
            assert_eq!(cleaned, Cleaned::default(), "{said}");
            assert!(asked.is_empty(), "{said}");
        }
    }

    #[test]
    fn a_bad_answer_changes_nothing() {
        for answer in [
            "",
            "Sure! Here is a poem about cats.",
            "We need a new door.\nAnd a window.",
            "We don't need a new door.",
            "\u{fffd}\u{fffd}",
        ] {
            let (cleaned, _) = with("We need, um, a new door.", |_| Ok(answer.into()));
            assert_eq!(cleaned, Cleaned::default(), "{answer}");
        }
    }

    #[test]
    fn long_texts_go_in_pieces_and_none_is_lost() {
        let sentence = "We need, um, a new door for the house. ";
        let (cleaned, asked) = with(&sentence.repeat(40), without_um);
        let clean = sentence.replace("um, ", "").repeat(40);
        assert_eq!(cleaned.text, Some(clean));
        assert!(asked.len() > 4);
        assert!(asked.iter().all(|p| p.split(' ').count() <= PIECE));
    }

    #[test]
    fn what_was_done_in_time_is_used() {
        let sentence = "We need, um, a new door for the house. ";
        let mut left = 2;
        let (cleaned, asked) = with(&sentence.repeat(40), |text| {
            left -= 1;
            if left < 0 {
                Err(Trouble::Slow)
            } else {
                without_um(text)
            }
        });
        let text = cleaned.text.unwrap();
        assert_eq!(asked.len(), 3, "nothing is asked after the time is up");
        assert_eq!(text.matches("We need").count(), 40);
        assert_eq!(text.matches("um, ").count(), 40 - 2 * (PIECE / 9));
        assert_eq!(cleaned.trouble, None, "it does work, only not fast enough");
    }

    #[test]
    fn trouble_is_told_and_the_text_stays() {
        for trouble in [
            Trouble::Slow,
            Trouble::Crashed,
            Trouble::NoMemory,
            Trouble::Failed("the file is damaged".into()),
        ] {
            let (cleaned, _) = with("We need, um, a new door.", |_| Err(trouble.clone()));
            assert_eq!(cleaned.text, None);
            assert_eq!(cleaned.trouble, Some(trouble));
        }
        let refused = |_: &str| Err(Trouble::Refused("too long".into()));
        let (cleaned, _) = with("We need, um, a new door.", refused);
        assert_eq!(cleaned, Cleaned::default(), "other texts still work");
    }

    #[test]
    fn a_text_is_cut_after_sentences_and_at_line_breaks() {
        assert_eq!(
            cut("One line here.\nAnd two."),
            ["One line here.", "And two."]
        );
        assert_eq!(cut("no full stop"), ["no full stop"]);
        assert_eq!(
            cut("Ask Mr. Meier today. Please."),
            ["Ask Mr. Meier today. Please."]
        );
        assert!(cut(" \n ").is_empty());
        let long = "word ".repeat(59) + "Mr. Meier came. He left.";
        assert_eq!(cut(&long).len(), 2);
        assert_eq!(cut(&long)[1], "He left.");
        let endless = "word ".repeat(400);
        assert_eq!(cut(&endless), [endless.trim()]);
        let (cleaned, asked) = with(&endless, without_um);
        assert_eq!((cleaned, asked.len()), (Cleaned::default(), 0));
    }

    /// Panics, or tells what happens to it.
    struct Watched(mpsc::Sender<&'static str>);

    impl Model for Watched {
        fn prepare(&mut self, _: &Path) {
            self.0.send("prepared").unwrap();
        }
        fn answer(&mut self, _: &Path, text: &str, _: Instant) -> Result<String, Trouble> {
            assert!(!text.contains("panic"), "as it was told to");
            without_um(text)
        }
        fn release(&mut self) {
            self.0.send("released").unwrap();
        }
    }

    fn ask(cleaner: &Cleaner, said: &str) -> Cleaned {
        let (send, answer) = mpsc::channel();
        assert!(cleaner.clean(Request {
            model: PathBuf::new(),
            said: said.into(),
            cancel: CancelToken::new(),
            until: Instant::now() + Duration::from_secs(60),
            answer: Box::new(move |cleaned| send.send(cleaned).unwrap()),
        }));
        answer.recv_timeout(Duration::from_secs(10)).unwrap()
    }

    #[test]
    fn an_idle_model_is_released() {
        let (send, told) = mpsc::channel();
        let cleaner = Cleaner::start(Box::new(Watched(send)), Duration::from_secs(600)).unwrap();
        let next = || told.recv_timeout(Duration::from_secs(10)).unwrap();
        cleaner.prepare(Path::new(""));
        assert_eq!(next(), "prepared");
        cleaner.release_after(Duration::from_millis(20));
        assert_eq!(next(), "released");
        cleaner.release_after(Duration::from_secs(600));
        cleaner.prepare(Path::new(""));
        cleaner.release();
        assert_eq!([next(), next()], ["prepared", "released"]);
    }

    #[test]
    fn a_mistake_in_here_costs_one_text_its_clean_up() {
        let (send, _told) = mpsc::channel();
        let cleaner = Cleaner::start(Box::new(Watched(send)), Duration::from_secs(600)).unwrap();
        let cleaned = ask(&cleaner, "This one will panic now.");
        assert_eq!(cleaned.trouble, Some(Trouble::Crashed));
        assert_eq!(cleaned.text, None);
        let cleaned = ask(&cleaner, "We need, um, a new door.");
        assert_eq!(cleaned.text.as_deref(), Some("We need, a new door."));
    }

    #[test]
    fn half_a_model_is_not_installed_and_can_be_deleted() {
        let folder = crate::paths::testing::Temp::new();
        let kept = Kept::new(&folder.0, "http://127.0.0.1:1");
        assert!(!kept.is_installed());
        let part = part_path(kept.path());
        fs::write(&part, "half").unwrap();
        fs::write(kept.path(), "damaged").unwrap();
        assert!(!kept.is_installed());
        fs::File::create(kept.path())
            .unwrap()
            .set_len(SIZE)
            .unwrap();
        assert!(kept.is_installed());
        kept.delete().unwrap();
        assert!(!kept.path().exists() && !part.exists());
        kept.delete().unwrap();
    }
}
