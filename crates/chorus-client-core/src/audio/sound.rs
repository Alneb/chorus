//! What happens to the samples between the decoder and the output (CLIENT-CORE.md §Sound):
//! ReplayGain (G-010), crossfade (G-114) and the equaliser (G-125). The decode thread applies
//! them, so a change is heard once the ring has played out (half a second).
//!
//! [`Sound`] is the handle a UI keeps: it sets [`SoundSettings`] and reads the [`Tap`] the
//! visualiser draws from.

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use chorus_domain::id::ReleaseUid;
use chorus_domain::loudness::Loudness;
use chorus_domain::num::{float, narrow};
use chorus_domain::time::Speed;
use serde::{Deserialize, Serialize};

/// The equaliser's band centres, Hz (ISO octaves).
pub const BANDS: [f32; 10] = [31.0, 62.0, 125.0, 250.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0, 16_000.0];
/// The most a band moves either way, dB.
pub const BAND_RANGE: i8 = 12;
/// Crossfades a settings row steps through, in seconds (0: off).
pub const CROSSFADES: [u8; 7] = [0, 2, 4, 6, 8, 10, 12];

/// Which loudness ReplayGain evens out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReplayGain {
    #[default]
    Off,
    /// Every song equally loud.
    Track,
    /// Every album equally loud, the songs on it as they were mastered.
    Album,
}

impl ReplayGain {
    pub const ALL: [Self; 3] = [Self::Off, Self::Track, Self::Album];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Track => "every song equally loud",
            Self::Album => "every album equally loud",
        }
    }
}

/// How this device sounds; a client keeps it in its own preferences.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SoundSettings {
    pub replaygain: ReplayGain,
    /// Added to every ReplayGain, dB.
    pub preamp_db: i8,
    /// Seconds the end of a song overlaps the next (0: off). Songs that follow each other on
    /// their album always join without a gap instead.
    pub crossfade_s: u8,
    /// Each band's gain in dB ([`BANDS`]); all zero is off.
    pub equaliser: [i8; 10],
    pub speed: Speed,
}

impl SoundSettings {
    /// The amplitude factor for a track.
    fn gain(&self, sound: &TrackSound) -> f32 {
        let level = match (self.replaygain, sound.loudness) {
            (ReplayGain::Off, _) | (_, None) => return 1.0,
            (ReplayGain::Track, Some(l)) => l.track,
            (ReplayGain::Album, Some(l)) => l.album.unwrap_or(l.track),
        };
        db(level.gain_db(f32::from(self.preamp_db)))
    }
}

/// The equaliser's ready-made curves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    Off,
    Bass,
    Treble,
    Vocal,
    Loudness,
    Headphones,
}

impl Preset {
    pub const ALL: [Self; 6] = [Self::Off, Self::Bass, Self::Treble, Self::Vocal, Self::Loudness, Self::Headphones];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Bass => "more bass",
            Self::Treble => "more treble",
            Self::Vocal => "voices forward",
            Self::Loudness => "quiet listening",
            Self::Headphones => "bright headphones, tamed",
        }
    }

    pub const fn bands(self) -> [i8; 10] {
        match self {
            Self::Off => [0; 10],
            Self::Bass => [6, 5, 4, 2, 0, 0, 0, 0, 0, 0],
            Self::Treble => [0, 0, 0, 0, 0, 1, 2, 4, 5, 6],
            Self::Vocal => [-3, -2, -1, 1, 3, 4, 3, 1, 0, -1],
            Self::Loudness => [6, 5, 2, 0, -1, 0, 1, 2, 4, 5],
            Self::Headphones => [2, 2, 1, 0, 0, 0, -1, -3, -4, -2],
        }
    }

    /// The preset these bands are, if one.
    pub fn of(bands: [i8; 10]) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.bands() == bands)
    }
}

/// The next (or previous) preset; from a hand-made curve, the first (or last).
pub fn step_preset(bands: [i8; 10], forward: bool) -> [i8; 10] {
    let n = Preset::ALL.len();
    let next = match (Preset::of(bands).and_then(|p| Preset::ALL.iter().position(|x| *x == p)), forward) {
        (Some(i), true) => (i + 1) % n,
        (Some(i), false) => (i + n - 1) % n,
        (None, true) => 0,
        (None, false) => n - 1,
    };
    Preset::ALL[next].bands()
}

