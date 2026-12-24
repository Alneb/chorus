//! `chorusd shuffle-metrics` (G-156): SHUFFLE.md §Measured's table over a real database, with
//! the shufflers themselves. Read-only: it reads the user's library and taste (the random mix's
//! candidates: playable, not hidden, not excluded from shuffle) and prints, per algorithm and
//! key, how well the orders keep artists and albums apart.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use anyhow::Context as _;
use chorus_domain::shuffle::metrics::{self, Summary};
use chorus_domain::shuffle::{self, Algorithm, Entry, Seed};
use chorus_store::{MixCandidate, Store, Years};

#[derive(Debug, clap::Args)]
pub struct ShuffleMetricsArgs {
    /// Whose library view and taste to shuffle with.
    #[arg(long)]
    pub user: String,
    /// Orders per algorithm (seeds `seed`, `seed + 1`, …).
    #[arg(long, default_value_t = 100)]
    pub runs: u32,
    #[arg(long, default_value_t = 1)]
    pub seed: u64,
}

/// One algorithm's orders, measured on both keys.
struct Row {
    algorithm: Algorithm,
    artist: Summary,
    album: Summary,
    ms_per_order: f64,
}

pub async fn run(store: &Store, args: &ShuffleMetricsArgs) -> anyhow::Result<()> {
    let user = store.user_by_name(&args.user).await?.with_context(|| format!("no user named {}", args.user))?;
    let candidates = store.mix_candidates(user.id, Years::default(), None).await?;
    anyhow::ensure!(!candidates.is_empty(), "{} has no playable track to shuffle", args.user);
    let entries: Vec<Entry<i64, i64>> = candidates.iter().map(|c| entry(c, Algorithm::Pure)).collect();
    let artists = entries.iter().map(|e| e.artist).collect::<HashSet<_>>().len();
    let albums = entries.iter().map(|e| e.album).collect::<HashSet<_>>().len();
    println!(
        "{} tracks, {artists} main artists, {albums} albums; {} orders per algorithm from seed {}",
        entries.len(),
        args.runs,
        args.seed
    );
    let rows: Vec<Row> = Algorithm::ALL
        .into_iter()
        .map(|a| measure(&candidates.iter().map(|c| entry(c, a)).collect::<Vec<_>>(), a, args))
        .collect();
    println!(
        "{:<12} {:<6} {:>15} {:>11} {:>9} {:>10} {:>9}",
        "algorithm", "key", "adjacent", "run", "gap", "10-windows", "ms/order"
    );
    for r in &rows {
        for (key, s) in [("artist", &r.artist), ("album", &r.album)] {
            println!(
                "{:<12} {key:<6} {:>15} {:>11} {:>9} {:>10} {:>9.2}",
                r.algorithm.name(),
                format!("{:.1} / {}", s.adjacent_mean, s.adjacent_worst),
                format!("{:.2} / {}", s.run_mean, s.run_worst),
                s.gap_ratio.map_or_else(|| "-".to_owned(), |g| format!("{g:.2}")),
                s.repeat_windows.map_or_else(|| "-".to_owned(), |w| format!("{:.1} %", w * 100.0)),
                r.ms_per_order
            );
        }
    }
    println!(
        "adjacent and run: mean / worst; gap: closest repeat ÷ ideal distance (1.0 is perfect); see SHUFFLE.md §Measured"
    );
    Ok(())
}

/// A candidate as the shufflers take it; a track with no credit is its own artist.
fn entry(c: &MixCandidate, algorithm: Algorithm) -> Entry<i64, i64> {
    Entry { id: c.track, artist: c.artist.unwrap_or(-c.track), album: c.album, weight: c.taste.weight_in(algorithm) }
}

fn measure(entries: &[Entry<i64, i64>], algorithm: Algorithm, args: &ShuffleMetricsArgs) -> Row {
    let by_id: HashMap<i64, &Entry<i64, i64>> = entries.iter().map(|e| (e.id, e)).collect();
    let (mut artist, mut album) = (Vec::new(), Vec::new());
    let started = Instant::now();
    let mut shuffling = std::time::Duration::ZERO;
    for run in 0..args.runs {
        let t = Instant::now();
        let order = shuffle::order(entries, None, algorithm, Seed(args.seed.wrapping_add(u64::from(run))), 0, None);
        shuffling += t.elapsed();
        let keys = |f: fn(&Entry<i64, i64>) -> i64| order.ids.iter().map(|id| f(by_id[id])).collect::<Vec<_>>();
        artist.push(metrics::measure(&keys(|e| e.artist)));
        album.push(metrics::measure(&keys(|e| e.album)));
    }
    tracing::debug!(elapsed = ?started.elapsed(), "shuffle-metrics: {}", algorithm.name());
    Row {
        algorithm,
        artist: metrics::summarise(&artist),
        album: metrics::summarise(&album),
        ms_per_order: shuffling.as_secs_f64() * 1000.0 / f64::from(args.runs.max(1)),
    }
}
