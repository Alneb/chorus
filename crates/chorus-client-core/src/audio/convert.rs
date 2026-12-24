//! Conforming decoded audio to the output: channel count, then sample rate (rubato's synchronous
//! FFT resampler: the ratio between a file and a device is fixed).
//!
//! Per track: a [`Conformer`] is made for each load, so a resampler's start-up delay and its tail
//! belong to that track. The delay is cut from the start and the tail flushed at the end, so a
//! resampled track keeps its exact length (`ceil(frames × out / in)`). Where the next track of the same
//! rate follows, the resampler goes on into it ([`Conformer::join`]): resampled apart, both would fade
//! for a moment at the seam, as if silence came after the one and before the other.

use chorus_domain::num::float;
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Indexing, Resampler};

use super::decode::Spec;

/// Input frames per resampler chunk: ~21 ms at 48 kHz.
const CHUNK: usize = 1024;

/// How much of the next track [`Conformer::join`] needs: the chunk that waits to be filled, and those until the
/// filter's delay is over.
pub const JOIN_FRAMES: usize = 4 * CHUNK;

#[derive(Debug, thiserror::Error)]
#[error("resampling failed: {0}")]
pub struct ConvertError(String);

/// Turns blocks in the file's [`Spec`] into blocks in the output's.
pub struct Conformer {
    from: Spec,
    to: Spec,
    mapped: Vec<f32>,
    resampling: Option<Resampling>,
}

impl std::fmt::Debug for Conformer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Conformer").field("from", &self.from).field("to", &self.to).finish_non_exhaustive()
    }
}

struct Resampling {
    fft: Fft<f32>,
    /// Input (already in the output's channel count) waiting for a full chunk.
    pending: Vec<f32>,
    out: Vec<f32>,
    scratch: Vec<f32>,
    /// Output frames still to drop: the resampler's start-up delay.
    delay_left: usize,
    in_frames: u64,
    out_frames: u64,
}

impl Conformer {
    pub fn new(from: Spec, to: Spec) -> Result<Self, ConvertError> {
        let resampling = if from.rate == to.rate {
            None
        } else {
            let fft = Fft::<f32>::new(from.rate as usize, to.rate as usize, CHUNK, to.channels, FixedSync::Input)
                .map_err(|e| ConvertError(e.to_string()))?;
            let delay_left = fft.output_delay();
            let scratch = vec![0.0; fft.output_frames_max() * to.channels];
            Some(Resampling {
                fft,
                pending: Vec::new(),
                out: Vec::new(),
                scratch,
                delay_left,
                in_frames: 0,
                out_frames: 0,
            })
        };
        Ok(Self { from, to, mapped: Vec::new(), resampling })
    }

    /// Convert one block; the result may be shorter or empty while the resampler fills a chunk.
    pub fn push(&mut self, block: &[f32]) -> Result<&[f32], ConvertError> {
        self.mapped.clear();
        map_channels(block, self.from.channels, self.to.channels, &mut self.mapped);
        match self.resampling.as_mut() {
            None => Ok(&self.mapped),
            Some(r) => {
                r.in_frames += (self.mapped.len() / self.to.channels) as u64;
                r.pending.extend_from_slice(&self.mapped);
                r.out.clear();
                r.run(self.to.channels, None)?;
                Ok(&r.out)
            }
        }
    }

    pub const fn to(&self) -> Spec {
        self.to
    }

    /// Whether a track of `next` can go through this one after its own: only where there is a filter to run on.
    pub fn goes_on_as(&self, next: &Self) -> bool {
        self.resampling.is_some() && self.from == next.from && self.to == next.to
    }

    /// The end of the track, with the beginning of the next (`JOIN_FRAMES` of it at least): what is still this one's,
    /// and what is the next one's, whose blocks go into this conformer from here on.
    pub fn join(&mut self, next: &[f32]) -> Result<(Vec<f32>, Vec<f32>), ConvertError> {
        let end = self.expected();
        let done = self.resampling.as_ref().map_or(0, |r| r.out_frames);
        let ch = self.to.channels;
        let mut last = self.push(next)?.to_vec();
        let ours = usize::try_from(end.saturating_sub(done)).unwrap_or(usize::MAX).saturating_mul(ch);
        let first = last.split_off(ours.min(last.len()));
        Ok((last, first))
    }

    /// How long all that went in is once it is out.
    fn expected(&self) -> u64 {
        let frames = self.resampling.as_ref().map_or(0, |r| r.in_frames);
        let out = (u128::from(frames) * u128::from(self.to.rate)).div_ceil(u128::from(self.from.rate));
        u64::try_from(out).unwrap_or(u64::MAX)
    }

