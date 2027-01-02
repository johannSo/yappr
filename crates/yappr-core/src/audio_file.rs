//! Reads audio files of every common kind, voice messages above all. The file
//! itself is never changed.

use crate::{
    audio::{self, Resampler, SAMPLE_RATE},
    engine::{CancelToken, segments},
};
use std::{fs::File, panic::AssertUnwindSafe, path::Path, sync::OnceLock, time::Duration};
use symphonia::core::{
    audio::GenericAudioBufferRef,
    codecs::{
        audio::{AudioDecoder, AudioDecoderOptions},
        registry::CodecRegistry,
    },
    errors::Error,
    formats::{FormatOptions, FormatReader, TrackType, probe::Hint},
    io::MediaSourceStream,
    meta::MetadataOptions,
};

/// The longest file the window takes. The audio waits in memory, about 2 MB
/// for each minute.
pub const LONGEST: Duration = Duration::from_secs(2 * 60 * 60);

/// A file goes to the model in pieces of at most this many seconds. A
/// dictation in between waits for one piece, not for the whole file.
const PIECE: f64 = 30.;
/// A pause between sentences rather than one between syllables.
const PAUSE: f64 = 0.3;

/// What was in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contents {
    /// 16 kHz, mono, cut in pauses.
    pieces: Vec<Vec<i16>>,
    /// Some of it couldn't be read.
    pub damaged: bool,
}

impl Contents {
    pub fn len(&self) -> usize {
        self.pieces.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    pub fn piece(&self, n: usize) -> Option<Vec<f32>> {
        let piece = self.pieces.get(n)?;
        Some(piece.iter().map(|s| audio::from_i16(*s)).collect())
    }

    /// The length up to piece `n`, in percent of everything.
    pub fn percent(&self, n: usize) -> u32 {
        let length = |pieces: &[Vec<i16>]| pieces.iter().map(Vec::len).sum::<usize>();
        let before = length(&self.pieces[..n.min(self.pieces.len())]);
        (before * 100 / length(&self.pieces).max(1)) as u32
    }
}

/// Why a file gives no text, as the window says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Unusable {
    #[error("This file can’t be opened")]
    Closed,
    #[error("Yappr can’t read this kind of file")]
    Unknown,
    #[error("This file is damaged")]
    Broken,
    #[error("This file is too long")]
    TooLong,
    #[error("Nobody speaks in this file")]
    Silent,
    #[error("It was cancelled")]
    Cancelled,
}

impl Unusable {
    /// What helps, or at least explains it.
    pub fn more(self) -> &'static str {
        match self {
            Self::Closed => "Maybe it was moved, or you may not read it",
            Self::Unknown => "WAV, MP3, M4A, OGG, Opus and FLAC work",
            Self::Broken => "There’s no sound left in it that makes sense",
            Self::TooLong => "Two hours is the most. Cut it into shorter ones",
            Self::Silent => "There’s nothing to write down",
            Self::Cancelled => "",
        }
    }
}

/// Reads all of it, which takes a few seconds for an hour. `longest` is where
/// it gives up.
pub fn read(
    path: &Path,
    longest: Option<Duration>,
    cancel: &CancelToken,
) -> Result<Contents, Unusable> {
    // Opening a pipe would wait for someone to write into it.
    let is_file = std::fs::metadata(path).is_ok_and(|m| m.is_file());
    let file = File::open(path).ok().filter(|_| is_file);
    let file = file.ok_or(Unusable::Closed)?;
    // Files come from anywhere. A mistake in a decoder isn't worth more than
    // the file.
    std::panic::catch_unwind(AssertUnwindSafe(|| decode(file, longest, cancel))).unwrap_or_else(
        |_| {
            log::warn!("a decoder panicked");
            Err(Unusable::Broken)
        },
    )
}

fn codecs() -> &'static CodecRegistry {
    static CODECS: OnceLock<CodecRegistry> = OnceLock::new();
    CODECS.get_or_init(|| {
        let mut codecs = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut codecs);
        codecs.register_audio_decoder::<symphonia_opus::OpusDecoder>();
        codecs
    })
}

