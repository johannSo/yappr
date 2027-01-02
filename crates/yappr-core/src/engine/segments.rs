//! Deciding which parts of a recording go to the model, and joining the text
//! that comes back.

use crate::audio::{SAMPLE_RATE, samples};

/// Samples `start..end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn len(&self) -> usize {
        self.end - self.start
    }

    pub fn is_empty(&self) -> bool {
        self.end == self.start
    }
}

/// Kept around speech, so a soft first or last sound isn't cut off.
const PADDING: usize = SAMPLE_RATE as usize / 5;

/// Turns the speech found in `pcm` into the stretches to transcribe, none
/// longer than `limit` samples. Cuts fall in pauses wherever there is one.
pub fn plan(speech: &[Span], pcm: &[f32], limit: Option<usize>) -> Vec<Span> {
    let (Some(first), Some(last)) = (speech.first(), speech.last()) else {
        return Vec::new();
    };
    let whole = Span {
        start: first.start.saturating_sub(PADDING),
        end: (last.end + PADDING).min(pcm.len()),
    };
    let limit = limit.unwrap_or(usize::MAX).max(samples(1.0));
    let mut out = Vec::new();
    let mut start = whole.start;
    while whole.end - start > limit {
        let end = cut(speech, pcm, start, start + limit);
        out.push(Span { start, end });
        start = end;
    }
    out.push(Span {
        start,
        end: whole.end,
    });
    out
}

/// The best place to cut in the second half of `start..latest`: the middle of
/// the longest pause, or the quietest moment when nobody paused.
fn cut(speech: &[Span], pcm: &[f32], start: usize, latest: usize) -> usize {
    let earliest = start + (latest - start) / 2;
    let pause = speech
        .windows(2)
        .map(|pair| (pair[0].end.max(earliest), pair[1].start.min(latest)))
        .filter(|(from, to)| to > from)
        .max_by_key(|(from, to)| to - from);
    if let Some((from, to)) = pause {
        return from + (to - from) / 2;
    }
    quietest(pcm, earliest, latest, samples(0.05))
}

/// The middle of the quietest `window` samples in `earliest..latest`.
pub fn quietest(pcm: &[f32], earliest: usize, latest: usize, window: usize) -> usize {
    let energy = |at: usize| pcm[at..at + window].iter().map(|s| s * s).sum::<f32>();
    (earliest..latest.saturating_sub(window))
        .step_by(window / 2)
        .map(|at| (at, energy(at)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(latest, |(at, _)| at + window / 2)
}

/// Joins the text of consecutive stretches. Chinese, Japanese and Thai don't
/// put spaces between words.
pub fn join(parts: &[String]) -> String {
    let mut out = String::new();
    for part in parts.iter().map(|p| p.trim()).filter(|p| !p.is_empty()) {
        let spaced = match (out.chars().next_back(), part.chars().next()) {
            (Some(a), Some(b)) => !(is_unspaced(a) || is_unspaced(b)),
            _ => false,
        };
        if spaced {
            out.push(' ');
        }
        out.push_str(part);
    }
    out
}

fn is_unspaced(c: char) -> bool {
    matches!(c as u32,
        0x0E00..=0x0E7F | 0x3000..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xFF00..=0xFFEF)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(start: f64, end: f64) -> Span {
        Span {
            start: samples(start),
            end: samples(end),
        }
    }

    #[test]
    fn nothing_to_transcribe_without_speech() {
        assert!(plan(&[], &vec![0.0; samples(5.0)], None).is_empty());
    }

    #[test]
    fn silence_around_speech_is_trimmed_with_a_little_padding() {
        let pcm = vec![0.0; samples(10.0)];
        assert_eq!(
            plan(&[span(2.0, 4.0), span(5.0, 6.0)], &pcm, None),
            [span(1.8, 6.2)]
        );
        assert_eq!(plan(&[span(0.1, 9.95)], &pcm, None), [span(0.0, 10.0)]);
    }

    #[test]
    fn long_recordings_are_cut_in_the_longest_pause() {
        let pcm = vec![0.1; samples(50.0)];
        let speech = [span(0.0, 16.0), span(16.2, 24.0), span(26.0, 50.0)];
        let parts = plan(&speech, &pcm, Some(samples(30.0)));
        assert_eq!(parts, [span(0.0, 25.0), span(25.0, 50.0)]);
    }

    #[test]
    fn speech_without_a_pause_is_cut_where_it_is_quietest() {
        let mut pcm = vec![0.5; samples(40.0)];
        pcm[samples(22.0)..samples(22.2)].fill(0.0);
        let parts = plan(&[span(0.0, 40.0)], &pcm, Some(samples(30.0)));
        assert_eq!(parts.len(), 2);
        assert!((samples(22.0)..samples(22.2)).contains(&parts[0].end));
    }

    #[test]
    fn parts_cover_everything_and_stay_within_the_limit() {
        let pcm = vec![0.3; samples(301.0)];
        let limit = samples(28.0);
        let parts = plan(&[span(0.0, 301.0)], &pcm, Some(limit));
        assert_eq!(parts[0].start, 0);
        assert_eq!(parts.last().unwrap().end, pcm.len());
        assert!(parts.iter().all(|p| !p.is_empty() && p.len() <= limit));
        assert!(parts.windows(2).all(|p| p[0].end == p[1].start));
    }

    #[test]
    fn joined_text_has_spaces_only_where_the_language_does() {
        let parts = |a: &str, b: &str| join(&[a.to_owned(), b.to_owned()]);
        assert_eq!(
            parts("Hello there.", "How are you?"),
            "Hello there. How are you?"
        );
        assert_eq!(
            parts("こんにちは。", "元気ですか"),
            "こんにちは。元気ですか"
        );
        assert_eq!(parts("", "Only this"), "Only this");
    }
}
