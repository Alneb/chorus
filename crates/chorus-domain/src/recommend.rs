//! What a user likes, and which artists follow from it (docs/REFACTOR-discovery-unified.md §5). Pure
//! rules: the store gives counts and neighbours, this weighs them. Every suggestion names the
//! artists it rests on, so a client can always say why.

use std::collections::HashMap;
use std::hash::{BuildHasher, Hash};

/// A listen counts half as much after this many periods (of 90 days: one year).
const HALF_LIFE_PERIODS: i32 = 4;
/// Somebody heard this often isn't a discovery any more (about an album, once through).
const KNOWN_AFTER: u32 = 10;
/// Reasons given with a suggestion.
const MOST_REASONS: usize = 3;
/// Suggestions resting mainly on the same artist: one favourite must not fill the list.
const MOST_PER_REASON: usize = 3;

/// Everything known of how a user feels about one artist.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArtistTaste {
    /// Listens, the older ones counting less ([`Self::hear`]).
    recent: f64,
    /// Listens ever.
    listens: u32,
    pub loved_songs: u32,
    pub stars: Option<u8>,
    pub starred: bool,
    /// Excluded, dismissed: a hard no (owner), whatever the numbers say.
    pub refused: bool,
}

impl ArtistTaste {
    /// Count `listens` made `periods` of 90 days ago.
    pub fn hear(&mut self, periods: u32, listens: u32) {
        let age = i32::try_from(periods).unwrap_or(i32::MAX);
        self.recent += f64::from(listens) * 0.5_f64.powf(f64::from(age) / f64::from(HALF_LIFE_PERIODS));
        self.listens = self.listens.saturating_add(listens);
    }

    pub const fn listens(&self) -> u32 {
        self.listens
    }

    fn is_no(&self) -> bool {
        self.refused || self.stars == Some(1)
    }

    /// Whether suggesting them would be no news.
    fn is_known(&self) -> bool {
        self.listens >= KNOWN_AFTER || self.loved_songs > 0 || self.starred || self.stars.is_some()
    }

    /// How much the user likes them, 0 and up. Logarithms, so that a favourite of a thousand
    /// listens weighs a few times one of ten, not a hundred times; what a person said on purpose
    /// counts like many listens.
    pub fn weight(&self) -> f64 {
        if self.is_no() {
            return 0.0;
        }
        let said = f64::from(u8::from(self.starred)) * 2.0
            + self.stars.map_or(0.0, |s| f64::from(s) - 3.0)
            + f64::from(self.loved_songs).ln_1p();
        (self.recent.ln_1p() + said).max(0.0)
    }
}

/// Why two artists are near, as far as the weight cares.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Neighbour<K> {
    /// The artist the user has a taste for.
    pub from: K,
    pub to: K,
    /// 0 to 1.
    pub near: f64,
}

/// An artist to try.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion<K> {
    pub artist: K,
    pub score: f64,
    /// The artists it rests on, the strongest first.
    pub because: Vec<K>,
}

/// Artists near the ones the user likes, that they don't know yet: each neighbour adds its nearness
/// times the taste for the artist it is near to, so agreement between favourites counts. `order`
/// breaks ties, to keep answers stable.
pub fn suggest<K: Copy + Eq + Hash, O: Ord, S: BuildHasher>(
    taste: &HashMap<K, ArtistTaste, S>,
    near: impl IntoIterator<Item = Neighbour<K>>,
    order: impl Fn(K) -> O,
    most: usize,
) -> Vec<Suggestion<K>> {
    let mut reasons: HashMap<K, HashMap<K, f64>> = HashMap::new();
    for n in near {
        let weight = taste.get(&n.from).map_or(0.0, ArtistTaste::weight);
        let skip = taste.get(&n.to).is_some_and(|t| t.is_no() || t.is_known());
        if weight > 0.0 && n.near > 0.0 && !skip && n.from != n.to {
            // Two sources saying the same of a pair: the stronger one.
            let said = reasons.entry(n.to).or_default().entry(n.from).or_insert(0.0);
            *said = said.max(weight * n.near);
        }
    }
    let mut all: Vec<Suggestion<K>> = reasons
        .into_iter()
        .map(|(artist, why)| {
            let mut why: Vec<(K, f64)> = why.into_iter().collect();
            why.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| order(a.0).cmp(&order(b.0))));
            let score = why.iter().map(|w| w.1).sum();
            Suggestion { artist, score, because: why.into_iter().take(MOST_REASONS).map(|w| w.0).collect() }
        })
        .collect();
    all.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| order(a.artist).cmp(&order(b.artist))));
    let mut led: HashMap<K, usize> = HashMap::new();
    all.retain(|s| {
        s.because.first().is_none_or(|lead| {
            let n = led.entry(*lead).or_default();
            *n += 1;
            *n <= MOST_PER_REASON
        })
    });
    all.truncate(most);
    all
}

/// The artists a taste rests on most, for reading their neighbours: the first `most` by weight.
pub fn favourites<K: Copy + Eq + Hash, O: Ord, S: BuildHasher>(
    taste: &HashMap<K, ArtistTaste, S>,
    order: impl Fn(K) -> O,
    most: usize,
) -> Vec<K> {
    let mut all: Vec<(K, f64)> = taste.iter().map(|(k, t)| (*k, t.weight())).filter(|t| t.1 > 0.0).collect();
    all.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| order(a.0).cmp(&order(b.0))));
    all.into_iter().map(|t| t.0).take(most).collect()
}