struct Track {
    id: u32,
    decoder: Box<dyn AudioDecoder>,
    /// In seconds, if the file says so.
    length: Option<f64>,
}

fn track(format: &dyn FormatReader) -> Option<Track> {
    let track = format.default_track(TrackType::Audio)?;
    let params = track.codec_params.as_ref()?.audio()?;
    let options = AudioDecoderOptions::default();
    let decoder = codecs().make_audio_decoder(params, &options);
    let length = track.time_base.zip(track.duration);
    Some(Track {
        id: track.id,
        decoder: decoder
            .inspect_err(|e| log::info!("there is no decoder for this file: {e}"))
            .ok()?,
        length: length
            .and_then(|(base, length)| base.calc_duration(length))
            .map(|length| length.as_secs_f64()),
    })
}

fn decode(
    file: File,
    longest: Option<Duration>,
    cancel: &CancelToken,
) -> Result<Contents, Unusable> {
    let longest = longest.map_or(f64::INFINITY, |l| l.as_secs_f64());
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    // It looks at the contents. Names are often wrong.
    let mut format = symphonia::default::get_probe()
        .probe(
            &Hint::new(),
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| {
            log::info!("this file can't be read: {e}");
            match e {
                // It says this of an M4A without its end, too.
                Error::Unsupported(why) if !why.contains("missing moov") => Unusable::Unknown,
                _ => Unusable::Broken,
            }
        })?;
    let mut track = track(format.as_ref()).ok_or(Unusable::Unknown)?;
    let promised = track.length;
    if promised.is_some_and(|l| l > longest) {
        return Err(Unusable::TooLong);
    }
    let mut out = Pieces::default();
    let (mut good, mut bad) = (0u64, 0u64);
    let mut cut_short = false;
    loop {
        if cancel.is_cancelled() {
            return Err(Unusable::Cancelled);
        }
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            // Several recordings, one after another in the same file.
            Err(Error::ResetRequired) => match self::track(format.as_ref()) {
                Some(next) => {
                    track = next;
                    continue;
                }
                None => break,
            },
            Err(e) => {
                log::info!("the file ends early: {e}");
                cut_short = true;
                break;
            }
        };
        if packet.track_id != track.id {
            continue;
        }
        match track.decoder.decode(&packet) {
            Ok(heard) if out.push(&heard) => good += 1,
            _ => bad += 1,
        }
        if out.seconds() > longest {
            return Err(Unusable::TooLong);
        }
    }
    // Pictures and the like can look like audio for a moment.
    if bad > good || (good == 0 && cut_short) {
        return Err(Unusable::Broken);
    }
    let read = out.seconds();
    let missing = promised.is_some_and(|l| read < l * 0.98 - 1.);
    // A few bad packets are only a crackle. MP3s cut out of longer ones even
    // start with some.
    let crackles = bad > 3 && bad * 50 > good;
    Ok(Contents {
        pieces: out.finish(),
        damaged: cut_short || missing || crackles,
    })
}

/// Turns whatever a decoder gives into what the model wants to hear.
#[derive(Default)]
struct Pieces {
    done: Vec<Vec<i16>>,
    /// The start of the next piece.
    open: Vec<f32>,
    samples: usize,
    resampler: Option<(u32, Resampler)>,
    interleaved: Vec<f32>,
}

impl Pieces {
    fn seconds(&self) -> f64 {
        audio::seconds(self.samples)
    }

