//! The shufflers (docs/design/SHUFFLE.md; owner, 2026-12-11: several algorithms, pickable) [G-150]:
//! pure functions from a context's entries, a seed and a pass number to an order. No IO, no
//! clock, no global RNG: the same inputs give the same order on every device and forever.
//!
//! - [`Algorithm::Pure`]: a uniform Fisher–Yates permutation.
//! - [`Algorithm::Spread`] ("Balanced", the default): artists, then albums inside an artist, spread
//!   apart (Spotify 2014's dithering as a hierarchy), leaning a little to the user's taste, then the
//!   no-adjacent pass. [`Algorithm::Forgotten`] and [`Algorithm::Unplayed`] are the same with other
//!   weights (owner, 2026-12-24: five shuffles).
//! - [`Algorithm::Weighted`]: Efraimidis–Spirakis's exponential race over taste weights
//!   ([`Weight`]; weight 0 never plays), then the no-adjacent pass (owner: also avoids the same
//!   artist twice in a row).
//!
//! Determinism: the generator is `rand_pcg::Pcg64Mcg`, the bounded draw and the Fisher–Yates loop
//! are ours (rand's may change between releases; a stored seed must mean the same order forever),
//! and every grouping keeps first-appearance order (never a `HashMap`'s iteration order).
//! `seeded_orders_are_reproducible` pins the stream.

pub mod metrics;

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use rand_pcg::Pcg64Mcg;
use rand_pcg::rand_core::{Rng, SeedableRng};

/// Which shuffler. Spread is the default (owner, 2026-12-11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum Algorithm {
    Pure,
    /// Shown as "Balanced"; the word stays, for apps and settings that know it.
    #[default]
    Spread,
    Weighted,
    /// What was heard long ago, the most heard and loved of it first.
    Forgotten,
    /// What was never heard; then, what wasn't for longest.
    Unplayed,
}

impl Algorithm {
    /// In the order a client offers them.
    pub const ALL: [Self; 5] = [Self::Spread, Self::Weighted, Self::Forgotten, Self::Unplayed, Self::Pure];

    /// The word a client shows ("⇄ balanced").
    pub const fn name(self) -> &'static str {
        match self {
            Self::Pure => "random",
            Self::Spread => "balanced",
            Self::Weighted => "favourites",
            Self::Forgotten => "forgotten",
            Self::Unplayed => "never played",
        }
    }
}

/// A shuffle's seed: 64 random bits chosen by the client that turned shuffle on (so a queued
/// offline intent gives the same order when the server replays it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Seed(pub u64);

/// A taste weight: finite and ≥ 0; 0 means "never" (hated, or excluded from shuffle).
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Weight(f64);

/// A weight that is NaN, negative or infinite.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
#[error("a shuffle weight is finite and at least 0, not {0}")]
pub struct BadWeight(pub f64);

impl Weight {
    /// This weight times `by`, for what isn't the song's own.
    #[must_use]
    pub fn times(self, by: f64) -> Self {
        Self((self.0 * by).min(W_MAX))
    }

    pub const NEVER: Self = Self(0.0);
    pub const NEUTRAL: Self = Self(1.0);

    pub fn new(w: f64) -> Result<Self, BadWeight> {
        if w.is_finite() && w >= 0.0 { Ok(Self(w)) } else { Err(BadWeight(w)) }
    }

    pub const fn get(self) -> f64 {
        self.0
    }
}

/// The love multiplier (SHUFFLE.md §Weighted-shuffle inputs): a loved song is about 3× likelier.
pub const W_LOVE: f64 = 3.0;
/// The rating multipliers, 1★ to 5★ (3★ neutral, symmetric on a log scale around it).
pub const W_RATING: [f64; 5] = [0.25, 0.5, 1.0, 1.6, 2.5];
/// The cap, so no single song dominates.
pub const W_MAX: f64 = 10.0;
/// Recency (R): a song heard a moment ago is this much as likely, never impossible.
pub const R_FLOOR: f64 = 0.05;
/// Recency's time constant: R climbs back to 1 over about three of these.
pub const TAU_MS: u64 = 7 * DAY_MS;
/// Play-through (P): the boost per `ln(1 + plays heard to the end)`, and its cap.
/// Each early skip multiplies by this, never below `P_MIN`.
pub const P_SKIP: f64 = 0.95;
pub const P_MIN: f64 = 0.8;
/// A skip before this much was heard is "early" (later is a change of mood, not a verdict).
pub const P_EARLY_MS: u64 = 30_000;
/// Plays older than this no longer count for P.
pub const P_WINDOW_MS: u64 = 90 * DAY_MS;
/// The balanced shuffle leans by the square root of the taste, and never more than this either way.
pub const LEAN_MAX: f64 = 2.0;
/// A listen says half as much of a song after this many days. Measured on twelve dates of one listener's years: of a
/// song they played in the month after and one they didn't, this told which in 90 of 100 pairs. Loves, stars and
/// the plays of 90 days alone told it in 54, hardly better than chance.
pub const FOND_HALF_DAYS: u32 = 120;
/// What [`Taste::fond`] counts one fresh listen as.
pub const FOND_ONE: u32 = 1024;
/// Favourites: what a song that was never heard nor marked weighs. The many unknown songs of a big library must
/// not outweigh the favourites together.
pub const UNKNOWN: f64 = 0.005;
/// Balanced: the same there, where the unknown are welcome.
const UNKNOWN_BALANCED: f64 = 0.5;
/// Mixes and radios: the same for a song heard long ago, and what a heard song has on average (one listener's
/// 8,761 songs).
const UNKNOWN_MIX: f64 = 0.25;
const HEARD_MEAN: f64 = 0.4;
/// Forgotten: nothing heard in the last month is; what wasn't heard for a year is altogether.
pub const FORGOTTEN_FROM_DAYS: f64 = 30.0;
pub const FORGOTTEN_AT_DAYS: f64 = 365.0;
/// How much what a shuffle isn't about weighs: enough to come after all the rest.
const LAST: f64 = 1e-6;
const DAY_MS: u64 = 86_400_000;