pub fn equaliser_label(bands: [i8; 10]) -> String {
    Preset::of(bands)
        .map_or_else(|| bands.iter().map(|b| format!("{b:+}")).collect::<Vec<_>>().join(" "), |p| p.label().to_owned())
}

/// The next (or previous) crossfade length.
pub fn step_crossfade(seconds: u8, forward: bool) -> u8 {
    let n = CROSSFADES.len();
    let i = CROSSFADES.iter().position(|s| *s >= seconds).unwrap_or(0);
    CROSSFADES[if forward { (i + 1) % n } else { (i + n - 1) % n }]
}

/// What the sound chain must know about a load, given before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TrackSound {
    pub loudness: Option<Loudness>,
    /// Where it is on its album.
    pub place: Option<Place>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub album: ReleaseUid,
    pub disc: Option<u32>,
    pub number: u32,
}

impl TrackSound {
    /// `next` follows this one on their album: they join without a gap, never a crossfade.
    fn leads_into(&self, next: &Self) -> bool {
        matches!((self.place, next.place), (Some(a), Some(b))
            if a.album == b.album && a.disc == b.disc && a.number + 1 == b.number)
    }
}

fn db(v: f32) -> f32 {
    10f32.powf(v / 20.0)
}

/// The shared handle (see the module docs).
#[derive(Debug, Clone, Default)]
pub struct Sound(Arc<Inner>);

#[derive(Debug, Default)]
struct Inner {
    settings: Mutex<SoundSettings>,
    version: AtomicU64,
    tap: Tap,
}

impl Sound {
    pub fn set(&self, settings: SoundSettings) {
        *self.0.settings.lock().unwrap_or_else(PoisonError::into_inner) = settings;
        self.0.version.fetch_add(1, Ordering::Release);
    }

    pub fn settings(&self) -> SoundSettings {
        *self.0.settings.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn tap(&self) -> &Tap {
        &self.0.tap
    }
}

/// Samples the tap keeps: enough for one spectrum.
pub const TAP: usize = 2_048;

/// The last samples heard, mixed to mono before the volume. The output callback writes them
/// without a lock; a reader may see a few newer ones, which a picture never shows.
#[derive(Debug)]
pub struct Tap {
    samples: Box<[AtomicU32]>,
    at: AtomicUsize,
    rate: AtomicU32,
}

impl Default for Tap {
    fn default() -> Self {
        Self {
            samples: (0..TAP).map(|_| AtomicU32::new(0)).collect(),
            at: AtomicUsize::new(0),
            rate: AtomicU32::new(48_000),
        }
    }
}

impl Tap {
    pub(super) fn set_rate(&self, rate: u32) {
        self.rate.store(rate, Ordering::Relaxed);
    }

    pub fn rate(&self) -> u32 {
        self.rate.load(Ordering::Relaxed)
    }

    /// Whole frames of `channels` samples each.
    pub(super) fn push(&self, samples: &[f32], channels: usize) {
        let mut at = self.at.load(Ordering::Relaxed);
        let share = 1.0 / float(channels.max(1));
        for frame in samples.chunks_exact(channels.max(1)) {
            let mono = frame.iter().sum::<f32>() * share;
            self.samples[at % TAP].store(mono.to_bits(), Ordering::Relaxed);
            at = at.wrapping_add(1);
        }
        self.at.store(at, Ordering::Release);
    }

    /// The last [`TAP`] samples, oldest first.
    pub fn read(&self) -> Vec<f32> {
        let at = self.at.load(Ordering::Acquire);
        (0..TAP).map(|i| f32::from_bits(self.samples[(at + i) % TAP].load(Ordering::Relaxed))).collect()
    }
}

/// One peaking filter per band and channel (the RBJ audio EQ cookbook's biquad).
#[derive(Debug, Clone, Copy, Default)]
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
}

impl Biquad {
    fn peaking(centre: f32, rate: f32, gain_db: f32) -> Self {
        // One octave wide.
        const Q: f32 = std::f32::consts::SQRT_2;
        let a = 10f32.powf(gain_db / 40.0);
        let w = 2.0 * std::f32::consts::PI * centre / rate;
        let alpha = w.sin() / (2.0 * Q);
        let a0 = 1.0 + alpha / a;
        Self {
            b: [(1.0 + alpha * a) / a0, -2.0 * w.cos() / a0, (1.0 - alpha * a) / a0],
            a: [-2.0 * w.cos() / a0, (1.0 - alpha / a) / a0],
        }
    }
}

