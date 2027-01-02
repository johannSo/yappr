//! A dictation that someone should turn into text.

use crate::recording::Recording;
use serde::{Deserialize, Serialize};
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};

/// Why there is no text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Problem {
    Cancelled,
    /// No model is installed on the computer that should transcribe.
    NoModel,
    OutOfMemory,
    /// Too much is waiting already.
    Busy,
    /// The other computer can't be reached.
    Unreachable,
    TooLong,
    #[serde(other)]
    Failed,
}

impl Problem {
    /// "desktop didn’t answer", with the name of whoever should have done it.
    pub fn explain(&self, on: &str) -> String {
        match self {
            Self::Unreachable => format!("{on} didn’t answer"),
            Self::NoModel => format!("{on} has no model yet"),
            Self::OutOfMemory => format!("{on} doesn’t have enough memory for this model"),
            Self::Busy => format!("{on} has too much to do"),
            Self::TooLong => "the recording is too long".into(),
            Self::Cancelled => "it was cancelled".into(),
            Self::Failed => format!("the model on {on} failed"),
        }
    }
}

pub type Answer = Result<Option<String>, Problem>;

/// A dictation to turn into text, here or on another computer.
pub struct Request {
    /// May still be growing.
    pub recording: Arc<Recording>,
    pub languages: Vec<String>,
    /// Nobody holds a key for it, so dictations go first.
    pub can_wait: bool,
    pub cancel: CancelToken,
    /// Called exactly once.
    pub answer: Box<dyn FnOnce(Answer) + Send>,
}

pub trait Transcriber: Send + Sync {
    /// Called when recording starts, so everything can get ready.
    fn transcribe(&self, request: Request);
}

type WhenCancelled = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Cancelled {
    is: AtomicBool,
    then: Mutex<Vec<WhenCancelled>>,
}

/// Tells whoever works on something that nobody waits for it any more.
#[derive(Clone, Default)]
pub struct CancelToken(Arc<Cancelled>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        let then = {
            let mut then = self.0.then.lock().unwrap_or_else(PoisonError::into_inner);
            self.0.is.store(true, Ordering::SeqCst);
            std::mem::take(&mut *then)
        };
        then.into_iter().for_each(|f| f());
    }

    /// Whether both are for the same thing.
    pub fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.is.load(Ordering::SeqCst)
    }

    /// Calls `f` when it is cancelled, or right away if it already was.
    pub fn when_cancelled(&self, f: impl FnOnce() + Send + 'static) {
        let mut then = self.0.then.lock().unwrap_or_else(PoisonError::into_inner);
        if self.is_cancelled() {
            drop(then);
            f();
        } else {
            then.push(Box::new(f));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_waits_for_a_cancellation_hears_of_it_once() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let hear = |n: i32| {
            let heard = heard.clone();
            move || heard.lock().unwrap().push(n)
        };
        let token = CancelToken::new();
        token.when_cancelled(hear(1));
        assert!(!token.is_cancelled() && heard.lock().unwrap().is_empty());
        token.clone().cancel();
        token.cancel();
        token.when_cancelled(hear(2));
        assert!(token.is_cancelled());
        assert_eq!(*heard.lock().unwrap(), [1, 2]);
    }
}
