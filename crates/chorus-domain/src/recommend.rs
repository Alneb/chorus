//! What a user likes, and which artists follow from it. Pure
//! rules: the store gives counts and neighbours, this weighs them. Every suggestion names the
//! artists it rests on, so a client can always say why.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hash};

use crate::radio::nudge;

/// A day somebody was heard on counts half as much after this many periods (of 90 days: half a year).
const HALF_LIFE_PERIODS: i32 = 2;
/// Somebody heard this often isn't a discovery any more (about an album, once through).
const KNOWN_AFTER: u32 = 10;
/// Following somebody takes coming back to them: one evening with a soundtrack is no following.
const FOLLOWED_DAYS: u32 = 2;
/// And this much of them must be left ([`ArtistTaste::recent`]). Somebody dropped for years needs a long
/// past: three years later, some 43 days of three songs or more.
const FOLLOWED_RECENT: f64 = 2.0;
/// Reasons given with a suggestion.
const MOST_REASONS: usize = 3;
/// Suggestions resting mainly on the same artist: one favourite must not fill the list.
const MOST_PER_REASON: usize = 3;

/// How much somebody was heard in one period.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeardThen {
    pub listens: u32,
    /// The days with any.
    pub days: u32,
    /// The listens that count: the first few of each day.
    pub counted: u32,
}

/// Everything known of how a user feels about one artist.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArtistTaste {
    /// Listens, a few of each day, the older ones counting less ([`Self::hear`]).
    recent: f64,
    /// Listens ever.
    listens: u32,
    /// Days they were heard on, ever.
    days: u32,
    pub loved_songs: u32,
    pub stars: Option<u8>,
    pub starred: bool,
    /// Excluded, dismissed: a hard no (owner), whatever the numbers say.
    pub refused: bool,
    /// How their songs went lately, and what the user said of them by hand ([`crate::radio::lean`]); 0: nothing.
    pub lean: f64,
}

impl ArtistTaste {
    /// Count what was heard `periods` of 90 days ago. Coming back to somebody says more than playing them
    /// all evening once.
    pub fn hear(&mut self, periods: u32, heard: HeardThen) {
        let age = i32::try_from(periods).unwrap_or(i32::MAX);
        self.recent += f64::from(heard.counted) * 0.5_f64.powf(f64::from(age) / f64::from(HALF_LIFE_PERIODS));
        self.listens = self.listens.saturating_add(heard.listens);
        self.days = self.days.saturating_add(heard.days);
    }

    pub const fn listens(&self) -> u32 {
        self.listens
    }

    /// A hard no: nothing of theirs is suggested.
    pub fn is_no(&self) -> bool {
        self.refused || self.stars == Some(1)
    }

    /// Whether suggesting them would be no news.
    pub fn is_known(&self) -> bool {
        self.listens >= KNOWN_AFTER || self.loved_songs > 0 || self.starred || self.stars.is_some()
    }

    /// Whether the user would want to hear of their new records: they said so (a loved song, a star,
    /// more than three stars), or keep coming back to them.
    pub fn is_followed(&self) -> bool {
        if self.is_no() || self.stars.is_some_and(|s| s < 3) {
            return false;
        }
        let said = self.loved_songs > 0 || self.starred || self.stars.is_some_and(|s| s > 3);
        said || (self.days >= FOLLOWED_DAYS && self.recent >= FOLLOWED_RECENT)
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
        (self.recent.ln_1p() + said).max(0.0) * nudge(self.lean)
    }
}

/// Why two artists are near, as far as the weight cares.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Neighbour<K> {
    /// The artist the user has a taste for.
    pub from: K,
    pub to: K,
    /// 0 to 1; on the map of music a few are above.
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
/// times the taste for the artist it is near to, so agreement between favourites counts. The nearness is
/// cubed: a close neighbour says more than several distant ones. `order` breaks ties, to keep answers stable.
///
/// Measured on 360 listeners with some of their artists hidden: of the first 50 suggested, 35 in 100 were hidden
/// ones, and 30 without the cube and with 60 favourites, not 120. How well the genres go together changed nothing.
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
            *said = said.max(weight * n.near.powi(3));
        }
    }
    let mut all: Vec<Suggestion<K>> = reasons
        .into_iter()
        .map(|(artist, why)| {
            let mut why: Vec<(K, f64)> = why.into_iter().collect();
            why.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| order(a.0).cmp(&order(b.0))));
            // Not known, but perhaps met in a radio.
            let score = why.iter().map(|w| w.1).sum::<f64>() * taste.get(&artist).map_or(1.0, |t| nudge(t.lean));
            Suggestion { artist, score, because: why.into_iter().take(MOST_REASONS).map(|w| w.0).collect() }
        })
        .collect();
    all.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| order(a.artist).cmp(&order(b.artist))));
    spread(&mut all, MOST_PER_REASON, |s| s.because.first().copied());
    all.truncate(most);
    all
}