#[derive(Debug, Default)]
struct Equaliser {
    filters: Vec<Biquad>,
    /// Two delays per filter and channel.
    state: Vec<[f32; 2]>,
    /// Turned down by the largest boost, so a boosted band can't clip.
    preamp: f32,
}

impl Equaliser {
    fn tune(&mut self, bands: [i8; 10], rate: u32, channels: usize) {
        let rate = narrow(f64::from(rate));
        self.filters = BANDS
            .iter()
            .zip(bands)
            // A band at or over half the output's rate can't be filtered.
            .filter(|(centre, gain)| *gain != 0 && **centre < rate * 0.45)
            .map(|(centre, gain)| Biquad::peaking(*centre, rate, f32::from(gain.clamp(-BAND_RANGE, BAND_RANGE))))
            .collect();
        self.state = vec![[0.0; 2]; self.filters.len() * channels];
        self.preamp = db(-f32::from(bands.into_iter().max().unwrap_or(0).max(0)));
    }

    fn run(&mut self, samples: &mut [f32], channels: usize) {
        if self.filters.is_empty() {
            return;
        }
        for frame in samples.chunks_exact_mut(channels) {
            for (ch, s) in frame.iter_mut().enumerate() {
                let mut x = *s * self.preamp;
                for (i, f) in self.filters.iter().enumerate() {
                    let z = &mut self.state[i * channels + ch];
                    let y = f.b[0] * x + z[0];
                    z[0] = f.b[1] * x - f.a[0] * y + z[1];
                    z[1] = f.b[2] * x - f.a[1] * y;
                    x = y;
                }
                *s = x;
            }
        }
    }
}

/// The end of a track being mixed into the next one's start.
#[derive(Debug)]
struct Mix {
    tail: Vec<f32>,
    /// Samples mixed so far.
    at: usize,
}

/// The decode thread's side: every decoded block goes through [`Self::block`].
///
/// With a crossfade the last seconds decoded are held back ([`Self::held`]), because only the
/// track's end says they were the last. Then either they are mixed with the next track
/// ([`Self::start_mix`]) or they are let go unchanged ([`Self::release`]).
#[derive(Debug)]
pub(super) struct Chain {
    sound: Sound,
    seen: u64,
    settings: SoundSettings,
    rate: u32,
    channels: usize,
    equaliser: Equaliser,
    held: Vec<f32>,
    mix: Option<Mix>,
}

impl Chain {
    pub fn new(sound: Sound, rate: u32, channels: usize) -> Self {
        sound.tap().set_rate(rate);
        let settings = SoundSettings::default();
        // `seen` differs from the handle's version, so the first block reads the settings.
        let mut c = Self {
            seen: u64::MAX,
            sound,
            settings,
            rate,
            channels: channels.max(1),
            equaliser: Equaliser::default(),
            held: Vec::new(),
            mix: None,
        };
        c.refresh();
        c
    }

    fn refresh(&mut self) {
        let version = self.sound.0.version.load(Ordering::Acquire);
        if version == self.seen {
            return;
        }
        self.seen = version;
        let now = self.sound.settings();
        if now.equaliser != self.settings.equaliser {
            self.equaliser.tune(now.equaliser, self.rate, self.channels);
        }
        self.settings = now;
    }

    pub fn speed(&self) -> Speed {
        self.sound.settings().speed
    }

    /// Samples to hold back for a crossfade.
    fn hold(&self) -> usize {
        usize::from(self.settings.crossfade_s) * self.rate as usize * self.channels
    }

    /// Forget everything held (a seek, a stop, another track).
    pub fn clear(&mut self) {
        self.held.clear();
        self.mix = None;
    }