/// A song's taste, as the weighted shuffle reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Taste {
    pub loved: bool,
    pub hated: bool,
    /// The song's own rating, 1–5.
    pub stars: Option<u8>,
    /// Its album's, then its main artist's rating (inherited at square-root strength).
    pub album_stars: Option<u8>,
    pub artist_stars: Option<u8>,
    /// Its album or main artist is starred (inherited love, at square-root strength).
    pub starred: bool,
    /// How long ago the user's last counted listen of the song started; `None`: never (R = 1).
    pub heard_ago_ms: Option<u64>,
    /// Its plays skipped before [`P_EARLY_MS`] within [`P_WINDOW_MS`].
    pub skips: u32,
    /// All the user's counted listens of it.
    pub heard: u32,
    /// The same, each fading by half every [`FOND_HALF_DAYS`], in parts of [`FOND_ONE`].
    pub fond: u32,
}

impl Taste {
    /// In a mix or a radio: `L · S · H · R · P`, capped (SHUFFLE.md §Weighted-shuffle inputs). Hated → 0 (never).
    /// `H` puts the songs that were heard in order and is 1 for one that wasn't, as for a heard one on average:
    /// how much of the unknown plays is not this weight's to say.
    pub fn weight(self) -> Weight {
        if self.hated {
            return Weight::NEVER;
        }
        let heard = if self.heard_ago_ms.is_some() { (self.lately() + UNKNOWN_MIX) / HEARD_MEAN } else { 1.0 };
        Weight((self.marks() * heard * self.recency() * self.skipped()).min(W_MAX))
    }

    /// What this song weighs in a shuffle of this kind.
    pub fn weight_in(self, algorithm: Algorithm) -> Weight {
        if self.hated {
            return Weight::NEVER;
        }
        let w = match algorithm {
            Algorithm::Pure => 1.0,
            Algorithm::Spread => self.liking(UNKNOWN_BALANCED).sqrt().clamp(1.0 / LEAN_MAX, LEAN_MAX),
            Algorithm::Weighted => self.liking(UNKNOWN),
            Algorithm::Forgotten => self.forgotten(),
            Algorithm::Unplayed if self.heard_ago_ms.is_none() => self.marks(),
            Algorithm::Unplayed => LAST * self.forgotten(),
        };
        Weight(w.min(W_MAX))
    }

    /// How much it is liked: by what was said of it and how much it was heard of late, `unknown` for neither. Less
    /// just after it was heard, and a little less for early skips.
    fn liking(self, unknown: f64) -> f64 {
        let marked = self.loved || self.starred || self.stars.is_some_and(|s| s > 3);
        let heard = self.lately();
        let known = if marked { heard.max(1.0) } else { heard + unknown };
        self.marks() * known * self.recency() * self.skipped()
    }

    /// Long unheard, once heard often. Never heard isn't forgotten.
    fn forgotten(self) -> f64 {
        let Some(ago) = self.heard_ago_ms else { return LAST };
        #[expect(clippy::cast_precision_loss, reason = "ages in ms fit f64's 53 bits for 285,000 years")]
        let days = ago as f64 / DAY_MS as f64;
        let gone = ((days - FORGOTTEN_FROM_DAYS) / (FORGOTTEN_AT_DAYS - FORGOTTEN_FROM_DAYS)).clamp(LAST, 1.0);
        gone * self.marks() * f64::from(self.heard.max(1)).sqrt()
    }

