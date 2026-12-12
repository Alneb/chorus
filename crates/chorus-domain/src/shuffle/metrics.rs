//! How well an order keeps keys (artists, albums) apart: SHUFFLE.md §Measured's columns, so a
//! real database can be measured with the shufflers themselves (G-156, `chorusd shuffle-metrics`).

use std::collections::HashMap;
use std::hash::Hash;

/// The window §Measured counts repeats in.
pub const WINDOW: usize = 10;

/// One order's measures over one key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    /// Neighbours with the same key.
    pub adjacent: usize,
    /// The longest run of one key (1 when no two neighbours share one; 0 for no entries).
    pub longest_run: usize,
    /// Per key with 2 or more entries, its closest repeat ÷ its ideal distance `n / count`,
    /// averaged; 1.0 is perfect. `None` when no key repeats.
    pub gap_ratio: Option<f64>,
    /// The share of [`WINDOW`]-entry windows holding a repeated key; `None` for shorter orders.
    pub repeat_windows: Option<f64>,
}

/// Measure `keys`, in play order.
pub fn measure<K: Copy + Eq + Hash>(keys: &[K]) -> Metrics {
    let adjacent = keys.windows(2).filter(|w| w[0] == w[1]).count();
    let mut longest_run = usize::from(!keys.is_empty());
    let mut run = 1;
    for w in keys.windows(2) {
        run = if w[0] == w[1] { run + 1 } else { 1 };
        longest_run = longest_run.max(run);
    }
    Metrics { adjacent, longest_run, gap_ratio: gap_ratio(keys), repeat_windows: repeat_windows(keys) }
}

#[expect(clippy::cast_precision_loss, reason = "counts of a play queue (≤ 10,000) are exact in f64")]
fn gap_ratio<K: Copy + Eq + Hash>(keys: &[K]) -> Option<f64> {
    let mut seen: HashMap<K, (usize, usize, usize)> = HashMap::new(); // last index, count, closest
    for (i, k) in keys.iter().enumerate() {
        seen.entry(*k)
            .and_modify(|(last, count, closest)| {
                *closest = (*closest).min(i - *last);
                *last = i;
                *count += 1;
            })
            .or_insert((i, 1, usize::MAX));
    }
    let n = keys.len() as f64;
    let ratios: Vec<f64> =
        seen.values().filter(|(_, c, _)| *c >= 2).map(|(_, c, closest)| *closest as f64 / (n / *c as f64)).collect();
    (!ratios.is_empty()).then(|| ratios.iter().sum::<f64>() / ratios.len() as f64)
}

#[expect(clippy::cast_precision_loss, reason = "window counts are small")]
fn repeat_windows<K: Copy + Eq + Hash>(keys: &[K]) -> Option<f64> {
    if keys.len() < WINDOW {
        return None;
    }
    let mut counts: HashMap<K, usize> = HashMap::new();
    let mut doubled = 0; // keys held twice or more in the window
    let mut with_repeat = 0;
    for (i, k) in keys.iter().enumerate() {
        let c = counts.entry(*k).or_default();
        *c += 1;
        if *c == 2 {
            doubled += 1;
        }
        if i >= WINDOW {
            // Counted when it came in, so it is there.
            if let Some(c) = counts.get_mut(&keys[i - WINDOW]) {
                if *c == 2 {
                    doubled -= 1;
                }
                *c -= 1;
            }
        }
        if i + 1 >= WINDOW && doubled > 0 {
            with_repeat += 1;
        }
    }
    Some(f64::from(with_repeat) / (keys.len() - WINDOW + 1) as f64)
}

/// Many orders' measures: mean and worst of the counts, mean of the ratios.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Summary {
    pub runs: usize,
    pub adjacent_mean: f64,
    pub adjacent_worst: usize,
    pub run_mean: f64,
    pub run_worst: usize,
    pub gap_ratio: Option<f64>,
    pub repeat_windows: Option<f64>,
}

/// Summarise `all` (one entry per order).
#[expect(clippy::cast_precision_loss, reason = "run counts are small")]
pub fn summarise(all: &[Metrics]) -> Summary {
    let n = all.len().max(1) as f64;
    let mean_of = |f: &dyn Fn(&Metrics) -> Option<f64>| {
        let v: Vec<f64> = all.iter().filter_map(f).collect();
        (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
    };
    Summary {
        runs: all.len(),
        adjacent_mean: all.iter().map(|m| m.adjacent as f64).sum::<f64>() / n,
        adjacent_worst: all.iter().map(|m| m.adjacent).max().unwrap_or(0),
        run_mean: all.iter().map(|m| m.longest_run as f64).sum::<f64>() / n,
        run_worst: all.iter().map(|m| m.longest_run).max().unwrap_or(0),
        gap_ratio: mean_of(&|m| m.gap_ratio),
        repeat_windows: mean_of(&|m| m.repeat_windows),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_measures_of_small_orders() {
        let m = measure(&[1, 1, 1, 2, 3, 2]);
        assert_eq!((m.adjacent, m.longest_run), (2, 3));
        // Key 1: closest 1, ideal 6/3 = 2 → 0.5; key 2: closest 2, ideal 6/2 = 3 → 0.667.
        assert!((m.gap_ratio.unwrap() - f64::midpoint(0.5, 2.0 / 3.0)).abs() < 1e-12);
        assert_eq!(m.repeat_windows, None, "shorter than a window");
        assert_eq!(measure::<u8>(&[]), Metrics { adjacent: 0, longest_run: 0, gap_ratio: None, repeat_windows: None });
        assert_eq!(measure(&[7]).longest_run, 1);
    }

    #[test]
    fn windows_count_any_repeat_inside_them() {
        let distinct: Vec<u32> = (0..20).collect();
        assert_eq!(measure(&distinct).repeat_windows, Some(0.0));
        // 0..10 then 0 again: of the 2 windows, the second holds 0 twice.
        let mut keys: Vec<u32> = (0..10).collect();
        keys.push(1);
        assert_eq!(measure(&keys).repeat_windows, Some(0.5));
        let s = summarise(&[measure(&[1, 1, 2]), measure(&[1, 2, 1])]);
        assert_eq!((s.runs, s.adjacent_worst, s.run_worst), (2, 1, 2));
        assert!((s.adjacent_mean - 0.5).abs() < 1e-12);
    }
}