    /// A decoded block of the track `of`; answers what may play now.
    pub fn block(&mut self, mut samples: Vec<f32>, of: &TrackSound) -> Vec<f32> {
        self.refresh();
        let gain = self.settings.gain(of);
        if (gain - 1.0).abs() > f32::EPSILON {
            for s in &mut samples {
                *s *= gain;
            }
        }
        let mixed = self.mix_into(&mut samples);
        let hold = self.hold();
        let mut out = if hold == 0 && self.held.is_empty() {
            samples
        } else {
            let mut out: Vec<f32> = samples.drain(..mixed).collect();
            self.held.append(&mut samples);
            let ready = self.held.len().saturating_sub(hold);
            out.extend(self.held.drain(..ready));
            out
        };
        self.finish(&mut out);
        out
    }

    /// The track ended and `next` follows: whether its held end is now being mixed into it (the
    /// next blocks are `next`'s), or must be [`Self::release`]d first.
    pub fn start_mix(&mut self, ended: &TrackSound, next: &TrackSound) -> bool {
        // Under a second there is nothing worth fading (a jingle, a track of silence).
        if self.hold() == 0 || ended.leads_into(next) || self.held.len() < self.rate as usize * self.channels {
            return false;
        }
        self.mix = Some(Mix { tail: std::mem::take(&mut self.held), at: 0 });
        true
    }

    /// The track ended: what was held back plays as it is (and the rest of a mix it was too
    /// short to cover).
    pub fn release(&mut self) -> Vec<f32> {
        let mut out = std::mem::take(&mut self.held);
        if let Some(Mix { mut tail, at }) = self.mix.take() {
            let len = tail.len();
            for (i, s) in tail.iter_mut().enumerate().skip(at) {
                *s *= fade(i / self.channels, len / self.channels).0;
            }
            // The short track itself is in `out` (held) or already played.
            let rest = &tail[at..];
            if out.len() < rest.len() {
                out.resize(rest.len(), 0.0);
            }
            out.iter_mut().zip(rest).for_each(|(o, t)| *o += t);
        }
        self.finish(&mut out);
        out
    }

    /// Mix the ended track's tail into the start of `samples`; answers how many were mixed.
    fn mix_into(&mut self, samples: &mut [f32]) -> usize {
        let Some(mix) = self.mix.as_mut() else { return 0 };
        let n = samples.len().min(mix.tail.len() - mix.at);
        let frames = mix.tail.len() / self.channels;
        for (i, s) in samples[..n].iter_mut().enumerate() {
            let (out, into) = fade((mix.at + i) / self.channels, frames);
            *s = *s * into + mix.tail[mix.at + i] * out;
        }
        mix.at += n;
        if mix.at == mix.tail.len() {
            self.mix = None;
        }
        n
    }

    fn finish(&mut self, out: &mut [f32]) {
        self.equaliser.run(out, self.channels);
        // Two loud songs at once, or a boost over a hot master, can pass full scale.
        for s in out.iter_mut() {
            *s = s.clamp(-1.0, 1.0);
        }
    }
}

/// The equal-power fade at `frame` of `frames`: (the ending track's factor, the new one's).
fn fade(frame: usize, frames: usize) -> (f32, f32) {
    let x = float(frame) / float(frames.max(1)) * std::f32::consts::FRAC_PI_2;
    (x.cos(), x.sin())
}

#[cfg(test)]
mod tests {
    use chorus_domain::loudness::Level;

    use super::*;

    const RATE: u32 = 1_000;

    fn chain(s: SoundSettings) -> Chain {
        let sound = Sound::default();
        sound.set(s);
        Chain::new(sound, RATE, 1)
    }

    fn place(number: u32) -> TrackSound {
        let album = ReleaseUid::from_u128(1);
        TrackSound { loudness: None, place: Some(Place { album, disc: Some(1), number }) }
    }

    #[test]
    fn untouched_settings_change_nothing() {
        let mut c = chain(SoundSettings::default());
        let block = vec![0.1, -0.5, 0.9];
        assert_eq!(c.block(block.clone(), &TrackSound::default()), block);
        assert_eq!(c.release(), [0f32; 0]);
    }

    #[test]
    fn replaygain_scales_by_the_chosen_level() {
        let level = |lufs_x100| Level { lufs_x100, peak_x100: -2_000 };
        let sound =
            TrackSound { loudness: Some(Loudness { track: level(-2_400), album: Some(level(-1_200)) }), place: None };
        let play = |replaygain| chain(SoundSettings { replaygain, ..Default::default() }).block(vec![0.1], &sound)[0];
        assert!((play(ReplayGain::Track) - 0.1 * db(6.0)).abs() < 1e-5);
        assert!((play(ReplayGain::Album) - 0.1 * db(-6.0)).abs() < 1e-5);
        assert!((play(ReplayGain::Off) - 0.1).abs() < 1e-9);
    }

