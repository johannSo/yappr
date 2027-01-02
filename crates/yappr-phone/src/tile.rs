//! The tile in Android's Quick Settings. It records a note from wherever
//! someone is, and the note only goes into the history.

use crate::{Phone, Place, State, lock};
use std::time::Duration;

/// As long as the app waits after its button. Fingers tap twice, and the second
/// tap would end a note that just began, or begin one nobody knows about.
const DOUBLE_TAP: Duration = Duration::from_millis(500);

/// How the phone is when someone taps the tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    pub locked: bool,
    /// Whether Android lets Yappr use it.
    pub microphone: bool,
    /// Whether Android shows Yappr's notifications. The one about the recording
    /// is what says that it listens, and has the button to throw it away.
    pub notifications: bool,
}

/// What a tap on the tile does. Kotlin knows them by their number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tap {
    Nothing,
    Stop,
    /// Whoever holds the phone has to unlock it. Then it's a new tap.
    Unlock,
    /// Yappr is being spoken to somewhere else.
    Busy,
    /// Only the app can help. It says what is missing.
    App,
    Start,
}

impl Phone {
    pub fn tap(&self, held: Held) -> Tap {
        let inner = lock(&self.0.inner);
        if inner.noted.is_some_and(|at| at.elapsed() < DOUBLE_TAP) {
            return Tap::Nothing;
        }
        let recording = inner.recording.and_then(|id| inner.jobs.get(&id));
        match recording.map(|job| job.place) {
            // Also while it's locked: nobody should need a PIN to be left alone.
            Some(Place::Tile) => return Tap::Stop,
            // Whoever finds the phone mustn't be able to make it listen.
            _ if held.locked => return Tap::Unlock,
            Some(_) => return Tap::Busy,
            None => {}
        }
        let paired = self
            .look(&inner)
            .transcriber()
            .is_some_and(|c| !matches!(c.link, State::NotPaired | State::WrongComputer));
        if paired && held.microphone && held.notifications {
            Tap::Start
        } else {
            Tap::App
        }
    }
}