/// Keep only the first `most` things of each group; those without a group all stay.
pub fn spread<T, G: Eq + Hash>(list: &mut Vec<T>, most: usize, group: impl Fn(&T) -> Option<G>) {
    let mut seen: HashMap<G, usize> = HashMap::new();
    list.retain(|t| {
        group(t).is_none_or(|g| {
            let n = seen.entry(g).or_default();
            *n += 1;
            *n <= most
        })
    });
}

/// The sides of a taste: each favourite, the strongest first, joins the first one before it that is near it, else
/// begins a side of its own. Of each favourite the one its side is named by.
pub fn sides<K: Copy + Eq + Hash>(favourites: &[K], near: impl Fn(K, K) -> bool) -> HashMap<K, K> {
    let mut leads: Vec<K> = Vec::new();
    let mut of = HashMap::new();
    for f in favourites {
        let lead = leads.iter().copied().find(|l| near(*l, *f) || near(*f, *l)).unwrap_or_else(|| {
            leads.push(*f);
            *f
        });
        of.insert(*f, lead);
    }
    of
}

/// Where a radio through the whole taste begins: `most` favourites, one of each side ([`sides`]) before a second of any.
/// The stronger ones come more often, and another `seed` draws others.
pub fn corners<K: Copy + Eq + Hash, S: BuildHasher>(
    favourites: &[(K, f64)],
    side: &HashMap<K, K, S>,
    seed: u64,
    id: impl Fn(K) -> i64,
    most: usize,
) -> Vec<K> {
    let mut weight_of: HashMap<K, f64> = HashMap::new();
    for (k, weight) in favourites {
        *weight_of.entry(*side.get(k).unwrap_or(k)).or_default() += weight;
    }
    let luck = |seed: u64, k: K, weight: f64| drawn(seed, id(k)).powf(1.0 / weight.max(f64::MIN_POSITIVE));
    let mut all: Vec<(K, K, f64)> =
        favourites.iter().map(|(k, weight)| (*k, *side.get(k).unwrap_or(k), luck(seed, *k, *weight))).collect();
    all.sort_by(|a, b| b.2.total_cmp(&a.2));
    let mut begun = HashSet::new();
    let (mut first, others): (Vec<_>, Vec<_>) = all.into_iter().partition(|(_, side, _)| begun.insert(*side));
    // A side is drawn by all it holds, with other luck than its artists.
    let of_side = |k: K| luck(!seed, k, weight_of.get(&k).copied().unwrap_or_default());
    first.sort_by(|a, b| of_side(b.1).total_cmp(&of_side(a.1)));
    first.into_iter().chain(others).map(|(k, ..)| k).take(most).collect()
}

/// The list in another order: of each `row` things at most `most` of one side, while there are others.
pub fn vary<T, G: Eq + Hash>(list: Vec<T>, row: usize, most: usize, side: impl Fn(&T) -> Option<G>) -> Vec<T> {
    let (row, mut left) = (row.max(1), list);
    let mut out = Vec::with_capacity(left.len());
    while !left.is_empty() {
        let mut there: HashMap<G, usize> = HashMap::new();
        let mut taken: Vec<usize> = Vec::with_capacity(row);
        for (i, t) in left.iter().enumerate() {
            let n = side(t).map_or(0, |g| {
                let n = there.entry(g).or_default();
                *n += 1;
                *n
            });
            if n <= most && taken.len() < row {
                taken.push(i);
            }
        }
        let first: HashSet<usize> = taken.iter().copied().collect();
        let others = (0..left.len()).filter(|i| !first.contains(i)).take(row.saturating_sub(first.len()));
        let chosen: HashSet<usize> = others.chain(first.iter().copied()).collect();
        let mut i = 0;
        let (now, later): (Vec<T>, Vec<T>) = left.into_iter().partition(|_| {
            i += 1;
            chosen.contains(&(i - 1))
        });
        out.extend(now);
        left = later;
    }
    out
}

/// What one source proposes, the best first.
#[derive(Debug, Clone, PartialEq)]
pub struct Voice<S, K> {
    pub source: S,
    /// Its say beside the others'.
    pub weight: f64,
    pub ranked: Vec<K>,
}

/// A thing picked, and the sources that proposed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picked<S, K> {
    pub item: K,
    pub sources: Vec<S>,
}