    /// L · S: what the user said of it.
    fn marks(self) -> f64 {
        let rating = |s: u8| W_RATING[usize::from(s.clamp(1, 5) - 1)];
        let l = if self.loved {
            W_LOVE
        } else if self.starred {
            W_LOVE.sqrt()
        } else {
            1.0
        };
        let s = match (self.stars, self.album_stars, self.artist_stars) {
            (Some(own), _, _) => rating(own),
            (None, Some(album), _) => rating(album).sqrt(),
            (None, None, Some(artist)) => rating(artist).sqrt(),
            (None, None, None) => 1.0,
        };
        l * s
    }

    /// R: `1 − (1 − R_FLOOR) · exp(−age / TAU)`; 1 for a song never heard.
    fn recency(self) -> f64 {
        #[expect(clippy::cast_precision_loss, reason = "ages in ms fit f64's 53 bits for 285,000 years")]
        self.heard_ago_ms.map_or(1.0, |age| 1.0 - (1.0 - R_FLOOR) * (-(age as f64) / TAU_MS as f64).exp())
    }

    /// How much it was heard of late.
    fn lately(self) -> f64 {
        (f64::from(self.fond) / f64::from(FOND_ONE)).ln_1p()
    }

    /// P: a small cost per early skip.
    fn skipped(self) -> f64 {
        P_SKIP.powi(i32::try_from(self.skips).unwrap_or(i32::MAX)).max(P_MIN)
    }
}

/// One entry of the context to shuffle: its id, its artist and album keys (Spread spreads by
/// them; every algorithm's no-adjacent pass and the pass boundary use the artist), and its weight in
/// this algorithm ([`Taste::weight_in`]; chance alone reads none).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Entry<T, K> {
    pub id: T,
    /// The track's first credited (main) artist.
    pub artist: K,
    /// The release group: two editions count as one album.
    pub album: K,
    pub weight: Weight,
}

/// What a shuffle gives back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order<T> {
    pub ids: Vec<T>,
    /// Set when the shuffle couldn't do what was asked; the client shows one line.
    pub fallback: Option<Fallback>,
}

/// Why an order isn't a shuffle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fallback {
    /// Every entry has weight 0 (hated or excluded): the context plays in order, with a notice
    /// (owner, 2026-12-11, Q3).
    AllExcludedInOrder,
}

/// The pass's generator: passes of one seed are split apart by the golden-ratio constant.
fn rng(seed: Seed, cycle: u32) -> Pcg64Mcg {
    Pcg64Mcg::seed_from_u64(seed.0 ^ u64::from(cycle).wrapping_mul(0x9E37_79B9_7F4A_7C15))
}

/// Uniform in `0..n` (`n > 0`): Lemire's multiply-shift with rejection (no modulo bias).
fn bounded(rng: &mut Pcg64Mcg, n: u64) -> u64 {
    debug_assert!(n > 0);
    // The low 64 bits decide rejection; the high 64 bits are the draw.
    let low = |m: u128| u64::try_from(m & u128::from(u64::MAX)).unwrap_or(u64::MAX);
    let mut m = u128::from(rng.next_u64()) * u128::from(n);
    if low(m) < n {
        let t = n.wrapping_neg() % n;
        while low(m) < t {
            m = u128::from(rng.next_u64()) * u128::from(n);
        }
    }
    u64::try_from(m >> 64).unwrap_or(0)
}

fn index(rng: &mut Pcg64Mcg, n: usize) -> usize {
    usize::try_from(bounded(rng, n as u64)).unwrap_or(0)
}

/// Uniform in `[0, 1)` with 52 bits: the draw's top bits as the mantissa of a number in
/// `[1, 2)`, minus 1 (exact, and no integer-to-float cast).
fn unit(rng: &mut Pcg64Mcg) -> f64 {
    f64::from_bits(0x3FF0_0000_0000_0000 | (rng.next_u64() >> 12)) - 1.0
}

/// A count as a float (counts here are far below `u32::MAX`).
fn float(n: usize) -> f64 {
    f64::from(u32::try_from(n).unwrap_or(u32::MAX))
}

/// Fisher–Yates (Durstenfeld), in place.
fn fisher_yates<X>(rng: &mut Pcg64Mcg, xs: &mut [X]) {
    for i in (1..xs.len()).rev() {
        let j = index(rng, i + 1);
        xs.swap(i, j);
    }
}

