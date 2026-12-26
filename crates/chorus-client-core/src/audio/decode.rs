//! Decoding one track to interleaved `f32` at the file's own rate and channel count: symphonia for
//! the container and every codec it has, libopus (through `symphonia-adapter-libopus`) for Opus.
//! Gapless: encoder delay and padding are trimmed (packet `trim_start`/`trim_end`, which the
//! demuxers fill from the container: Ogg pre-skip and end granule, LAME/iTunes headers).
//!
//! Synchronous and blocking (file or network reads): it runs on the backend's decode thread.

use std::fs::File;
use std::path::Path;
use std::sync::OnceLock;

use chorus_domain::time::Position;
use symphonia::core::codecs::audio::well_known::{CODEC_ID_MP1, CODEC_ID_MP2, CODEC_ID_MP3, CODEC_ID_OPUS};
use symphonia::core::codecs::audio::{AudioCodecId, AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Duration, Time, TimeBase, Timestamp};

use super::drawn::Drawn;
use super::sound::Held;

/// Why a track can't be (or stopped being) decoded. The message is for logs and the UI.
#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    #[error("can't open the audio: {0}")]
    Open(String),
    #[error("unsupported audio: {0}")]
    Unsupported(String),
    #[error("decoding failed: {0}")]
    Decode(String),
    #[error("seek failed: {0}")]
    Seek(String),
}

/// The decoded stream's format (fixed for the life of a [`TrackDecoder`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spec {
    pub rate: u32,
    pub channels: usize,
}

/// symphonia's codecs plus Opus through libopus. One registry for the process.
fn codecs() -> &'static CodecRegistry {
    static CODECS: OnceLock<CodecRegistry> = OnceLock::new();
    CODECS.get_or_init(|| {
        let mut r = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut r);
        r.register_audio_decoder::<symphonia_adapter_libopus::OpusDecoder>();
        r
    })
}

/// One open track. [`TrackDecoder::next_block`] hands out decoded audio block by block.
pub struct TrackDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    spec: Spec,
    /// The track's time base (timestamps → time); `None`: the container has none, and seeking is
    /// refused.
    time_base: Option<TimeBase>,
    /// After a seek: output before this timestamp is dropped. By packet timestamp rather than a
    /// frame count, because what a decoder outputs right after a reset varies: Vorbis's first
    /// packet makes no audio (found by the seek test: a count dropped 1024 frames too many).
    seek_target: Option<Timestamp>,
    /// Frames the decoder trims that packet timestamps don't account for: Opus's pre-skip. The
    /// Ogg demuxer declares it as the track's delay but leaves the trimming to the libopus adapter,
    /// so a packet stamped `t` decodes to the audio at `t - pre-skip` (seen 2026-12-09: the first
    /// packet, stamped 0, gives 960 − 312 frames). Vorbis's demuxer trims itself: offset 0.
    pts_offset: u64,
    /// Audio to decode and drop before a seek target so the decoder's state has converged (see
    /// [`preroll_ms`]). Opus: RFC 7845 §4.6 asks for at least 80 ms. Measured on a 0.5-amplitude sine
    /// (2026-12-09), worst error in the first 10 ms after the target: no pre-roll 0.33, 80 ms
    /// 0.038, 120 ms 0.012 (as good as an unseeked start), 200 ms 0.005. 200 ms costs ~1 ms of CPU.
    preroll_ms: u64,
    buf: Vec<f32>,
    /// How much of a stream is read ahead; none of a file.
    pub(super) held: Option<Held>,
    /// The picture of a stream only this app reads.
    pub(super) drawn: Option<Drawn>,
}

impl std::fmt::Debug for TrackDecoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TrackDecoder")
            .field("track_id", &self.track_id)
            .field("spec", &self.spec)
            .finish_non_exhaustive()
    }
}

impl TrackDecoder {
    pub fn open_file(path: &Path) -> Result<Self, DecodeError> {
        let file = File::open(path).map_err(|e| DecodeError::Open(format!("{}: {e}", path.display())))?;
        Self::open(Box::new(file), path.extension().and_then(|e| e.to_str()))
    }

