//! A recording that someone shares from another app, such as a voice message.
//! Android decodes the file. Here the sound becomes what a microphone would
//! have given, piece by piece, because half an hour of it is a lot of memory.

use crate::history::{Arriving, SHORTEST};
use serde::Serialize;
use std::{f64::consts::PI, time::Duration};
use yappr_link::audio::{self, SAMPLE_RATE};

/// More isn't accepted by a computer. Nobody has to stop speaking here, so it
/// may be longer than a dictation.
pub const LONGEST_SHARED: Duration = Duration::from_secs(1800);

/// Why a shared file isn't in the history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Refused {
    TooLong,
    /// Broken, or no sound at all.
    Unreadable,
    /// It has sound, but nobody speaks.
    Silent,
    /// The phone has no space left.
    Storage,
}

/// What was shared last, for as long as its page is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Shown {
    /// Of the entry in the history, unless it was refused.
    pub id: u64,
    pub refused: Option<Refused>,
}

/// What a piece of decoded sound consists of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sound {
    pub rate: u32,
    pub channels: u32,
    /// As Android numbers them, `AudioFormat.ENCODING_PCM_16BIT` and so on.
    pub encoding: u32,
}

impl Sound {
    /// One channel, or nothing if that can't be sound.
    fn mono(self, bytes: &[u8]) -> Option<Vec<f32>> {
        match self.encoding {
            2 => self.mix(bytes, |b| f32::from(i16::from_le_bytes(b)) / 32_768.),
            3 => self.mix(bytes, |[b]| (f32::from(b) - 128.) / 128.),
            4 => self.mix(bytes, f32::from_le_bytes),
            21 => self.mix(bytes, |[a, b, c]| {
                i32::from_le_bytes([0, a, b, c]) as f32 / 2_147_483_648.
            }),
            22 => self.mix(bytes, |b| i32::from_le_bytes(b) as f32 / 2_147_483_648.),
            _ => None,
        }
    }

    fn mix<const N: usize>(self, bytes: &[u8], read: impl Fn([u8; N]) -> f32) -> Option<Vec<f32>> {
        if !(1..=32).contains(&self.channels) {
            return None;
        }
        let channels = self.channels as usize;
        let frames = bytes.as_chunks::<N>().0.chunks_exact(channels);
        Some(
            frames
                .map(|frame| frame.iter().map(|b| read(*b)).sum::<f32>() / channels as f32)
                .collect(),
        )
    }
}

/// Makes 16 kHz out of any other rate. Unlike `audio::resample` it takes the
/// sound in pieces and works out the weights only once, which a phone notices.
struct Resampler {
    from: u32,
    /// `up` samples come out for `down` that go in.
    up: usize,
    down: usize,
    /// How far a sample is heard to each side.
    reach: usize,
    /// For each place between two samples, the weights of those around it.
    weights: Vec<f32>,
    /// What is still needed of what went in.
    kept: Vec<f32>,
    /// Where in `kept` the next sample comes from, in parts of `up`.
    at: usize,
}

impl Resampler {
    fn new(from: u32) -> Option<Self> {
        // No file has others, and the weights would take a lot of memory.
        if !(4_000..=192_000).contains(&from) {
            return None;
        }
        let (mut a, mut b) = (from, SAMPLE_RATE);
        while b > 0 {
            (a, b) = (b, a % b);
        }
        let (up, down) = ((SAMPLE_RATE / a) as usize, (from / a) as usize);
        // What is too high for 16 kHz has to go, or it comes back as noise.
        let cutoff = (f64::from(SAMPLE_RATE) / f64::from(from)).min(1.);
        let reach = (16. / cutoff).ceil() as usize;
        let mut weights = Vec::with_capacity(up * 2 * reach);
        for between in 0..up {
            let around: Vec<f64> = (0..2 * reach)
                .map(|n| {
                    let x = n as f64 - (reach - 1) as f64 - between as f64 / up as f64;
                    let window = 0.5 + 0.5 * (PI * x / reach as f64).cos();
                    let y = PI * x * cutoff;
                    window * if y.abs() < 1e-9 { 1. } else { y.sin() / y }
                })
                .collect();
            let sum: f64 = around.iter().sum();
            weights.extend(around.iter().map(|w| (w / sum) as f32));
        }
        Some(Self {
            from,
            up,
            down,
            reach,
            weights,
            // Silence before the first sample.
            kept: vec![0.; reach],
            at: reach * up,
        })
    }

    fn add(&mut self, heard: &[f32]) -> Vec<f32> {
        self.kept.extend_from_slice(heard);
        let mut out = Vec::with_capacity(heard.len() * self.up / self.down + 1);
        let around = 2 * self.reach;
        loop {
            let first = self.at / self.up + 1 - self.reach;
            let Some(heard) = self.kept.get(first..first + around) else {
                break;
            };
            let weights = &self.weights[self.at % self.up * around..][..around];
            out.push(heard.iter().zip(weights).map(|(h, w)| h * w).sum());
            self.at += self.down;
        }
        let done = (self.at / self.up + 1 - self.reach).min(self.kept.len());
        self.kept.drain(..done);
        self.at -= done * self.up;
        out
    }

    /// The last few samples, which waited for what comes after them.
    fn end(mut self) -> Vec<f32> {
        self.add(&vec![0.; self.reach])
    }
}

/// A file on its way in.
pub struct Incoming {
    file: Arriving,
    resampler: Option<Resampler>,
    /// How many samples there are so far.
    length: usize,
}

impl Incoming {
    pub fn new(file: Arriving) -> Self {
        Self {
            file,
            resampler: None,
            length: 0,
        }
    }