/// A song for [`rediscover`], by any ids that stay the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Played {
    pub song: i64,
    pub artist: Option<i64>,
    pub plays: u32,
}

/// From the songs a user played a lot and then not for long, the ones for this `day`: the much played
/// more often, at most two of one artist.
pub fn rediscover(songs: &[Played], day: u64, most: usize) -> Vec<i64> {
    let luck = |s: &Played| drawn(day, s.song).powf(1.0 / f64::from(s.plays.max(1)));
    let mut drawn: Vec<(f64, &Played)> = songs.iter().map(|s| (luck(s), s)).collect();
    drawn.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut by: HashMap<i64, u32> = HashMap::new();
    drawn.retain(|(_, s)| {
        s.artist.is_none_or(|a| {
            let n = by.entry(a).or_default();
            *n += 1;
            *n <= 2
        })
    });
    drawn.into_iter().take(most).map(|d| d.1.song).collect()
}

/// A number in (0, 1) that only depends on the day and the song (splitmix64): the same list all day,
/// on every device.
fn drawn(day: u64, id: i64) -> f64 {
    let mut z = day.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ id.cast_unsigned().wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    let top = u32::try_from((z ^ (z >> 31)) >> 32).unwrap_or(u32::MAX);
    (f64::from(top) + 0.5) / (f64::from(u32::MAX) + 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(listens: u32) -> ArtistTaste {
        let mut t = ArtistTaste::default();
        t.hear(0, listens);
        t
    }

    fn near(from: &'static str, to: &'static str, near: f64) -> Neighbour<&'static str> {
        Neighbour { from, to, near }
    }

    fn names(s: &[Suggestion<&'static str>]) -> Vec<&'static str> {
        s.iter().map(|s| s.artist).collect()
    }

    #[test]
    fn old_listens_fade_and_marks_count() {
        let mut old = ArtistTaste::default();
        old.hear(8, 100);
        assert!(old.weight() < heard(100).weight() && old.weight() > heard(10).weight());
        assert_eq!(old.listens(), 100);
        assert!(ArtistTaste { starred: true, ..heard(10) }.weight() > heard(50).weight());
        assert_eq!(ArtistTaste { refused: true, ..heard(1_000) }.weight(), 0.0);
        assert_eq!(ArtistTaste { stars: Some(1), ..heard(1_000) }.weight(), 0.0);
    }

    #[test]
    fn what_several_favourites_agree_on_comes_first_and_says_why() {
        let taste = HashMap::from([("Burial", heard(200)), ("Four Tet", heard(100)), ("Once", heard(1))]);
        let edges = [
            near("Burial", "Kode9", 0.9),
            near("Burial", "Actress", 0.7),
            near("Four Tet", "Actress", 0.7),
            near("Once", "Nobody", 1.0),
            near("Stranger", "Unrelated", 1.0),
        ];
        let s = suggest(&taste, edges, |k| k, 10);
        assert_eq!(names(&s), ["Actress", "Kode9", "Nobody"]);
        assert_eq!(s[0].because, ["Burial", "Four Tet"]);
        // The same pair from a second source is not a second vote.
        let twice = suggest(&taste, edges.into_iter().chain(edges), |k| k, 10);
        assert_eq!(twice, s);
    }

    #[test]
    fn known_and_refused_artists_are_never_suggested() {
        let refused = ArtistTaste { refused: true, ..ArtistTaste::default() };
        let mut taste = HashMap::from([("A", heard(100)), ("known", heard(KNOWN_AFTER)), ("no", refused)]);
        taste.insert("barely", heard(1));
        let edges = ["known", "no", "barely", "A"].map(|to| near("A", to, 1.0));
        assert_eq!(names(&suggest(&taste, edges, |k| k, 10)), ["barely"]);
    }

    #[test]
    fn rediscoveries_change_by_day_and_spread_over_artists() {
        let songs: Vec<_> = (0..200).map(|i| Played { song: i, artist: Some(i % 10), plays: 20 }).collect();
        let today = rediscover(&songs, 20_000, 12);
        assert_eq!(today, rediscover(&songs, 20_000, 12), "the same all day");
        assert_ne!(today, rediscover(&songs, 20_001, 12));
        assert!((0..10).all(|a| today.iter().filter(|s| *s % 10 == a).count() <= 2));
        // Much played songs come up more often than barely played ones.
        let plays = |i| if i < 50 { 50 } else { 3 };
        let mixed: Vec<_> = (0..100).map(|i| Played { song: i, artist: Some(i), plays: plays(i) }).collect();
        let often: usize = (0..50).map(|d| rediscover(&mixed, d, 10).iter().filter(|s| **s < 50).count()).sum();
        assert!(often > 400, "{often} of 500");
    }

    #[test]
    fn one_favourite_does_not_fill_the_list() {
        let taste = HashMap::from([("A", heard(1_000)), ("B", heard(2))]);
        let edges = [("a1", 1.0), ("a2", 0.9), ("a3", 0.8), ("a4", 0.7), ("a5", 0.6)].map(|(to, n)| near("A", to, n));
        let s = suggest(&taste, edges.into_iter().chain([near("B", "b1", 0.2)]), |k| k, 10);
        assert_eq!(names(&s), ["a1", "a2", "a3", "b1"]);
        assert_eq!(favourites(&taste, |k| k, 1), ["A"]);
    }
}
