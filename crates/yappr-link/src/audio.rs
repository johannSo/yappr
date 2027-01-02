//! Audio as the rest of the app sees it: 16 kHz, mono, `f32` in `[-1, 1]`.

use anyhow::{Context, Result, bail};
use std::path::Path;

pub const SAMPLE_RATE: u32 = 16_000;

/// How many samples `seconds` of audio take.
pub fn samples(seconds: f64) -> usize {
    (seconds * f64::from(SAMPLE_RATE)) as usize
}

pub fn seconds(samples: usize) -> f64 {
    samples as f64 / f64::from(SAMPLE_RATE)
}

/// Reads a WAV file of any common format and converts it to 16 kHz mono.
pub fn read_wav(path: &Path) -> Result<Vec<f32>> {
    let reader =
        hound::WavReader::open(path).with_context(|| format!("can't open {}", path.display()))?;
    decode_wav(reader)
}

/// The same for a file that is already in memory.
pub fn parse_wav(bytes: &[u8]) -> Result<Vec<f32>> {
    decode_wav(hound::WavReader::new(bytes)?)
}

fn decode_wav<R: std::io::Read>(mut reader: hound::WavReader<R>) -> Result<Vec<f32>> {
    let spec = reader.spec();
    if spec.channels == 0 || spec.sample_rate == 0 {
        bail!("the WAV file has no audio format");
    }
    let interleaved: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|s| s as f32 * scale))
                .collect::<Result<_, _>>()?
        }
    };
    let channels = usize::from(spec.channels);
    let mono: Vec<f32> = interleaved
        .chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect();
    Ok(resample(&mono, spec.sample_rate, SAMPLE_RATE))
}

/// Windowed-sinc resampling, for files only. Live audio is resampled by the
/// recorder.
pub fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    let mut resampler = Resampler::new(from, to);
    let mut out = resampler.push(input);
    out.extend(resampler.finish());
    out
}

/// The same for audio that comes bit by bit.
pub struct Resampler {
    /// This many steps out for every `from` steps in, without a common factor.
    from: usize,
    to: usize,
    /// How far to look in both directions.
    reach: usize,
    /// What each sample counts, for every place an output can have between two
    /// inputs. Working it out anew each time would take most of the time.
    weights: Vec<f32>,
    waiting: Vec<f32>,
    /// Where the next output is, in `to`ths of an input after `waiting[reach]`.
    at: usize,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        const HALF_WIDTH: f64 = 16.0;
        let common = greatest_common_divisor(from, to).max(1);
        let cutoff = (f64::from(to) / f64::from(from)).min(1.0);
        let half = HALF_WIDTH / cutoff;
        let reach = if from == to { 0 } else { half.ceil() as usize };
        let (from, to) = ((from / common) as usize, (to / common) as usize);
        let mut weights = Vec::new();
        for step in (0..to).filter(|_| reach > 0) {
            let weigh = |i: usize| {
                let x = i as f64 - reach as f64 - step as f64 / to as f64;
                if x.abs() > half {
                    return 0.0;
                }
                let window = 0.5 + 0.5 * (std::f64::consts::PI * x / half).cos();
                sinc(x * cutoff) * window
            };
            let all: Vec<f64> = (0..=2 * reach + 1).map(weigh).collect();
            let sum: f64 = all.iter().sum();
            weights.extend(all.iter().map(|w| (w / sum) as f32));
        }
        Self {
            from,
            to,
            reach,
            weights,
            waiting: vec![0.0; reach],
            at: 0,
        }
    }

    /// Everything that can be said by now.
    pub fn push(&mut self, input: &[f32]) -> Vec<f32> {
        if self.reach == 0 {
            return input.to_vec();
        }
        self.waiting.extend_from_slice(input);
        let width = 2 * self.reach + 2;
        let mut out = Vec::with_capacity(input.len() * self.to / self.from + 1);
        loop {
            let (first, step) = (self.at / self.to, self.at % self.to);
            let Some(near) = self.waiting.get(first..first + width) else {
                break;
            };
            let weights = &self.weights[step * width..(step + 1) * width];
            out.push(near.iter().zip(weights).map(|(s, w)| s * w).sum());
            self.at += self.from;
        }
        let done = (self.at / self.to).min(self.waiting.len());
        self.waiting.drain(..done);
        self.at -= done * self.to;
        out
    }

    /// The end, where nothing follows any more.
    pub fn finish(&mut self) -> Vec<f32> {
        // Just enough silence to look ahead from the very last sample.
        self.push(&vec![0.0; self.reach + usize::from(self.reach > 0)])
    }
}

fn greatest_common_divisor(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        greatest_common_divisor(b, a % b)
    }
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-9 {
        1.0
    } else {
        let px = std::f64::consts::PI * x;
        px.sin() / px
    }
}

/// Writes 16 kHz mono 16-bit PCM.
pub fn write_wav(path: &Path, pcm: &[f32]) -> Result<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec)
        .with_context(|| format!("can't write {}", path.display()))?;
    for s in to_i16(pcm) {
        writer.write_sample(s)?;
    }
    writer.finalize()?;
    Ok(())
}

pub fn to_i16(pcm: &[f32]) -> impl Iterator<Item = i16> + '_ {
    pcm.iter()
        .map(|s| (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16)
}

pub fn from_i16(s: i16) -> f32 {
    f32::from(s) / f32::from(i16::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampling_keeps_the_length_and_the_tone() {
        let tone: Vec<f32> = (0..48_000)
            .map(|n| (2.0 * std::f32::consts::PI * 440.0 * n as f32 / 48_000.0).sin())
            .collect();
        let out = resample(&tone, 48_000, 16_000);
        assert_eq!(out.len(), 16_000);
        for (n, s) in out.iter().enumerate().skip(100).take(15_000) {
            let want = (2.0 * std::f32::consts::PI * 440.0 * n as f32 / 16_000.0).sin();
            assert!((s - want).abs() < 0.02, "sample {n}: {s} instead of {want}");
        }
    }

    #[test]
    fn resampling_bit_by_bit_is_the_same_as_all_at_once() {
        for from in [8_000, 11_025, 22_050, 44_100, 48_000, 96_000] {
            let input: Vec<f32> = (0..from).map(|n| (n as f32 / 9.0).sin() * 0.5).collect();
            let whole = resample(&input, from, 16_000);
            assert!(whole.len().abs_diff(16_000) <= 1, "{from}: {}", whole.len());
            let mut resampler = Resampler::new(from, 16_000);
            let mut parts = Vec::new();
            for part in input.chunks(777) {
                parts.extend(resampler.push(part));
            }
            parts.extend(resampler.finish());
            assert_eq!(parts, whole, "{from}");
        }
    }

    #[test]
    fn sixteen_bit_audio_survives_a_round_trip() {
        for s in [i16::MIN + 1, -1, 0, 1, 1234, i16::MAX] {
            assert_eq!(to_i16(&[from_i16(s)]).next(), Some(s));
        }
    }

    #[test]
    fn a_wav_file_is_read_back_as_written() {
        let path = std::env::temp_dir().join(format!("yappr-wav-{}.wav", std::process::id()));
        let pcm: Vec<f32> = (0..1600).map(|n| (n as f32 / 50.0).sin() * 0.5).collect();
        write_wav(&path, &pcm).unwrap();
        let back = read_wav(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(back.len(), pcm.len());
        assert!(back.iter().zip(&pcm).all(|(a, b)| (a - b).abs() < 1e-3));
    }
}