    pub fn add(&mut self, sound: Sound, bytes: &[u8]) -> Result<(), Refused> {
        let heard = sound.mono(bytes).ok_or(Refused::Unreadable)?;
        // Some files change their rate on the way.
        if self.resampler.as_ref().is_none_or(|r| r.from != sound.rate) {
            self.end_piece()?;
            self.resampler = Resampler::new(sound.rate);
        }
        let resampler = self.resampler.as_mut().ok_or(Refused::Unreadable)?;
        let heard = resampler.add(&heard);
        self.save(&heard)
    }

    fn end_piece(&mut self) -> Result<(), Refused> {
        let rest = self.resampler.take().map(Resampler::end);
        self.save(&rest.unwrap_or_default())
    }

    fn save(&mut self, heard: &[f32]) -> Result<(), Refused> {
        self.length += heard.len();
        if self.length > audio::samples(LONGEST_SHARED.as_secs_f64()) {
            return Err(Refused::TooLong);
        }
        let bytes: Vec<u8> = audio::to_i16(heard).flat_map(i16::to_le_bytes).collect();
        self.file.add(&bytes).map_err(|e| {
            log::error!("the shared recording can't be saved: {e}");
            Refused::Storage
        })
    }

    /// That was all, and from now on it's a recording like any other. `whole` is
    /// false if the rest couldn't be decoded.
    pub fn end(&mut self, whole: bool) -> Result<(), Refused> {
        self.end_piece()?;
        if !whole || self.length == 0 {
            Err(Refused::Unreadable)
        } else if audio::seconds(self.length) < SHORTEST {
            Err(Refused::Silent)
        } else {
            self.file.arrived().map_err(|e| {
                log::error!("the shared recording can't be kept: {e}");
                Refused::Storage
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::History;

    fn tone(rate: u32, seconds: f64, hertz: f64) -> Vec<f32> {
        (0..(f64::from(rate) * seconds) as usize)
            .map(|n| (2. * PI * hertz * n as f64 / f64::from(rate)).sin() as f32 * 0.5)
            .collect()
    }

    /// In pieces of odd lengths, as a decoder gives them.
    fn resampled(from: u32, heard: &[f32]) -> Vec<f32> {
        let mut resampler = Resampler::new(from).unwrap();
        let mut out = Vec::new();
        let mut rest = heard;
        for length in [1, 7, 960, 2, 1023, 333].into_iter().cycle() {
            let (piece, later) = rest.split_at(length.min(rest.len()));
            out.extend(resampler.add(piece));
            rest = later;
            if rest.is_empty() {
                break;
            }
        }
        out.extend(resampler.end());
        out
    }

    #[test]
    fn every_usual_rate_becomes_16_khz_and_keeps_its_tone() {
        for from in [
            8_000, 11_025, 16_000, 22_050, 24_000, 44_100, 48_000, 96_000,
        ] {
            let out = resampled(from, &tone(from, 1., 440.));
            assert!(out.len().abs_diff(16_000) <= 1, "{from}: {}", out.len());
            let want = tone(16_000, 1., 440.);
            for (n, (got, want)) in out.iter().zip(&want).enumerate().skip(100).take(15_000) {
                assert!((got - want).abs() < 0.01, "{from}, {n}: {got}, not {want}");
            }
        }
    }

    #[test]
    fn what_is_too_high_for_16_khz_is_gone_instead_of_becoming_another_tone() {
        let out = resampled(48_000, &tone(48_000, 1., 11_000.));
        let loudest = out[100..15_900].iter().fold(0f32, |l, s| l.max(s.abs()));
        assert!(loudest < 0.01, "{loudest}");
    }

    #[test]
    fn rates_that_no_file_has_are_refused() {
        for rate in [0, 1, 3_999, 192_001, u32::MAX] {
            assert!(Resampler::new(rate).is_none());
        }
        // The one with the most weights.
        assert!(Resampler::new(191_999).is_some());
    }

    #[test]
    fn every_way_to_write_a_sample_means_the_same() {
        let sound = |encoding, channels| Sound {
            rate: 16_000,
            channels,
            encoding,
        };
        let half = [
            (2, 16_384i16.to_le_bytes().to_vec()),
            (3, vec![192]),
            (4, 0.5f32.to_le_bytes().to_vec()),
            (21, vec![0, 0, 0x40]),
            (22, (1i32 << 30).to_le_bytes().to_vec()),
        ];
        for (encoding, bytes) in half {
            assert_eq!(sound(encoding, 1).mono(&bytes), Some(vec![0.5]));
            // Half a frame at the end is left out.
            assert_eq!(sound(encoding, 2).mono(&bytes), Some(vec![]));
        }
        let left = [16_384i16.to_le_bytes(), 0i16.to_le_bytes()].concat();
        assert_eq!(sound(2, 2).mono(&left), Some(vec![0.25]));
        assert_eq!(sound(13, 1).mono(&left), None);
        assert_eq!(sound(2, 0).mono(&left), None);
    }

    #[test]
    fn exactly_the_longest_recording_still_fits() {
        let dir = std::env::temp_dir().join(format!("yappr-longest-{}", std::process::id()));
        let mut history = History::load(&dir).unwrap();
        let mut incoming = Incoming::new(history.receive(1).unwrap().1);
        // As if most of it were there already.
        incoming.length = audio::samples(LONGEST_SHARED.as_secs_f64()) - 10;
        assert_eq!(incoming.save(&[0.; 10]), Ok(()));
        assert_eq!(incoming.save(&[0.]), Err(Refused::TooLong));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