/// Shuffle `entries` for pass `cycle` (0 for the first). `first`, if any, plays first (an
/// explicit pick beats every rule, weight 0 included). `previous` is the pass before (repeat-all):
/// its last `g` tracks are kept out of this pass's first `g` (the boundary rule).
pub fn order<T, K>(
    entries: &[Entry<T, K>],
    first: Option<T>,
    algorithm: Algorithm,
    seed: Seed,
    cycle: u32,
    previous: Option<&[T]>,
) -> Order<T>
where
    T: Copy + Eq + Hash,
    K: Copy + Eq + Hash,
{
    let mut rng = rng(seed, cycle);
    let first = first.and_then(|f| entries.iter().find(|e| e.id == f).copied());
    let rest: Vec<Entry<T, K>> = entries.iter().filter(|e| Some(e.id) != first.map(|f| f.id)).copied().collect();
    let artist_of: HashMap<T, K> = entries.iter().map(|e| (e.id, e.artist)).collect();
    let prev_artist = previous.and_then(<[T]>::last).and_then(|t| artist_of.get(t).copied());

    let mut fallback = None;
    let nothing = first.is_none() && entries.iter().all(|e| e.weight.get() <= 0.0);
    let mut out: Vec<Entry<T, K>> = match algorithm {
        _ if algorithm != Algorithm::Pure && nothing => {
            fallback = Some(Fallback::AllExcludedInOrder);
            rest
        }
        Algorithm::Pure => {
            let mut v = rest;
            fisher_yates(&mut rng, &mut v);
            v
        }
        Algorithm::Spread | Algorithm::Forgotten | Algorithm::Unplayed => {
            // One artist (an artist page): its albums are what must not repeat back to back.
            let one_artist = entries.windows(2).all(|w| w[0].artist == w[1].artist);
            let key = if one_artist { |e: &Entry<T, K>| e.album } else { |e: &Entry<T, K>| e.artist };
            let spread = lean(spread(&mut rng, rest, 0));
            let lead = first.map(|f| key(&f)).or(if one_artist { None } else { prev_artist });
            no_adjacent(spread, lead, key)
        }
        Algorithm::Weighted => {
            let raced = race(&mut rng, rest);
            let lead = first.map(|f| f.artist).or(prev_artist);
            no_adjacent(raced, lead, |e| e.artist)
        }
    };
    if fallback.is_none()
        && let Some(prev) = previous
    {
        let keep_spread = algorithm != Algorithm::Pure;
        boundary(&mut rng, &mut out, prev, keep_spread.then_some(prev_artist).flatten());
    }
    let mut ids: Vec<T> = first.into_iter().chain(out).map(|e| e.id).collect();
    ids.dedup();
    Order { ids, fallback }
}

/// A random mix [G-246]: up to `n` of `entries` in the order `algorithm` gives (Subsonic's
/// `getRandomSongs`, the native random tracks). The caller leaves out what the user hid from
/// shuffle; all but chance also never pick a weight-0 (hated) entry, and give nothing when every
/// entry is weight 0 (a mix has no "in order" to fall back to).
pub fn mix<T, K>(entries: &[Entry<T, K>], n: usize, algorithm: Algorithm, seed: Seed) -> Vec<T>
where
    T: Copy + Eq + Hash,
    K: Copy + Eq + Hash,
{
    let o = order(entries, None, algorithm, seed, 0, None);
    if o.fallback.is_some() {
        return Vec::new();
    }
    let mut ids = o.ids;
    ids.truncate(n);
    ids
}

/// `n` of `entries` by their weights alone, in the order drawn; never a weight-0 one. Unlike the start of
/// a weighted [`mix`]: there, keeping an artist's songs apart moves one who has most of them to the front.
pub fn pick<T: Copy, K: Copy>(entries: &[Entry<T, K>], n: usize, seed: Seed) -> Vec<Entry<T, K>> {
    let mut drawn = race(&mut rng(seed, 0), entries.to_vec());
    drawn.truncate(n);
    drawn
}

/// The hierarchy of [`Algorithm::Spread`]: level 0 groups by artist, level 1 by album, then
/// uniform. One group at a level falls through to the next (an artist page spreads its albums).
fn spread<T: Copy, K: Copy + Eq + Hash>(rng: &mut Pcg64Mcg, items: Vec<Entry<T, K>>, level: u8) -> Vec<Entry<T, K>> {
    const JITTER: f64 = 0.1;
    if level > 1 || items.len() <= 1 {
        let mut v = items;
        fisher_yates(rng, &mut v);
        return v;
    }
    let key = |e: &Entry<T, K>| if level == 0 { e.artist } else { e.album };
    let groups = group_by(&items, key);
    if groups.len() == 1 {
        return spread(rng, items, level + 1);
    }
    let mut placed: Vec<(f64, f64, Entry<T, K>)> = Vec::with_capacity(items.len());
    for g in groups {
        let inner = spread(rng, g, level + 1);
        let k = float(inner.len());
        let offset = unit(rng) / k;
        for (i, e) in inner.into_iter().enumerate() {
            let jitter = (unit(rng) * 2.0 - 1.0) * JITTER / k;
            let at = offset + float(i) / k + jitter;
            placed.push((at, unit(rng), e));
        }
    }
    placed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    placed.into_iter().map(|(_, _, e)| e).collect()
}

