//! How loud a song is along its length, as a position bar draws it [G-344].

use crate::num::whole;

/// Levels in one waveform, each 0–100.
pub const LEVELS: usize = 200;
/// Quieter than this at its loudest (of 32,768) is silence.
const SILENCE: f64 = 1.0;

/// [`LEVELS`] steps over a song of `all` loudness readings, relative to the loudest one there is. What wasn't heard
/// yet of it is 0. Silence is empty: nothing to draw.
pub fn levels(heard: &[f64], all: usize) -> Vec<u8> {
    let all = all.max(heard.len());
    let steps = (0..LEVELS).map(|i| {
        let from = i * all / LEVELS;
        let to = ((i + 1) * all).div_ceil(LEVELS).max(from + 1);
        let part = heard.get(from..to.min(heard.len())).unwrap_or_default();
        part.iter().fold(0.0, |a: f64, v| a.max(*v))
    });
    let steps: Vec<f64> = steps.collect();
    let top = steps.iter().fold(0.0, |a: f64, v| a.max(*v));
    if top < SILENCE {
        return Vec::new();
    }
    steps.iter().map(|v| u8::try_from(whole(v / top * 100.0)).unwrap_or(100)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_a_song_fills_half_the_bar() {
        let l = levels(&[50.0; 100], 200);
        assert_eq!((l.len(), l[0], l[99], l[100], l[199]), (LEVELS, 100, 100, 0, 0));
        assert_eq!(levels(&[50.0; 7], 0), [100; LEVELS], "of no known length: what there is");
        assert!(levels(&[], 10).is_empty() && levels(&[0.0; 50], 50).is_empty(), "nothing to draw");
    }
}