    /// `false` if it makes no sense.
    fn push(&mut self, heard: &GenericAudioBufferRef) -> bool {
        let (rate, channels) = (heard.spec().rate(), heard.spec().channels().count());
        // Nobody records with others, and they would take a lot of memory.
        if !(4_000..=400_000).contains(&rate) || channels == 0 {
            return false;
        }
        if self.resampler.as_ref().is_none_or(|r| r.0 != rate) {
            self.end_resampling();
            self.resampler = Some((rate, Resampler::new(rate, SAMPLE_RATE)));
        }
        heard.copy_to_vec_interleaved(&mut self.interleaved);
        let mono: Vec<f32> = self
            .interleaved
            .chunks_exact(channels)
            .map(|frame| frame.iter().sum::<f32>() / channels as f32)
            // Damaged files have sounds of any loudness.
            .map(|s| if s.is_finite() { s.clamp(-1., 1.) } else { 0. })
            .collect();
        if let Some((_, resampler)) = &mut self.resampler {
            let pcm = resampler.push(&mono);
            self.add(&pcm);
        }
        true
    }

    fn end_resampling(&mut self) {
        if let Some((_, mut resampler)) = self.resampler.take() {
            let pcm = resampler.finish();
            self.add(&pcm);
        }
    }

    fn add(&mut self, pcm: &[f32]) {
        self.samples += pcm.len();
        self.open.extend_from_slice(pcm);
        let most = audio::samples(PIECE);
        while self.open.len() > most {
            let end = segments::quietest(&self.open, most / 2, most, audio::samples(PAUSE));
            let rest = self.open.split_off(end);
            self.close(rest);
        }
    }

    fn close(&mut self, rest: Vec<f32>) {
        let piece = std::mem::replace(&mut self.open, rest);
        if !piece.is_empty() {
            self.done.push(audio::to_i16(&piece).collect());
        }
    }

    fn finish(mut self) -> Vec<Vec<i16>> {
        self.end_resampling();
        self.close(Vec::new());
        self.done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::testing::Temp;
    use std::{fs, path::PathBuf};

    /// The first 3.5 seconds of `jfk.wav`, as different apps would save them.
    const KINDS: [&str; 8] = [
        "whatsapp.ogg",
        "vorbis.ogg",
        "speech.mp3",
        "speech.m4a",
        "lossless.m4a",
        "speech.aac",
        "speech.flac",
        "speech.wav",
    ];

    fn sample(name: &str) -> PathBuf {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/files");
        Path::new(folder).join(name)
    }

    fn original() -> Vec<f32> {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/speech/jfk.wav");
        audio::read_wav(Path::new(file)).unwrap()
    }

    fn open(path: &Path) -> Result<Contents, Unusable> {
        read(path, None, &CancelToken::new())
    }

    fn sound(contents: &Contents) -> Vec<f32> {
        (0..contents.len())
            .flat_map(|n| contents.piece(n).unwrap())
            .collect()
    }

    /// How loud it is, 20 times a second.
    fn loudness(pcm: &[f32]) -> Vec<f32> {
        let loud = |part: &[f32]| part.iter().map(|s| s * s).sum::<f32>().sqrt();
        pcm.chunks(audio::samples(0.05)).map(loud).collect()
    }

    /// 1 if they get louder and quieter together.
    fn likeness(a: &[f32], b: &[f32]) -> f32 {
        let middle = |x: &[f32]| x.iter().sum::<f32>() / x.len() as f32;
        let (ma, mb) = (middle(a), middle(b));
        let sum = |f: &dyn Fn(f32, f32) -> f32| -> f32 {
            a.iter().zip(b).map(|(a, b)| f(a - ma, b - mb)).sum()
        };
        sum(&|a, b| a * b) / (sum(&|a, _| a * a) * sum(&|_, b| b * b)).sqrt()
    }

    #[test]
    fn every_common_kind_of_file_sounds_like_the_original() {
        let wanted = loudness(&original());
        for name in KINDS {
            let contents = open(&sample(name)).unwrap();
            let sound = sound(&contents);
            assert!(!contents.damaged, "{name}");
            let length = audio::seconds(sound.len());
            assert!((3.45..3.7).contains(&length), "{name}: {length} s");
            // Some kinds put a moment of silence in front.
            let alike = (0..=10)
                .map(|n| loudness(&sound[audio::samples(f64::from(n) * 0.01)..]))
                .map(|heard| likeness(&heard[..66], &wanted[..66]))
                .fold(0., f32::max);
            assert!(alike > 0.98, "{name}: {alike}");
        }
    }

    #[test]
    fn a_wrong_name_doesnt_matter_and_the_file_stays_as_it_is() {
        let temp = Temp::new();
        let path = temp.0.join("Voice message.mp3");
        fs::copy(sample("whatsapp.ogg"), &path).unwrap();
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(open(&path), open(&sample("whatsapp.ogg")));
        assert_eq!(
            fs::read(&path).unwrap(),
            fs::read(sample("whatsapp.ogg")).unwrap()
        );
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
    }

    #[test]
    fn what_isnt_audio_is_refused() {
        let temp = Temp::new();
        assert_eq!(open(&temp.0), Err(Unusable::Closed));
        assert_eq!(open(&temp.0.join("nothing.ogg")), Err(Unusable::Closed));
        let empty = temp.0.join("empty.ogg");
        fs::write(&empty, "").unwrap();
        assert_eq!(open(&empty), Err(Unusable::Unknown));
        for name in [
            "README.md",
            "assets/logo/icon-256.png",
            "assets/fonts/Nunito-500.ttf",
        ] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            assert_eq!(open(&path.join(name)), Err(Unusable::Unknown), "{name}");
        }
    }