/// A spread order moved by the weights: the race of [`race`], with each entry's place in the order as its
/// draw. Equal weights leave the order as it is; a weight-0 entry is left out.
fn lean<T: Copy, K: Copy>(items: Vec<Entry<T, K>>) -> Vec<Entry<T, K>> {
    let n = float(items.len());
    let mut keyed: Vec<(f64, Entry<T, K>)> = items
        .into_iter()
        .enumerate()
        .filter(|(_, e)| e.weight.get() > 0.0)
        .map(|(i, e)| (-(1.0 - (float(i) + 0.5) / n).ln() / e.weight.get(), e))
        .collect();
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
    keyed.into_iter().map(|(_, e)| e).collect()
}

/// Groups in order of first appearance (deterministic, unlike a map's iteration order).
fn group_by<T: Copy, K: Copy + Eq + Hash>(
    items: &[Entry<T, K>],
    key: impl Fn(&Entry<T, K>) -> K,
) -> Vec<Vec<Entry<T, K>>> {
    let mut at: HashMap<K, usize> = HashMap::new();
    let mut groups: Vec<Vec<Entry<T, K>>> = Vec::new();
    for e in items {
        let i = *at.entry(key(e)).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[i].push(*e);
    }
    groups
}

/// Efraimidis–Spirakis as an exponential race: each entry's key is `-ln(u) / w`, ascending.
/// A draw is made for weight-0 entries too (and they're dropped), so the stream doesn't shift
/// when one weight becomes 0.
fn race<T: Copy, K: Copy>(rng: &mut Pcg64Mcg, items: Vec<Entry<T, K>>) -> Vec<Entry<T, K>> {
    let mut keyed: Vec<(f64, Entry<T, K>)> = Vec::with_capacity(items.len());
    for e in items {
        let u = 1.0 - unit(rng); // (0, 1]
        if e.weight.get() > 0.0 {
            keyed.push((-u.ln() / e.weight.get(), e));
        }
    }
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
    keyed.into_iter().map(|(_, e)| e).collect()
}

/// The constrained greedy pass: as few adjacent pairs with the same `key` (the artist; the album
/// on a one-artist context) as possible (`max(0, 2·k_max − n − 1)`), otherwise the given order.
/// `lead` is the key just before the sequence (the first track, or the previous pass's last).
fn no_adjacent<T: Copy, K: Copy + Eq + Hash>(
    seq: Vec<Entry<T, K>>,
    lead: Option<K>,
    key: impl Fn(&Entry<T, K>) -> K,
) -> Vec<Entry<T, K>> {
    // Counts in first-appearance order: the most frequent key's ties break the same way everywhere.
    let mut keys: Vec<(K, usize)> = Vec::new();
    for e in &seq {
        match keys.iter_mut().find(|(k, _)| *k == key(e)) {
            Some((_, c)) => *c += 1,
            None => keys.push((key(e), 1)),
        }
    }
    let mut left = seq;
    let mut out: Vec<Entry<T, K>> = Vec::with_capacity(left.len());
    while !left.is_empty() {
        let m = left.len();
        let last = out.last().map(&key).or(lead);
        let (top, c) =
            keys.iter().copied().fold((None, 0), |best, (k, c)| if c > best.1 { (Some(k), c) } else { best });
        let forced = 2 * c > m + 1 || (2 * c == m + 1 && top != last);
        let pick = if forced {
            left.iter().position(|e| Some(key(e)) == top)
        } else {
            left.iter().position(|e| Some(key(e)) != last)
        }
        .unwrap_or(0);
        let e = left.remove(pick);
        if let Some((_, c)) = keys.iter_mut().find(|(k, _)| *k == key(&e)) {
            *c -= 1;
        }
        out.push(e);
    }
    out
}