    /// The end of the track: whatever the resampler still holds, so the track keeps its length.
    pub fn finish(&mut self) -> Result<&[f32], ConvertError> {
        let expected = self.expected();
        match self.resampling.as_mut() {
            None => Ok(&[]),
            Some(r) => {
                r.out.clear();
                r.run(self.to.channels, Some(expected))?;
                // The last chunk was padded with silence: cut what lies past the expected length.
                let excess = usize::try_from(r.out_frames.saturating_sub(expected)).unwrap_or(usize::MAX);
                r.out.truncate(r.out.len().saturating_sub(excess * self.to.channels));
                r.out_frames -= excess as u64;
                Ok(&r.out)
            }
        }
    }
}

impl Resampling {
    /// Resample every full chunk of `pending` into `out`. With `flush_to` (the track's expected
    /// output length), also the rest, zero-padded, and silence after it until the delayed tail is
    /// out.
    fn run(&mut self, ch: usize, flush_to: Option<u64>) -> Result<(), ConvertError> {
        let mut consumed = 0;
        loop {
            let need = self.fft.input_frames_next();
            let available = self.pending.len() / ch - consumed;
            let partial = if available >= need {
                None
            } else if flush_to.is_some_and(|expected| available > 0 || self.out_frames < expected) {
                Some(available)
            } else {
                break;
            };
            let frames_in = partial.unwrap_or(need);
            let input = &self.pending[consumed * ch..(consumed + frames_in) * ch];
            let adapter_in = InterleavedSlice::new(input, ch, frames_in).map_err(|e| ConvertError(e.to_string()))?;
            let out_cap = self.scratch.len() / ch;
            let mut adapter_out =
                InterleavedSlice::new_mut(&mut self.scratch, ch, out_cap).map_err(|e| ConvertError(e.to_string()))?;
            let indexing = Indexing { partial_len: partial, ..Indexing::default() };
            let (_, produced) = self
                .fft
                .process_into_buffer(&adapter_in, &mut adapter_out, Some(&indexing))
                .map_err(|e| ConvertError(e.to_string()))?;
            consumed += frames_in;
            let skip = self.delay_left.min(produced);
            self.delay_left -= skip;
            self.out.extend_from_slice(&self.scratch[skip * ch..produced * ch]);
            self.out_frames += (produced - skip) as u64;
        }
        self.pending.drain(..consumed * ch);
        Ok(())
    }
}

/// Interleaved `from` channels → `to` channels. Mono spreads to every channel; more channels
/// become mono by averaging; surround becomes stereo by [`to_stereo`]; otherwise the first channels are
/// kept and missing ones are silent.
fn map_channels(block: &[f32], from: usize, to: usize, out: &mut Vec<f32>) {
    if from == to {
        out.extend_from_slice(block);
        return;
    }
    let surround = if to == 2 { to_stereo(from) } else { None };
    for frame in block.chunks_exact(from) {
        if from == 1 {
            out.extend(std::iter::repeat_n(frame[0], to));
        } else if to == 1 {
            out.push(frame.iter().sum::<f32>() / float(from));
        } else if let Some(parts) = surround {
            let side = |of: fn(&(f32, f32)) -> f32| frame.iter().zip(parts).map(|(s, p)| s * of(p)).sum::<f32>();
            out.extend([side(|p| p.0), side(|p| p.1)]);
        } else {
            out.extend((0..to).map(|c| frame.get(c).copied().unwrap_or(0.0)));
        }
    }
}