    /// `extension` only helps the probe; the content decides.
    pub fn open(source: Box<dyn MediaSource>, extension: Option<&str>) -> Result<Self, DecodeError> {
        let mss = MediaSourceStream::new(source, MediaSourceStreamOptions::default());
        let mut hint = Hint::new();
        if let Some(ext) = extension {
            hint.with_extension(ext);
        }
        let format = symphonia::default::get_probe()
            .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
            .map_err(|e| DecodeError::Unsupported(e.to_string()))?;
        let track =
            format.default_track(TrackType::Audio).ok_or_else(|| DecodeError::Unsupported("no audio track".into()))?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or_else(|| DecodeError::Unsupported("no audio codec parameters".into()))?
            .clone();
        let track_id = track.id;
        let time_base = track.time_base;
        let rate = params.sample_rate.ok_or_else(|| DecodeError::Unsupported("unknown sample rate".into()))?;
        let channels = params.channels.as_ref().map_or(0, symphonia::core::audio::Channels::count);
        if channels == 0 {
            return Err(DecodeError::Unsupported("unknown channel count".into()));
        }
        let decoder = codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default())
            .map_err(|e| DecodeError::Unsupported(e.to_string()))?;
        let opus = params.codec == CODEC_ID_OPUS;
        let preroll_ms = preroll_ms(params.codec);
        let pts_offset = if opus { track.delay.map_or(0, u64::from) } else { 0 };
        Ok(Self {
            format,
            decoder,
            track_id,
            spec: Spec { rate, channels },
            time_base,
            seek_target: None,
            pts_offset,
            preroll_ms,
            buf: Vec::new(),
            held: None,
            drawn: None,
        })
    }

    pub fn spec(&self) -> Spec {
        self.spec
    }

    /// How long the song is, where its container says so.
    pub fn seconds(&self) -> Option<u64> {
        let track = self.format.tracks().iter().find(|t| t.id == self.track_id)?;
        if let Some(frames) = track.num_frames.filter(|n| *n > 0) {
            return frames.checked_div(self.spec.rate.into());
        }
        // WebM tells it of the file as a whole.
        let file = self.format.media_info();
        let long = file.time_base?.calc_duration(file.duration?)?.as_secs();
        u64::try_from(long).ok().filter(|s| *s > 0)
    }

    /// The next decoded block (interleaved, `spec().channels` per frame), or `None` at the end.
    /// A corrupt packet is skipped (as players do); only unreadable input is an error.
    pub fn next_block(&mut self) -> Result<Option<&[f32]>, DecodeError> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                // `ResetRequired`: a chained Ogg stream changes; this track ends there.
                Ok(None) | Err(SymError::ResetRequired) => return Ok(None),
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
                Err(e) => return Err(DecodeError::Decode(e.to_string())),
            };
            if packet.track_id != self.track_id {
                continue;
            }
            // The time of this packet's first output frame: the decoder drops `trim_start` frames
            // (the encoder delay, on the first packets; an MP3 seek to 0 was 47 frames short
            // without this).
            let pts = packet.pts.saturating_add(packet.trim_start).saturating_sub(Duration::new(self.pts_offset));
            // A decoder panic (its bug, on a stream it chokes on) must not take the decode thread
            // down: it ends this track with an error instead. The decoder's state is then suspect,
            // so nothing more is read from it.
            let (decoder, buf) = (&mut self.decoder, &mut self.buf);
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let d = decoder.decode(&packet)?;
                buf.resize(d.samples_interleaved(), 0.0);
                d.copy_to_slice_interleaved(&mut buf[..]);
                Ok::<_, SymError>(d.frames())
            }));
            let frames = match outcome {
                Ok(Ok(frames)) => frames,
                Ok(Err(SymError::DecodeError(e))) => {
                    tracing::debug!(error = e, "skipping a corrupt packet");
                    continue;
                }
                Ok(Err(e)) => return Err(DecodeError::Decode(e.to_string())),
                Err(_) => return Err(DecodeError::Decode("the decoder panicked".into())),
            };
            if frames == 0 {
                continue;
            }
            let drop_frames = match self.seek_target {
                Some(target) => {
                    usize::try_from(frames_between(self.time_base, self.spec.rate, pts, target)).unwrap_or(usize::MAX)
                }
                None => 0,
            };
            if drop_frames >= frames {
                continue;
            }
            self.seek_target = None;
            // Corrupt data makes decoders emit samples far beyond full scale
            // (both Opus decoders, past ±2): clamp, and silence NaN, before anything plays it.
            let out = &mut self.buf[drop_frames * self.spec.channels..];
            clamp_to_full_scale(out);
            return Ok(Some(out));
        }
    }

    /// Continue from `to` (sample-accurate: decoding restarts at a packet before `to`, minus the
    /// codec's pre-roll, and the frames up to `to` are dropped).
    pub fn seek(&mut self, to: Position) -> Result<(), DecodeError> {
        let tb = self.time_base.ok_or_else(|| DecodeError::Seek("the track has no time base".into()))?;
        let target = tb
            .calc_timestamp(Time::from_millis_u64(to.0))
            .ok_or_else(|| DecodeError::Seek(format!("{} ms is out of range", to.0)))?;
        let preroll = self.preroll_ms.min(to.0);
        let time = Time::from_millis_u64(to.0 - preroll);
        self.format
            .seek(SeekMode::Accurate, SeekTo::Time { time, track_id: Some(self.track_id) })
            .map_err(|e| DecodeError::Seek(e.to_string()))?;
        self.decoder.reset();
        self.seek_target = Some(target);
        Ok(())
    }
}