/// The repeat-all boundary rule: none of the previous pass's last `g = min(n/4, 50)` tracks in
/// this pass's first `g`. Each offender swaps with a random track of the back half that wasn't in
/// the old tail; with `lead` (spread and weighted), a swap that would put one artist twice in a
/// row is avoided when another candidate exists.
fn boundary<T: Copy + Eq + Hash, K: Copy + Eq>(
    rng: &mut Pcg64Mcg,
    out: &mut [Entry<T, K>],
    previous: &[T],
    lead: Option<K>,
) {
    let n = out.len();
    let g = (n / 4).min(50);
    if g == 0 {
        return;
    }
    let tail: HashSet<T> = previous.iter().rev().take(g).copied().collect();
    let half = n / 2;
    for i in 0..g {
        if !tail.contains(&out[i].id) {
            continue;
        }
        let candidates: Vec<usize> = (half.max(g)..n).filter(|j| !tail.contains(&out[*j].id)).collect();
        if candidates.is_empty() {
            return;
        }
        // Prefer a candidate that keeps artists apart around both places.
        let artist_at = |k: Option<usize>, out: &[Entry<T, K>]| match k {
            Some(k) => Some(out[k].artist),
            None => lead,
        };
        let fits = |j: usize, out: &[Entry<T, K>]| {
            let a = out[j].artist;
            artist_at(i.checked_sub(1), out) != Some(a) && (i + 1 >= n || i + 1 == j || out[i + 1].artist != a)
        };
        let good: Vec<usize> = candidates.iter().copied().filter(|j| fits(*j, out)).collect();
        let pool = if good.is_empty() { &candidates } else { &good };
        let j = pool[index(rng, pool.len())];
        out.swap(i, j);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn e(id: u32, artist: u32, album: u32) -> Entry<u32, u32> {
        Entry { id, artist, album, weight: Weight::NEUTRAL }
    }

    fn flat(n: u32) -> Vec<Entry<u32, u32>> {
        (0..n).map(|i| e(i, i, i)).collect()
    }

    fn adjacent_pairs(ids: &[u32], artist: impl Fn(u32) -> u32) -> usize {
        ids.windows(2).filter(|w| artist(w[0]) == artist(w[1])).count()
    }

    #[test]
    fn seeded_orders_are_reproducible() {
        // Pins the generator, the bounded draw and each algorithm's use of the stream: a change
        // here changes every stored shuffle, so it must be deliberate.
        let items = flat(10);
        let got: Vec<Vec<u32>> = [Algorithm::Pure, Algorithm::Spread, Algorithm::Weighted]
            .iter()
            .map(|a| order(&items, None, *a, Seed(42), 0, None).ids)
            .collect();
        assert_eq!(got, GOLDEN.iter().map(|v| v.to_vec()).collect::<Vec<_>>(), "{got:?}");
    }
    const GOLDEN: [[u32; 10]; 3] =
        [[4, 3, 7, 9, 6, 0, 8, 2, 1, 5], [1, 2, 6, 8, 5, 3, 0, 9, 4, 7], [4, 1, 6, 3, 8, 5, 2, 0, 9, 7]];

    #[test]
    fn small_sets() {
        for a in Algorithm::ALL {
            assert_eq!(order::<u32, u32>(&[], None, a, Seed(1), 0, None).ids, Vec::<u32>::new());
            assert_eq!(order(&flat(1), None, a, Seed(1), 0, None).ids, vec![0]);
            let both: HashSet<Vec<u32>> = (0..64).map(|s| order(&flat(2), None, a, Seed(s), 0, None).ids).collect();
            assert_eq!(both.len(), 2, "{a:?}: two tracks give both orders across seeds");
        }
    }

    #[test]
    fn weight_formula() {
        let w = |t: Taste| t.weight().get();
        assert_eq!(w(Taste { hated: true, loved: true, ..Taste::default() }), 0.0, "hated never");
        assert_eq!(w(Taste::default()), 1.0);
        assert_eq!(w(Taste { loved: true, ..Taste::default() }), 3.0);
        assert_eq!(w(Taste { stars: Some(5), ..Taste::default() }), 2.5);
        assert!(
            (w(Taste { album_stars: Some(5), ..Taste::default() }) - 2.5f64.sqrt()).abs() < 1e-12,
            "inherited at √"
        );
        assert_eq!(w(Taste { stars: Some(3), album_stars: Some(5), ..Taste::default() }), 1.0, "the song's own wins");
        assert_eq!(w(Taste { loved: true, stars: Some(5), ..Taste::default() }), 7.5);
        // R: heard just now is the floor; a week ago, about two thirds back. H: heard lately before long ago.
        let heard = |ago, fond| Taste { heard_ago_ms: Some(ago), fond, ..Taste::default() };
        let long_ago = w(heard(1_000 * DAY_MS, 0));
        assert!((long_ago - 0.625).abs() < 1e-9, "{long_ago}");
        assert!((w(heard(0, 0)) - 0.625 * R_FLOOR).abs() < 1e-9);
        assert!((w(heard(TAU_MS, 0)) / 0.625 - (1.0 - 0.95 / std::f64::consts::E)).abs() < 1e-9);
        assert!(w(heard(30 * DAY_MS, 10 * FOND_ONE)) > 5.0 * long_ago, "liked now");
        assert!(w(heard(30 * DAY_MS, FOND_ONE)) > w(Taste::default()), "one the average");
        // P: skips cost 5 % each, never past −20 %.
        assert!((w(Taste { skips: 2, ..Taste::default() }) - 0.9025).abs() < 1e-12);
        assert!((w(Taste { skips: 50, ..Taste::default() }) - P_MIN).abs() < 1e-12, "floored");
        assert_eq!(w(Taste { hated: true, heard: 20, ..Taste::default() }), 0.0, "hated stays never");
    }

    #[test]
    fn each_shuffle_weighs_what_it_is_about() {
        let day = |d: u64| Some(d * DAY_MS);
        let heard = |ago, heard| Taste { heard_ago_ms: day(ago), heard, fond: heard * 512, ..Taste::default() };
        let w = |t: Taste, a| t.weight_in(a).get();
        let new = Taste::default();
        assert!(w(heard(200, 12), Algorithm::Weighted) > 10.0 * w(new, Algorithm::Weighted), "known before unknown");
        assert!(w(Taste { loved: true, ..new }, Algorithm::Weighted) > 100.0 * w(new, Algorithm::Weighted));
        assert!(w(heard(400, 20), Algorithm::Forgotten) > 2.0 * w(heard(400, 2), Algorithm::Forgotten));
        assert!(w(heard(400, 2), Algorithm::Forgotten) > 100.0 * w(heard(10, 90), Algorithm::Forgotten), "lately");
        assert!(w(heard(10, 90), Algorithm::Forgotten) >= w(new, Algorithm::Forgotten), "never heard: not forgotten");
        assert!(w(new, Algorithm::Unplayed) > 1_000.0 * w(heard(900, 90), Algorithm::Unplayed));
        assert!(w(heard(1, 1), Algorithm::Unplayed) > 0.0, "last, but there");
        for t in [Taste { loved: true, stars: Some(5), ..heard(900, 90) }, heard(0, 1), new] {
            assert!((1.0 / LEAN_MAX..=LEAN_MAX).contains(&w(t, Algorithm::Spread)), "a little");
        }
        for a in Algorithm::ALL {
            assert_eq!(w(Taste { hated: true, ..new }, a), 0.0);
        }
    }

    #[test]
    fn a_balanced_order_leans_and_keeps_artists_apart() {
        // 20 artists of 10 songs; one song in ten is a favourite: they come earlier, not all first.
        let items: Vec<_> = (0..200)
            .map(|i| Entry {
                weight: Weight::new(if i % 10 == 0 { 1.7 } else { 1.0 }).unwrap(),
                ..e(i, i % 20, i % 20)
            })
            .collect();
        let mut early = 0;
        for s in 0..200 {
            let ids = order(&items, None, Algorithm::Spread, Seed(s), 0, None).ids;
            assert_eq!(adjacent_pairs(&ids, |id| id % 20), 0);
            early += ids[..50].iter().filter(|id| **id % 10 == 0).count();
        }
        assert!((1_200..2_400).contains(&early), "1,000 by chance, 4,000 at most: {early}");
    }

    #[test]
    fn weight_rejects_nan_and_negatives() {
        assert!(Weight::new(f64::NAN).is_err());
        assert!(Weight::new(-1.0).is_err());
        assert!(Weight::new(f64::INFINITY).is_err());
        assert_eq!(Weight::new(0.0).map(Weight::get), Ok(0.0));
    }

    #[test]
    fn all_excluded_plays_in_order_with_a_notice() {
        let items: Vec<_> = flat(5).into_iter().map(|x| Entry { weight: Weight::NEVER, ..x }).collect();
        let o = order(&items, None, Algorithm::Weighted, Seed(3), 0, None);
        assert_eq!((o.ids, o.fallback), (vec![0, 1, 2, 3, 4], Some(Fallback::AllExcludedInOrder)));
    }

    #[test]
    fn pure_random_positions_are_uniform() {
        // n = 10, 20,000 shuffles: each (position, track) cell expects 2,000; a fixed seed range,
        // so this can't flake. Bound: 5 standard deviations (~ ±212).
        let items = flat(10);
        let mut counts = [[0u32; 10]; 10];
        for s in 0..20_000 {
            for (pos, id) in order(&items, None, Algorithm::Pure, Seed(s), 0, None).ids.iter().enumerate() {
                counts[pos][*id as usize] += 1;
            }
        }
        for row in counts {
            for c in row {
                assert!((1788..=2212).contains(&c), "{c}");
            }
        }
    }

    #[test]
    fn weighted_first_pick_follows_weights() {
        // Weights 1..=5: P(first) = w / 15. 30,000 races; within 5 sd of the expectation.
        let items: Vec<_> =
            (0..5).map(|i| Entry { weight: Weight::new(f64::from(i + 1)).unwrap(), ..e(i, i, i) }).collect();
        let mut first = [0u32; 5];
        for s in 0..30_000 {
            first[order(&items, None, Algorithm::Weighted, Seed(s), 0, None).ids[0] as usize] += 1;
        }
        for (i, c) in first.iter().enumerate() {
            let p = f64::from(u32::try_from(i).unwrap() + 1) / 15.0;
            let (want, sd) = (30_000.0 * p, (30_000.0 * p * (1.0 - p)).sqrt());
            assert!((f64::from(*c) - want).abs() < 5.0 * sd, "track {i}: {c} vs {want}");
        }
    }

    #[test]
    fn spread_one_artist_spreads_albums() {
        // One artist, three albums of 4: no two adjacent tracks of one album (avoidable here).
        let items: Vec<_> = (0..12).map(|i| e(i, 0, i % 3)).collect();
        for s in 0..200 {
            let ids = order(&items, None, Algorithm::Spread, Seed(s), 0, None).ids;
            assert_eq!(adjacent_pairs(&ids, |id| id % 3), 0, "seed {s}: {ids:?}");
        }
    }

    #[test]
    fn a_mix_takes_n_from_the_shuffled_order_and_never_a_hated_one_when_weighted() {
        let mut items = flat(40);
        items[3].weight = Weight::NEVER;
        let seed = Seed(9);
        for algorithm in Algorithm::ALL {
            let all = order(&items, None, algorithm, seed, 0, None).ids;
            let ten = mix(&items, 10, algorithm, seed);
            assert_eq!(ten, all[..10], "{algorithm:?}: the first n of the same order");
            assert_eq!(mix(&items, 500, algorithm, seed).len(), if algorithm == Algorithm::Pure { 40 } else { 39 });
        }
        assert!(!mix(&items, 40, Algorithm::Weighted, seed).contains(&3));
        let hated: Vec<_> = items.iter().map(|e| Entry { weight: Weight::NEVER, ..*e }).collect();
        assert_eq!(mix(&hated, 10, Algorithm::Weighted, seed), Vec::<u32>::new(), "nothing to fall back to");
    }

    #[test]
    fn new_pass_new_order() {
        let items = flat(8);
        let a = order(&items, None, Algorithm::Pure, Seed(9), 0, None).ids;
        let b = order(&items, None, Algorithm::Pure, Seed(9), 1, Some(&a)).ids;
        assert_ne!(a, b);
    }

    fn arb_items() -> impl Strategy<Value = Vec<Entry<u32, u32>>> {
        prop::collection::vec((0u32..8, 0u32..20, 1u32..5), 0..120).prop_map(|v| {
            v.into_iter()
                .enumerate()
                .map(|(i, (artist, album, w))| Entry {
                    id: u32::try_from(i).unwrap(),
                    artist,
                    album: artist * 100 + album,
                    weight: Weight::new(f64::from(w)).unwrap(),
                })
                .collect()
        })
    }

    fn algorithms() -> impl Strategy<Value = Algorithm> {
        prop::sample::select(Algorithm::ALL.to_vec())
    }

    proptest! {
        #[test]
        fn every_algorithm_is_a_permutation(items in arb_items(), a in algorithms(), seed: u64) {
            let mut got = order(&items, None, a, Seed(seed), 0, None).ids;
            got.sort_unstable();
            let want: Vec<u32> = items.iter().map(|e| e.id).collect();
            prop_assert_eq!(got, want);
        }

        #[test]
        fn first_comes_first(items in arb_items(), a in algorithms(), seed: u64, pick: prop::sample::Index) {
            prop_assume!(!items.is_empty());
            let f = items[pick.index(items.len())].id;
            let o = order(&items, Some(f), a, Seed(seed), 0, None).ids;
            prop_assert_eq!(o[0], f);
            prop_assert_eq!(o.len(), items.len());
        }

        #[test]
        fn zero_weight_never_appears(items in arb_items(), a in algorithms(), seed: u64, zero in prop::collection::vec(any::<bool>(), 120)) {
            let items: Vec<_> = items.into_iter().enumerate()
                .map(|(i, x)| if zero[i] { Entry { weight: Weight::NEVER, ..x } } else { x }).collect();
            prop_assume!(a != Algorithm::Pure);
            let o = order(&items, None, a, Seed(seed), 0, None);
            if o.fallback.is_none() {
                for id in &o.ids {
                    prop_assert!(!zero[*id as usize], "weight 0 played: {}", id);
                }
            }
        }

        #[test]
        fn spread_reaches_the_unavoidable_minimum(items in arb_items(), seed: u64) {
            let artist: HashMap<u32, u32> = items.iter().map(|e| (e.id, e.artist)).collect();
            let ids = order(&items, None, Algorithm::Spread, Seed(seed), 0, None).ids;
            let n = ids.len();
            let k_max = group_by(&items, |e| e.artist).iter().map(Vec::len).max().unwrap_or(0);
            let minimum = (2 * k_max).saturating_sub(n + 1);
            prop_assert_eq!(adjacent_pairs(&ids, |id| artist[&id]), minimum);
        }

        #[test]
        fn pass_boundary_keeps_the_tail_out_of_the_head(items in arb_items(), a in algorithms(), seed: u64) {
            let p0 = order(&items, None, a, Seed(seed), 0, None);
            prop_assume!(p0.fallback.is_none());
            let p1 = order(&items, None, a, Seed(seed), 1, Some(&p0.ids)).ids;
            let g = (p1.len() / 4).min(50);
            let tail: HashSet<u32> = p0.ids.iter().rev().take(g).copied().collect();
            for id in p1.iter().take(g) {
                prop_assert!(!tail.contains(id), "{} replays within {}", id, g);
            }
        }
    }
}