/// How much of each channel goes to the left and the right (ITU-R BS.775: the centre and the surrounds
/// 3 dB down, no deep-bass channel), scaled so that the loudest frame there can be isn't cut off. The
/// channels come in the order of a WAV file, which FLAC and the decoders keep.
const fn to_stereo(from: usize) -> Option<&'static [(f32, f32)]> {
    /// 1 / (1 + √½): two channels meet on a side.
    const A: f32 = 0.585_786;
    const A3: f32 = 0.414_214;
    /// 1 / (1 + 2√½): three.
    const B: f32 = 0.414_214;
    const B3: f32 = 0.292_893;
    /// 1 / (1 + 3√½): four.
    const C: f32 = 0.320_377;
    const C3: f32 = 0.226_541;
    Some(match from {
        // L R C
        3 => &[(A, 0.0), (0.0, A), (A3, A3)],
        // L R, behind L R
        4 => &[(A, 0.0), (0.0, A), (A3, 0.0), (0.0, A3)],
        // L R C, behind L R
        5 => &[(B, 0.0), (0.0, B), (B3, B3), (B3, 0.0), (0.0, B3)],
        // L R C, bass, behind L R
        6 => &[(B, 0.0), (0.0, B), (B3, B3), (0.0, 0.0), (B3, 0.0), (0.0, B3)],
        // L R C, bass, behind, beside L R
        7 => &[(C, 0.0), (0.0, C), (C3, C3), (0.0, 0.0), (C3, C3), (C3, 0.0), (0.0, C3)],
        // L R C, bass, behind L R, beside L R
        8 => &[(C, 0.0), (0.0, C), (C3, C3), (0.0, 0.0), (C3, 0.0), (0.0, C3), (C3, 0.0), (0.0, C3)],
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_are_spread_averaged_or_kept() {
        let mut out = Vec::new();
        map_channels(&[0.5, -0.5], 1, 2, &mut out);
        assert_eq!(out, [0.5, 0.5, -0.5, -0.5]);
        out.clear();
        map_channels(&[0.2, 0.4, 0.6, 0.8], 2, 1, &mut out);
        assert!((out[0] - 0.3).abs() < 1e-6 && (out[1] - 0.7).abs() < 1e-6);
        out.clear();
        map_channels(&[0.1, 0.2, 0.3], 3, 4, &mut out);
        assert_eq!(out, [0.1, 0.2, 0.3, 0.0]);
    }

    /// A voice in the centre is heard on both sides, what is behind on its own, and nothing is cut off.
    #[test]
    fn surround_becomes_stereo_with_every_channel_in_it() {
        for from in 3..=8 {
            let mut out = Vec::new();
            map_channels(&vec![1.0; from], from, 2, &mut out);
            assert!(out.iter().all(|s| (s - 1.0).abs() < 1e-3), "{from} channels at full scale: {out:?}");
        }
        let mut out = Vec::new();
        map_channels(&[0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0], 6, 2, &mut out);
        assert!((out[0] - out[1]).abs() < 1e-6 && out[0] > 0.25, "the centre, without the bass channel: {out:?}");
        assert!(out[2] > 0.25 && out[3] == 0.0, "behind on the left: {out:?}");
    }

    /// 44.1 kHz → 48 kHz in uneven blocks: the exact scaled length, and still a clean sine.
    #[test]
    fn resampling_keeps_the_length_and_the_signal() {
        let (from, to) = (Spec { rate: 44_100, channels: 1 }, Spec { rate: 48_000, channels: 2 });
        let mut c = Conformer::new(from, to).unwrap();
        let input: Vec<f32> = (0..44_100 * 2)
            .map(|n| {
                let t = float(n) / 44_100.0;
                0.5 * (2.0 * std::f32::consts::PI * 440.0 * t).sin()
            })
            .collect();
        let mut out = Vec::new();
        for block in input.chunks(1_000) {
            out.extend_from_slice(c.push(block).unwrap());
        }
        out.extend_from_slice(c.finish().unwrap());
        assert_eq!(out.len() / 2, 96_000, "ceil(88200 × 48000 / 44100)");
        // Away from the very ends (filter edges), the output is the same sine at 48 kHz.
        let worst = out
            .as_chunks::<2>()
            .0
            .iter()
            .enumerate()
            .skip(2_000)
            .take(90_000)
            .map(|(n, f)| {
                let t = float(n) / 48_000.0;
                (f[0] - 0.5 * (2.0 * std::f32::consts::PI * 440.0 * t).sin()).abs()
            })
            .fold(0.0, f32::max);
        assert!(worst < 0.01, "resampled sine off by {worst}");
    }

    /// Two halves of one sine through one resampler, cut where no chunk ends: the sine, also at the seam.
    #[test]
    fn a_joined_seam_is_not_heard() {
        let (from, to) = (Spec { rate: 44_100, channels: 1 }, Spec { rate: 48_000, channels: 1 });
        let sine = |n: usize, rate: f32| 0.5 * (2.0 * std::f32::consts::PI * 440.0 * float(n) / rate).sin();
        let input: Vec<f32> = (0..44_100).map(|n| sine(n, 44_100.0)).collect();
        let (a, b) = input.split_at(20_011);
        let mut c = Conformer::new(from, to).unwrap();
        assert!(c.goes_on_as(&Conformer::new(from, to).unwrap()));
        assert!(!c.goes_on_as(&Conformer::new(to, to).unwrap()));
        let mut out = c.push(a).unwrap().to_vec();
        let (last, first) = c.join(&b[..JOIN_FRAMES]).unwrap();
        out.extend(last);
        assert_eq!(out.len(), 21_781, "ceil(20011 × 48000 / 44100): the first keeps its length");
        out.extend(first);
        out.extend_from_slice(c.push(&b[JOIN_FRAMES..]).unwrap());
        out.extend_from_slice(c.finish().unwrap());
        assert_eq!(out.len(), 48_000, "both together, too");
        let heard = out.iter().enumerate().skip(2_000).take(44_000);
        let worst = heard.map(|(n, s)| (s - sine(n, 48_000.0)).abs()).fold(0.0, f32::max);
        assert!(worst < 0.01, "off by {worst}");
    }

    #[test]
    fn same_rate_passes_through() {
        let s = Spec { rate: 48_000, channels: 2 };
        let mut c = Conformer::new(s, s).unwrap();
        assert_eq!(c.push(&[0.1, 0.2]).unwrap(), &[0.1, 0.2]);
        assert_eq!(c.finish().unwrap(), &[] as &[f32]);
    }
}