    #[test]
    fn a_crossfade_overlaps_the_end_and_the_start_and_loses_nothing() {
        let mut c = chain(SoundSettings { crossfade_s: 2, ..Default::default() });
        let (a, b) = (place(1), place(5));
        let first = c.block(vec![0.5; 5_000], &a);
        assert_eq!(first.len(), 3_000, "the last two seconds wait");
        assert!(c.start_mix(&a, &b));
        let second = c.block(vec![0.5; 5_000], &b);
        assert_eq!(second.len(), 2_000 + 1_000, "the mix plays; b's own end waits");
        // Equal power: the middle of the fade is louder than either alone, never silent.
        assert!((second[1_000] - 0.5 * std::f32::consts::SQRT_2).abs() < 0.01, "{}", second[1_000]);
        assert!((second[0] - 0.5).abs() < 0.01 && (second[2_500] - 0.5).abs() < 1e-6);
        assert_eq!(c.release().len(), 2_000);
    }

    #[test]
    fn songs_that_follow_on_their_album_are_never_crossfaded() {
        let mut c = chain(SoundSettings { crossfade_s: 2, ..Default::default() });
        let _ = c.block(vec![0.5; 5_000], &place(1));
        assert!(!c.start_mix(&place(1), &place(2)));
        assert_eq!(c.release(), vec![0.5; 2_000], "unchanged: the join is gapless");
    }

    #[test]
    fn a_next_track_shorter_than_the_fade_still_lets_the_old_one_end() {
        let mut c = chain(SoundSettings { crossfade_s: 2, ..Default::default() });
        let _ = c.block(vec![0.5; 3_000], &place(1));
        assert!(c.start_mix(&place(1), &place(7)));
        assert_eq!(c.block(vec![0.5; 500], &place(7)).len(), 500);
        let rest = c.release();
        assert_eq!(rest.len(), 1_500);
        assert!(rest[1_499].abs() < 0.01, "faded out");
    }

    #[test]
    fn a_boosted_band_rises_and_another_does_not() {
        let tone = |hz: f32| -> Vec<f32> {
            (0..48_000).map(|i| 0.2 * (2.0 * std::f32::consts::PI * hz * float(i) / 48_000.0).sin()).collect()
        };
        let peak = |s: &[f32]| s[24_000..].iter().fold(0f32, |m, v| m.max(v.abs()));
        let mut bands = [0; 10];
        bands[5] = 6;
        let sound = Sound::default();
        sound.set(SoundSettings { equaliser: bands, ..Default::default() });
        let boosted = peak(&Chain::new(sound.clone(), 48_000, 1).block(tone(1_000.0), &TrackSound::default()));
        let other = peak(&Chain::new(sound, 48_000, 1).block(tone(60.0), &TrackSound::default()));
        // The preamp takes the boost back: 1 kHz stays at 0.2, the rest drops by 6 dB.
        assert!((boosted - 0.2).abs() < 0.01, "{boosted}");
        assert!((other - 0.2 * db(-6.0)).abs() < 0.01, "{other}");
    }

    #[test]
    fn settings_step_and_name_themselves() {
        assert_eq!(step_crossfade(0, true), 2);
        assert_eq!(step_crossfade(0, false), 12);
        assert_eq!(equaliser_label([0; 10]), "off");
        assert_eq!(Preset::of(step_preset([0; 10], true)), Some(Preset::Bass));
        assert_eq!(step_preset([1; 10], true), [0; 10], "from a hand-made curve: the first preset");
    }

    #[test]
    fn the_tap_keeps_the_newest_samples_in_order() {
        let t = Tap::default();
        let ramp: Vec<f32> = (0..TAP + 10).flat_map(|i| [float(i); 2]).collect();
        t.push(&ramp, 2);
        let got = t.read();
        assert!((got[0] - 10.0).abs() < f32::EPSILON && (got[TAP - 1] - 2_057.0).abs() < f32::EPSILON);
    }
}