/// How much the first ranks stand out (Cormack, Clarke, Büttcher 2009).
const RANK_OFFSET: f64 = 60.0;
/// Of this many things in a row, each source that still has some gets one.
const ROOM: usize = 10;

/// One list of what several sources propose. Their scores
/// can't be compared, so ranks are added up: what several propose rises.
pub fn blend<S: Copy + Eq, K: Clone + Eq + Hash>(voices: &[Voice<S, K>], most: usize) -> Vec<Picked<S, K>> {
    let mut at: HashMap<&K, usize> = HashMap::new();
    let mut all: Vec<(f64, Picked<S, K>)> = Vec::new();
    for v in voices {
        for (rank, item) in (1_u32..).zip(&v.ranked) {
            let i = *at.entry(item).or_insert_with(|| {
                all.push((0.0, Picked { item: item.clone(), sources: Vec::new() }));
                all.len() - 1
            });
            let (score, picked) = &mut all[i];
            // A source counts once for a thing, however often it names it.
            if !picked.sources.contains(&v.source) {
                picked.sources.push(v.source);
                *score += v.weight / (RANK_OFFSET + f64::from(rank));
            }
        }
    }
    // Stable, so what ties stays in the order of the sources.
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut left: Vec<Picked<S, K>> = all.into_iter().map(|a| a.1).collect();
    let mut out = Vec::with_capacity(left.len().min(most));
    while out.len() < most && !left.is_empty() {
        out.extend(next_ten(&mut left, voices));
    }
    out.truncate(most);
    out
}

