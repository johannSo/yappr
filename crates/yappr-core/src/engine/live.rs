//! Models that can write along while someone speaks.

use super::{EngineError, LoadedModel, Vad};
use crate::{
    audio,
    live::{Ear, Words},
};
use transcribe_cpp::{
    ExtSlot, Model, ParakeetBufferedStreamOptions, RunOptions, StreamExtension, StreamOptions,
    sys::TRANSCRIBE_EXT_KIND_PARAKEET_BUFFERED_STREAM as BUFFERED,
};

/// Models with a limit begin anew in the first pause after this long. Some of
/// them get slower with every word.
const LONG: f64 = 20.;
/// Heard before the first word. With less of it, models misunderstand the
/// beginning, sometimes even in another script.
const BEFORE: f64 = 0.8;

/// Some models read a long stretch again for every second of speech. For
/// words that are only shown, a shorter one is good enough and a lot less
/// work.
fn options(model: &Model) -> StreamOptions {
    let short = ParakeetBufferedStreamOptions {
        left_ms: Some(1600),
        chunk_ms: Some(1040),
        right_ms: Some(560),
    };
    let family = model
        .accepts_ext(ExtSlot::Stream, BUFFERED)
        .then_some(StreamExtension::ParakeetBuffered(short));
    StreamOptions {
        family,
        ..Default::default()
    }
}

impl LoadedModel {
    /// Begins with `first` and goes on as long as `ear` has more.
    pub fn follow(
        &mut self,
        mut first: Vec<f32>,
        language: Option<&str>,
        limited: bool,
        ear: &mut dyn Ear,
    ) -> Result<(), EngineError> {
        let native = transcribe_cpp::CancelToken::new();
        self.session.set_cancel_token(&native);
        ear.cancel().when_cancelled(move || native.cancel());
        let run = RunOptions {
            language: language.map(str::to_owned),
            ..Default::default()
        };
        let options = options(&self.model);
        loop {
            let mut stream = self.session.stream(&run, &options)?;
            let mut loudness = Loudness::default();
            let mut fed = 0;
            let mut pcm = std::mem::take(&mut first);
            loop {
                if !pcm.is_empty() {
                    let changed = stream.feed(&pcm)?;
                    if changed.committed_changed || changed.tentative_changed {
                        let text = stream.text();
                        ear.heard(Words::new(&text.committed, &text.full));
                    }
                    fed += pcm.len();
                }
                let pause = loudness.is_pause(&pcm);
                if limited && audio::seconds(fed) >= if pause { LONG } else { 2. * LONG } {
                    break;
                }
                match ear.listen() {
                    Some(next) => pcm = next,
                    None => return Ok(()),
                }
            }
            if stream.finalize().is_ok() {
                let text = stream.text();
                ear.heard(Words::new(&text.full, &text.full));
            }
            ear.go_on();
        }
    }
}

/// Tells a pause from speech by comparing with everything before.
#[derive(Default)]
struct Loudness {
    sum: f64,
    pieces: f64,
}

impl Loudness {
    fn is_pause(&mut self, pcm: &[f32]) -> bool {
        if pcm.is_empty() {
            return false;
        }
        let power = pcm.iter().map(|s| f64::from(s * s)).sum::<f64>() / pcm.len() as f64;
        self.sum += power;
        self.pieces += 1.;
        // A quarter of the usual loudness.
        power * 16. < self.sum / self.pieces
    }
}

/// Waits for someone to begin to speak, and returns that beginning. Models
/// tend to make something up when nobody does. `None` means stop.
pub fn first_words(vad: &mut Vad, ear: &mut dyn Ear) -> Result<Option<Vec<f32>>, EngineError> {
    let mut waiting = Vec::new();
    while let Some(pcm) = ear.listen() {
        waiting.extend(pcm);
        let speech = vad
            .speech(&waiting)
            .map_err(|e| EngineError::Failed(e.to_string()))?;
        let before = audio::samples(BEFORE);
        if let Some(first) = speech.first() {
            return Ok(Some(waiting.split_off(first.start.saturating_sub(before))));
        }
        // Someone may just be beginning.
        waiting.drain(..waiting.len().saturating_sub(2 * before));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pause_is_much_quieter_than_the_rest() {
        let mut loudness = Loudness::default();
        assert!(!loudness.is_pause(&[]));
        assert!(!loudness.is_pause(&[0.2; 100]));
        assert!(!loudness.is_pause(&[0.1; 100]));
        assert!(loudness.is_pause(&[0.01; 100]));
        assert!(
            !Loudness::default().is_pause(&[0.; 100]),
            "nobody spoke yet"
        );
    }
}
