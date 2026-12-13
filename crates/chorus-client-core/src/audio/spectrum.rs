//! The visualiser's numbers (G-064): the last samples heard ([`super::sound::Tap`]) as bars from
//! low to high frequencies, each 0–1. A UI calls [`Spectrum::bars`] once per redraw and draws.

use std::sync::Arc;

use chorus_domain::num::{float, index, narrow};
use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};

use super::sound::{TAP, Tap};

const LOW_HZ: f32 = 40.0;
const HIGH_HZ: f32 = 16_000.0;
/// The quietest level drawn: full bars are 0 dB, empty ones this.
const FLOOR_DB: f32 = -65.0;
/// What a falling bar keeps of its height per redraw (a rise shows at once).
const FALL: f32 = 0.8;

pub struct Spectrum {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    bars: Vec<f32>,
}

impl std::fmt::Debug for Spectrum {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Spectrum").field("bars", &self.bars.len()).finish_non_exhaustive()
    }
}

impl Default for Spectrum {
    fn default() -> Self {
        // Hann: without a window every tone leaks over the whole picture.
        let window = (0..TAP).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * float(i) / float(TAP)).cos()).collect();
        Self { fft: RealFftPlanner::new().plan_fft_forward(TAP), window, bars: Vec::new() }
    }
}

impl Spectrum {
    /// `count` bars now. `playing` off: the bars fall to nothing.
    pub fn bars(&mut self, tap: &Tap, count: usize, playing: bool) -> &[f32] {
        self.bars.resize(count, 0.0);
        let now = if playing { self.levels(&tap.read(), tap.rate(), count) } else { vec![0.0; count] };
        for (bar, level) in self.bars.iter_mut().zip(now) {
            *bar = level.max(*bar * FALL);
            if *bar < 0.01 {
                *bar = 0.0;
            }
        }
        &self.bars
    }

    /// Whether a bar still shows (a UI keeps redrawing until they have fallen).
    pub fn moving(&self) -> bool {
        self.bars.iter().any(|b| *b > 0.0)
    }

    fn levels(&self, samples: &[f32], rate: u32, count: usize) -> Vec<f32> {
        let mut input: Vec<f32> = samples.iter().zip(&self.window).map(|(s, w)| s * w).collect();
        let mut bins = vec![Complex::default(); TAP / 2 + 1];
        if self.fft.process(&mut input, &mut bins).is_err() {
            return vec![0.0; count];
        }
        // A full-scale sine through a Hann window peaks at TAP/4.
        let scale = 4.0 / float(TAP);
        let hz = narrow(f64::from(rate)) / float(TAP);
        let edge = |i: usize| LOW_HZ * (HIGH_HZ / LOW_HZ).powf(float(i) / float(count));
        (0..count)
            .map(|i| {
                let from = index(f64::from(edge(i) / hz)).min(bins.len() - 1);
                let to = index(f64::from((edge(i + 1) / hz).ceil())).clamp(from + 1, bins.len());
                let peak = bins[from..to].iter().map(|b| b.norm()).fold(0f32, f32::max) * scale;
                // High notes carry less energy: 3 dB per octave of tilt keeps the right side alive.
                let tilt = 3.0 * (edge(i) / 1_000.0).log2();
                let db = 20.0 * peak.max(1e-9).log10() + tilt;
                ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_raises_its_bar_and_silence_lets_it_fall() {
        let tap = Tap::default();
        let tone: Vec<f32> =
            (0..TAP).map(|i| 0.5 * (2.0 * std::f32::consts::PI * 1_000.0 * float(i) / 48_000.0).sin()).collect();
        tap.push(&tone, 1);
        let mut s = Spectrum::default();
        let bars = s.bars(&tap, 24, true).to_vec();
        let top = bars.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i).unwrap();
        // 1 kHz is log(25)/log(400) = 54 % of the way from 40 Hz to 16 kHz.
        assert!((12..=13).contains(&top), "bar {top}: {bars:?}");
        assert!(bars[2] < bars[top] / 2.0, "{bars:?}");
        for _ in 0..40 {
            s.bars(&tap, 24, false);
        }
        assert!(!s.moving());
    }
}