/// The next [`ROOM`] things: the best of each source, then the best of all, in their order.
fn next_ten<S: Copy + Eq, K>(left: &mut Vec<Picked<S, K>>, voices: &[Voice<S, K>]) -> Vec<Picked<S, K>> {
    let mut taken: Vec<usize> = Vec::with_capacity(ROOM);
    for v in voices {
        let best = left.iter().position(|p| p.sources.contains(&v.source));
        taken.extend(best.filter(|i| !taken.contains(i)));
    }
    let others: Vec<usize> = (0..left.len()).filter(|i| !taken.contains(i)).collect();
    taken.extend(others.into_iter().take(ROOM.saturating_sub(taken.len())));
    taken.sort_unstable();
    let mut i = 0;
    left.extract_if(.., |_| {
        i += 1;
        taken.binary_search(&(i - 1)).is_ok()
    })
    .collect()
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
    spread(&mut drawn, 2, |(_, s)| s.artist);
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
        t.hear(0, HeardThen { listens, days: listens, counted: listens });
        t
    }

    fn near(from: &'static str, to: &'static str, near: f64) -> Neighbour<&'static str> {
        Neighbour { from, to, near }
    }

    fn names(s: &[Suggestion<&'static str>]) -> Vec<&'static str> {
        s.iter().map(|s| s.artist).collect()
    }

    #[test]
    fn a_radio_through_a_taste_begins_on_each_of_its_sides() {
        // Seven artists of one side, one of a second, one of a third.
        let favourites: Vec<(i64, f64)> = (1..=9).map(|n| (n, if n < 8 { 10.0 } else { 3.0 })).collect();
        let side: HashMap<i64, i64> = (1..=9).map(|n| (n, if n < 8 { 1 } else { n })).collect();
        let mut firsts = HashSet::new();
        for seed in 0..40 {
            let from = corners(&favourites, &side, seed, |k| k, 4);
            assert_eq!(from.len(), 4);
            let sides: HashSet<i64> = from[..3].iter().map(|k| side[k]).collect();
            assert_eq!(sides.len(), 3, "a second of one side came before the first of another: {from:?}");
            assert_eq!(from, corners(&favourites, &side, seed, |k| k, 4));
            firsts.insert(from[0]);
        }
        assert!(firsts.len() > 4, "it begins elsewhere another time: {firsts:?}");
        assert_eq!(corners(&[], &side, 1, |k: i64| k, 4), [] as [i64; 0]);
    }

    #[test]
    fn old_listens_fade_and_marks_count() {
        let mut old = ArtistTaste::default();
        old.hear(4, HeardThen { listens: 100, days: 100, counted: 100 });
        assert!(old.weight() < heard(100).weight() && old.weight() > heard(10).weight());
        assert_eq!(old.listens(), 100);
        assert!(ArtistTaste { starred: true, ..heard(10) }.weight() > heard(50).weight());
        assert_eq!(ArtistTaste { refused: true, ..heard(1_000) }.weight(), 0.0);
        // Songs skipped again and again count a third less, never nothing.
        let skipped = ArtistTaste { lean: -3.0, ..heard(10) }.weight() / heard(10).weight();
        assert!((0.6..0.7).contains(&skipped), "{skipped}");
        assert_eq!(ArtistTaste { stars: Some(1), ..heard(1_000) }.weight(), 0.0);
    }

    #[test]
    fn who_one_keeps_coming_back_to_is_followed() {
        let of = |periods, listens: u32, days: u32| {
            let mut t = ArtistTaste::default();
            t.hear(periods, HeardThen { listens, days, counted: listens.min(days * 3) });
            t
        };
        assert!(of(0, 2, 2).is_followed(), "twice, now");
        assert!(!of(0, 40, 1).is_followed(), "one whole evening");
        assert!(!of(12, 200, 30).is_followed(), "dropped three years ago");
        assert!(of(12, 200, 80).is_followed(), "dropped three years ago, a favourite then");
        assert!(of(0, 10, 10).weight() > of(0, 40, 2).weight(), "ten days, over two evenings");
        assert!(of(0, 40, 1).weight() > of(0, 1, 1).weight(), "an evening, over one song");

        // What they said counts, whenever they last listened.
        let long_ago = of(28, 14, 1);
        assert!(!long_ago.is_followed());
        assert!(ArtistTaste { loved_songs: 1, ..long_ago.clone() }.is_followed());
        assert!(ArtistTaste { starred: true, ..long_ago.clone() }.is_followed());
        assert!(ArtistTaste { stars: Some(4), ..long_ago.clone() }.is_followed());
        assert!(!ArtistTaste { stars: Some(3), ..long_ago }.is_followed());
        assert!(!ArtistTaste { stars: Some(2), ..of(0, 50, 50) }.is_followed());
        assert!(!ArtistTaste { refused: true, starred: true, ..of(0, 50, 50) }.is_followed());
    }

    #[test]
    fn what_several_favourites_agree_on_comes_first_and_says_why() {
        let taste = HashMap::from([("Burial", heard(200)), ("Four Tet", heard(100)), ("Once", heard(1))]);
        let edges = [
            near("Burial", "Kode9", 0.9),
            near("Burial", "Actress", 0.8),
            near("Four Tet", "Actress", 0.8),
            near("Once", "Nobody", 1.0),
            near("Stranger", "Unrelated", 1.0),
        ];
        let s = suggest(&taste, edges, |k| k, 10);
        assert_eq!(names(&s), ["Actress", "Kode9", "Nobody"]);
        assert_eq!(s[0].because, ["Burial", "Four Tet"]);
        // One whose songs were skipped in a radio comes later, and still comes.
        let mut met = taste.clone();
        met.insert("Actress", ArtistTaste { lean: -3.0, ..ArtistTaste::default() });
        assert_eq!(names(&suggest(&met, edges, |k| k, 10)), ["Kode9", "Actress", "Nobody"]);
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
    fn what_several_sources_propose_rises_and_each_keeps_a_place() {
        let voice = |source, weight, ranked: &[u32]| Voice { source, weight, ranked: ranked.to_vec() };
        let strong: Vec<u32> = (0..40).collect();
        let voices = [voice("strong", 2.0, &strong), voice("weak", 0.5, &[100, 5, 101])];
        let all = blend(&voices, 20);
        let place = |n: u32| all.iter().position(|p| p.item == n);
        assert_eq!((place(5), place(0)), (Some(0), Some(1)), "both propose 5: {all:?}");
        assert_eq!(all[0].sources, ["strong", "weak"]);
        // Alone, its proposals would come after all of the stronger source's.
        assert!(place(100).is_some_and(|p| (10..20).contains(&p)), "{all:?}");
        assert_eq!(all.len(), 20);
        assert_eq!(blend(&voices, 100).len(), 42, "each once, none lost");
        assert_eq!(blend::<&str, u32>(&[], 10), []);
    }

    #[test]
    fn a_list_shows_the_sides_of_a_taste() {
        let near = |a: &str, b: &str| matches!((a, b), ("jazz 1", "jazz 2") | ("folk 2", "folk 1"));
        let of = sides(&["jazz 1", "folk 1", "jazz 2", "folk 2", "alone"], near);
        assert_eq!((of["jazz 2"], of["folk 2"], of["alone"]), ("jazz 1", "folk 1", "alone"));

        let side = |n: &u32| (*n < 90).then_some(n / 10);
        let list = vec![1, 2, 3, 4, 11, 90, 91, 5, 12];
        assert_eq!(vary(list, 5, 2, side), [1, 2, 11, 90, 91, 3, 4, 5, 12], "what is over comes later");
        assert_eq!(vary(vec![1, 2, 3], 3, 1, side), [1, 2, 3], "one side alone fills it");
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
