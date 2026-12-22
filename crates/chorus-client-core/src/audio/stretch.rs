//! Faster or slower at the same pitch (WSOLA): the sound is cut in pieces, laid closer together or further
//! apart, each moved a little to where it fits the one before best, and joined by a short fade.

use chorus_domain::time::Speed;

/// One piece, in ms: long enough for a bass note's wave, short enough to keep a drum in its place.
const PIECE_MS: u32 = 60;
/// Two pieces fade into each other over this long.
const JOIN_MS: u32 = 12;
/// How far a piece may move to fit.
const REACH_MS: u32 = 16;
/// Places tried first are this many frames apart; then every one around the best.
const COARSE: usize = 4;

#[derive(Debug)]
pub(super) struct Stretch {
    speed: Speed,
    channels: usize,
    /// In frames.
    piece: usize,
    join: usize,
    reach: usize,
    /// Not laid down yet (interleaved).
    input: Vec<f32>,
    /// The last piece's end, to fade into the next one.
    end: Vec<f32>,
    /// Hundredths of a frame the pieces are behind where they should be.
    behind: usize,
}

impl Stretch {
    pub fn new(rate: u32, channels: usize) -> Self {
        let frames = |ms: u32| (rate as usize * ms as usize / 1_000).max(1);
        Self {
            speed: Speed::default(),
            channels: channels.max(1),
            piece: frames(PIECE_MS),
            join: frames(JOIN_MS),
            reach: frames(REACH_MS),
            input: Vec::new(),
            end: Vec::new(),
            behind: 0,
        }
    }

    pub const fn speed(&self) -> Speed {
        self.speed
    }

    /// Call [`Self::finish`] first: what is held belongs to the speed before.
    pub fn set_speed(&mut self, speed: Speed) {
        self.speed = speed;
    }

    /// Forget what is held (a seek, a stop).
    pub fn clear(&mut self) {
        self.input.clear();
        self.end.clear();
        self.behind = 0;
    }

    /// What can be laid down now, `samples` being next.
    pub fn block(&mut self, samples: Vec<f32>) -> Vec<f32> {
        if self.speed == Speed::default() {
            return samples;
        }
        self.input.extend(samples);
        let ch = self.channels;
        // One piece is laid every `step` frames and taken every `step` × speed.
        let step = self.piece - self.join;
        let (mut out, mut from) = (Vec::new(), 0);
        loop {
            let take = step * usize::from(self.speed.percent()) + self.behind;
            let ahead = take / 100;
            if self.input.len() / ch < from + ahead.max(self.piece + self.reach) {
                break;
            }
            let at = from + self.fits(&self.input[from * ch..]);
            self.lay(at, &mut out);
            self.end = self.input[(at + step) * ch..(at + self.piece) * ch].to_vec();
            from += ahead;
            self.behind = take % 100;
        }
        self.input.drain(..from * ch);
        out
    }

    /// The rest, as it is: the track ended, or the speed changes.
    pub fn finish(&mut self) -> Vec<f32> {
        let mut out = std::mem::take(&mut self.input);
        fade_in(&mut out, &self.end, self.channels);
        self.clear();
        out
    }

    /// Append the piece at frame `at`, but for its end.
    fn lay(&self, at: usize, out: &mut Vec<f32>) {
        let from = out.len();
        out.extend_from_slice(&self.input[at * self.channels..(at + self.piece - self.join) * self.channels]);
        fade_in(&mut out[from..], &self.end, self.channels);
    }

    /// The frame of `input`, within reach, where a piece goes on from the last one's end best.
    fn fits(&self, input: &[f32]) -> usize {
        if self.end.is_empty() {
            return 0;
        }
        let best = |places: &mut dyn Iterator<Item = usize>| {
            let mut best = (0, f32::MIN);
            for at in places {
                let likeness = alike(&input[at * self.channels..], &self.end);
                if likeness > best.1 {
                    best = (at, likeness);
                }
            }
            best.0
        };
        let near = best(&mut (0..=self.reach).step_by(COARSE));
        best(&mut (near.saturating_sub(COARSE)..=(near + COARSE).min(self.reach)))
    }
}

/// How alike the waves are, whatever their loudness: −1 to 1.
fn alike(a: &[f32], b: &[f32]) -> f32 {
    let (mut both, mut strength) = (0.0f32, 1e-9f32);
    for (x, y) in a.iter().zip(b) {
        both += x * y;
        strength += x * x;
    }
    both / strength.sqrt()
}

/// `end` goes out over the start of `samples` while they come in.
fn fade_in(samples: &mut [f32], end: &[f32], channels: usize) {
    let frames = end.len() / channels;
    for (i, (s, e)) in samples.iter_mut().zip(end).enumerate() {
        #[expect(clippy::cast_precision_loss, reason = "a few hundred frames")]
        let into = (i / channels) as f32 / frames as f32;
        *s = *s * into + e * (1.0 - into);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 8_000;

    /// A 200 Hz tone, the right channel half as loud.
    fn tone(frames: usize) -> Vec<f32> {
        #[expect(clippy::cast_precision_loss, reason = "a short tone")]
        let wave = |i: usize| (i as f32 * 200.0 * std::f32::consts::TAU / RATE as f32).sin();
        (0..frames).flat_map(|i| [wave(i), wave(i) * 0.5]).collect()
    }

    fn at(percent: u16, frames: usize) -> Vec<f32> {
        let mut s = Stretch::new(RATE, 2);
        s.set_speed(Speed::of_percent(percent));
        let mut out = Vec::new();
        for block in tone(frames).chunks(998) {
            out.extend(s.block(block.to_vec()));
        }
        out.extend(s.finish());
        out
    }

    /// Times the left channel's wave goes up through zero.
    fn waves(samples: &[f32]) -> usize {
        samples.chunks(2).zip(samples.chunks(2).skip(1)).filter(|(a, b)| a[0] < 0.0 && b[0] >= 0.0).count()
    }

    #[test]
    fn as_recorded_nothing_is_touched() {
        assert_eq!(at(100, 4_000), tone(4_000));
    }

    #[test]
    fn it_takes_less_or_more_time_at_the_same_pitch() {
        for percent in [50, 75, 125, 150, 200] {
            let out = at(percent, 40_000);
            let frames = out.len() / 2;
            let wanted = 40_000 * 100 / usize::from(percent);
            assert!(frames.abs_diff(wanted) < 1_000, "{percent} %: {frames} frames, not {wanted}");
            let (heard, tone) = (waves(&out), frames * 200 / RATE as usize);
            assert!(heard.abs_diff(tone) <= 3, "{percent} %: {heard} waves, not {tone}");
            assert!(out.chunks(2).all(|f| (f[0] * 0.5 - f[1]).abs() < 1e-4), "the channels stay together");
        }
    }

    #[test]
    fn the_joins_dont_click() {
        let steepest =
            |s: &[f32]| s.chunks(2).zip(s.chunks(2).skip(1)).map(|(a, b)| (a[0] - b[0]).abs()).fold(0.0, f32::max);
        assert!(steepest(&at(150, 40_000)) < steepest(&tone(4_000)) * 1.5);
    }
}