    #[test]
    fn half_a_file_gives_what_is_left_of_it() {
        let temp = Temp::new();
        for name in KINDS {
            let bytes = fs::read(sample(name)).unwrap();
            let path = temp.0.join(name);
            fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
            // The list of what is where comes last in these.
            if name.ends_with("m4a") {
                assert_eq!(open(&path), Err(Unusable::Broken), "{name}");
                continue;
            }
            let length = audio::seconds(sound(&open(&path).unwrap()).len());
            assert!((1.0..3.0).contains(&length), "{name}: {length} s");
        }
    }

    #[test]
    fn a_damaged_file_never_ends_in_a_crash() {
        let temp = Temp::new();
        let path = temp.0.join("damaged");
        // Always the same ones, so that a failure can be repeated.
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut random = move |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as usize % below
        };
        for name in KINDS {
            let whole = fs::read(sample(name)).unwrap();
            for _ in 0..12 {
                let mut bytes = whole.clone();
                for _ in 0..=random(40) {
                    let at = random(bytes.len());
                    bytes[at] = random(256) as u8;
                }
                fs::write(&path, &bytes).unwrap();
                let longest = Some(Duration::from_secs(60));
                if let Ok(contents) = read(&path, longest, &CancelToken::new()) {
                    assert!(sound(&contents).iter().all(|s| s.abs() <= 1.0), "{name}");
                }
            }
        }
    }

    #[test]
    fn long_files_are_cut_in_pauses_and_lose_nothing() {
        let temp = Temp::new();
        let path = temp.0.join("long.wav");
        let mut speech = original();
        speech.extend([0.; 16_000]);
        let long: Vec<f32> = speech.iter().copied().cycle().take(1_600_000).collect();
        audio::write_wav(&path, &long).unwrap();
        let contents = open(&path).unwrap();
        assert!((4..=7).contains(&contents.len()), "{}", contents.len());
        assert!(contents.pieces.iter().all(|p| p.len() <= 480_000));
        let back = sound(&contents);
        assert_eq!(back.len(), long.len());
        assert!(back.iter().zip(&long).all(|(a, b)| (a - b).abs() < 0.001));
        let mut end = 0;
        for piece in &contents.pieces[..contents.len() - 1] {
            end += piece.len();
            let around = &back[end - 1_600..end + 1_600];
            assert!(around.iter().all(|s| s.abs() < 0.02), "cut at {end}");
        }
        assert_eq!((contents.percent(0), contents.percent(99)), (0, 100));

        let longest = Some(Duration::from_secs(60));
        let result = read(&path, longest, &CancelToken::new());
        assert_eq!(result, Err(Unusable::TooLong));
        let cancel = CancelToken::new();
        cancel.cancel();
        assert_eq!(read(&path, None, &cancel), Err(Unusable::Cancelled));
    }
}