/// Keeps samples within full scale; NaN becomes silence.
fn clamp_to_full_scale(samples: &mut [f32]) {
    for s in samples {
        *s = if s.is_nan() { 0.0 } else { s.clamp(-1.0, 1.0) };
    }
}

/// See [`TrackDecoder::preroll_ms`].
fn preroll_ms(codec: AudioCodecId) -> u64 {
    match codec {
        CODEC_ID_OPUS => 200,
        // The bit reservoir and the overlapping transform need the frames before. Measured: no
        // pre-roll, the first 10 ms after a seek were off by 0.55; with 30 ms, 1e-4 (like
        // elsewhere). 50 ms for margin.
        CODEC_ID_MP3 | CODEC_ID_MP2 | CODEC_ID_MP1 => 50,
        _ => 0,
    }
}

/// Frames from `from` to `to` (track timestamps); 0 if `to` isn't later.
fn frames_between(time_base: Option<TimeBase>, rate: u32, from: Timestamp, to: Timestamp) -> u64 {
    let Some(tb) = time_base else { return 0 };
    let ticks = u128::from(from.duration_to(to).map_or(0, Duration::get));
    let frames = ticks * u128::from(tb.numer.get()) * u128::from(rate) / u128::from(tb.denom.get());
    u64::try_from(frames).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::test_audio::{self, RATE, max_error};

    fn decode_all(path: &Path) -> (Spec, Vec<f32>) {
        let mut d = TrackDecoder::open_file(path).unwrap();
        let spec = d.spec();
        let mut out = Vec::new();
        while let Some(b) = d.next_block().unwrap() {
            out.extend_from_slice(b);
        }
        (spec, out)
    }

    /// Per format: the allowed error. A shift by one frame costs up to 0.029 (the sine's largest
    /// step), so these also catch misaligned trimming; measured 2026-12-09: Opus 0.011, Vorbis
    /// 0.011, MP3 0.0018, FLAC 1e-7, WAV 2e-5.
    const FORMATS: [(&str, f32); 5] = [("opus", 0.02), ("ogg", 0.02), ("mp3", 0.005), ("flac", 1e-5), ("wav", 1e-4)];

    #[test]
    fn every_format_decodes_to_the_exact_length_and_the_right_samples() {
        let dir = tempfile::tempdir().unwrap();
        for (ext, tolerance) in FORMATS {
            let p = test_audio::sine(dir.path(), "t", ext, 0, 3 * u64::from(RATE));
            let (spec, s) = decode_all(&p);
            assert_eq!(spec, Spec { rate: RATE, channels: 2 }, "{ext}");
            assert_eq!(s.len() / 2, 3 * RATE as usize, "{ext}: encoder delay and padding trimmed exactly");
            let err = max_error(&s, 0);
            assert!(err < tolerance, "{ext}: max error {err} ≥ {tolerance}");
        }
    }

    /// Gapless: one sine cut into two files decodes back to the sine, the seam included.
    #[test]
    fn a_sine_cut_in_two_files_decodes_without_a_gap() {
        let dir = tempfile::tempdir().unwrap();
        let half = 72_000; // 1.5 s: not a multiple of any codec's frame size
        for (ext, tolerance) in FORMATS {
            let (_, mut s) = decode_all(&test_audio::sine(dir.path(), "a", ext, 0, half));
            s.extend_from_slice(&decode_all(&test_audio::sine(dir.path(), "b", ext, half, 2 * half)).1);
            assert_eq!((s.len() / 2) as u64, 2 * half, "{ext}");
            let err = max_error(&s, 0);
            assert!(err < tolerance, "{ext}: max error {err} ≥ {tolerance} (a gap or overlap at the seam)");
        }
    }

    #[test]
    fn seek_lands_on_the_exact_frame() {
        let dir = tempfile::tempdir().unwrap();
        for (ext, tolerance) in FORMATS {
            let mut d =
                TrackDecoder::open_file(&test_audio::sine(dir.path(), "t", ext, 0, 3 * u64::from(RATE))).unwrap();
            // Near the start (inside the encoder delay and the pre-roll), mid-file, backwards.
            for ms in [1_234, 5, 2_500, 0, 700] {
                d.seek(Position(ms)).unwrap();
                let mut s = Vec::new();
                while let Some(b) = d.next_block().unwrap() {
                    s.extend_from_slice(b);
                }
                let first = ms * u64::from(RATE) / 1_000;
                assert_eq!((s.len() / 2) as u64, 3 * u64::from(RATE) - first, "{ext} @{ms} ms: frames after the seek");
                let err = max_error(&s, first);
                assert!(err < tolerance, "{ext} @{ms} ms: after seek, max error {err}");
            }
        }
    }

    #[test]
    fn samples_are_clamped_to_full_scale_and_nan_is_silenced() {
        let mut s = [2.5, -3.0, 0.5, f32::NAN, f32::INFINITY, -0.25];
        clamp_to_full_scale(&mut s);
        assert_eq!(s, [1.0, -1.0, 0.5, 0.0, 1.0, -0.25]);
    }

    /// A truncated file and one with corrupted bytes: the decoder ends early or skips, never
    /// panics (tried with libopus and symphonia-opus).
    #[test]
    fn a_damaged_opus_file_ends_or_fails_without_a_panic() {
        let dir = tempfile::tempdir().unwrap();
        let p = test_audio::sine(dir.path(), "t", "opus", 0, 3 * u64::from(RATE));
        let bytes = std::fs::read(&p).unwrap();
        let cut = dir.path().join("cut.opus");
        std::fs::write(&cut, &bytes[..bytes.len() * 3 / 5]).unwrap();
        let mut bad = bytes.clone();
        for b in &mut bad[bytes.len() * 3 / 4..bytes.len() * 3 / 4 + 400] {
            *b ^= 0x5a;
        }
        let corrupt = dir.path().join("corrupt.opus");
        std::fs::write(&corrupt, &bad).unwrap();
        for path in [cut, corrupt] {
            let mut d = TrackDecoder::open_file(&path).unwrap();
            let mut frames = 0;
            let end = loop {
                match d.next_block() {
                    Ok(Some(b)) => frames += b.len() / 2,
                    other => break other.map(|_| ()),
                }
            };
            eprintln!("{}: {frames} frames, then {end:?}", path.display());
            // ffmpeg's Ogg pages hold ~1 s, and a damaged or partial page is dropped whole.
            assert!(frames > RATE as usize / 2 && frames < 3 * RATE as usize, "{}: {frames}", path.display());
        }
    }
}
