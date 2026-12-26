//! Lists in any order: songs, albums and artists under any combination of filters, sorted by any
//! of [`ListSort`], for adapters whose apps ask that way (chorus-jellyfin).
//!
//! A list's order is worked out once and kept ([`Lists`]) until something of the user's or the
//! library changes, so an app that scrolls ten thousand songs a page at a time costs one sort and
//! then only its pages' rows. The key is the one [`PersonalCache`](crate::per_user::PersonalCache)
//! uses: the user's newest change and the library generation, two single-row index reads.
//! A random order isn't kept there: each request for one gets its own, unless it is a page of a list
//! somebody goes through. For that a device has a shuffled deck ([`Lists::deal`]).

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use chorus_domain::id::{ArtistId, DeviceId, Id, ReleaseId, TrackId, UserId};
use chorus_domain::key::{KeyKind, sort_key};
use chorus_readings::reading;
use chorus_store::{ListFacts, ListScope, Personal, PlayCounts};

use crate::Services;
use crate::error::Result;

/// What a list holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ListKind {
    Songs,
    Albums,
    /// `leads`: only those an album is by.
    Artists {
        leads: bool,
    },
}

/// One thing a list is ordered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ListSort {
    Name,
    Artist,
    Album,
    /// Disc, then number.
    Disc,
    Number,
    Year,
    Added,
    Length,
    Plays,
    LastPlayed,
    Rating,
    Random,
}

/// A stretch of the alphabet, by sort key ("The Cure" is under C).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct NameRange {
    pub starts_with: Option<String>,
    pub from: Option<String>,
    pub below: Option<String>,
}

/// A list somebody asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct ListWish {
    pub scope: ListScope,
    /// The first decides, the next break ties; `true` turns that one round. Then the row id.
    pub sorts: Vec<(ListSort, bool)>,
    /// Only what the user loves or starred (`false`: only what they don't).
    pub loved: Option<bool>,
    pub played: Option<bool>,
    pub names: NameRange,
    pub years: Vec<i32>,
    pub without: Vec<i64>,
}

/// One user's own marks and plays, as lists show and sort them.
#[derive(Debug, Default)]
pub struct Marks {
    pub personal: Personal,
    pub song_plays: Arc<PlayCounts>,
    pub album_plays: Arc<PlayCounts>,
}

impl Marks {
    fn loved(&self, kind: ListKind, id: i64) -> bool {
        match kind {
            ListKind::Songs => self.personal.tracks.contains_key(&TrackId::from_raw(id)),
            ListKind::Albums => self.personal.albums.contains_key(&ReleaseId::from_raw(id)),
            ListKind::Artists { .. } => self.personal.artists.contains_key(&ArtistId::from_raw(id)),
        }
    }

    fn rating(&self, kind: ListKind, id: i64) -> u8 {
        let stars = match kind {
            ListKind::Songs => self.personal.track_ratings.get(&Id::from_raw(id)),
            ListKind::Albums => self.personal.album_ratings.get(&Id::from_raw(id)),
            ListKind::Artists { .. } => self.personal.artist_ratings.get(&Id::from_raw(id)),
        };
        stars.map_or(0, |s| s.get())
    }

    fn plays(&self, kind: ListKind, id: i64) -> (u32, i64) {
        let of = match kind {
            ListKind::Songs => &self.song_plays,
            ListKind::Albums => &self.album_plays,
            ListKind::Artists { .. } => return (0, 0),
        };
        of.get(&id).map_or((0, 0), |(n, last)| (*n, last.0))
    }
}

/// When the user's marks and the library were read: (newest private change, library generation).
type Stamp = (i64, i64);
type Kept<K, V> = Mutex<HashMap<K, (Stamp, Arc<V>)>>;

/// Orders kept at most; past it they are all dropped (they are cheap to work out again).
const KEPT: usize = 64;

/// How long play counts are good while only the library changed: a scan or a lookup writes all the time, and
/// counting a hundred thousand listens again took every opened album 1.5 s (live server, 2026-12-24).
const COUNTS_GOOD: Duration = Duration::from_secs(10 * 60);

/// A user's plays of each song and of each album, and what they were counted at: their newest change, and when.
#[derive(Debug, Clone)]
struct Counts {
    seq: i64,
    at: Instant,
    songs: Arc<PlayCounts>,
    albums: Arc<PlayCounts>,
}

/// The lists' caches, one per adapter.
#[derive(Debug, Default)]
pub struct Lists {
    marks: Kept<UserId, Marks>,
    counts: Mutex<HashMap<UserId, Counts>>,
    orders: Kept<(UserId, ListKind, ListWish), Vec<i64>>,
    decks: Mutex<HashMap<(DeviceId, ListKind, ListWish), Deck>>,
    pub genres: crate::genres::GenreMemory,
}

/// A deck nobody drew from for this long is forgotten.
const DECK_QUIET: Duration = Duration::from_secs(10 * 60);
/// Pages asked for this close together are one list being scrolled.
const SCROLLING: Duration = Duration::from_secs(2 * 60);

/// A shuffled list, as one device goes through it.
#[derive(Debug)]
struct Deck {
    ids: Arc<Vec<i64>>,
    /// The first card not dealt yet.
    next: usize,
    /// How many were asked for last.
    limit: usize,
    /// The app names its pages by where they start.
    by_index: bool,
    touched: Instant,
}

/// What an app means by asking for the first page of a shuffled list again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirstPage {
    /// A new shuffle: its later pages say where they start (Subsonic).
    ShufflesAnew,
    /// The next cards: some of its apps send every page of a random list as the first (Finamp).
    GoesOn,
}

/// A page of a shuffled list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dealt {
    pub ids: Vec<i64>,
    /// The whole list's length.
    pub total: usize,
}

impl Deck {
    fn new(ids: Arc<Vec<i64>>) -> Self {
        Self { ids, next: 0, limit: 0, by_index: false, touched: Instant::now() }
    }

    /// Where a request's page starts here, or `None` when it wants a new shuffle. A request for the first
    /// page goes on from the last one, and at the end gets what is left, so that a list ends; but one that
    /// comes long after, or asks for less than the one before, isn't scrolling, and gets its full number.
    fn from(&self, start: usize, limit: usize, first: FirstPage) -> Option<usize> {
        if start > 0 {
            return Some(start);
        }
        let short = self.ids.len().saturating_sub(self.next) < limit;
        let anew = first == FirstPage::ShufflesAnew
            || self.by_index
            || limit < self.limit
            || (short && self.touched.elapsed() > SCROLLING);
        (!anew).then_some(self.next)
    }

    fn deal(&mut self, from: usize, limit: usize, by_index: bool) -> Dealt {
        let ids: Vec<i64> = self.ids.iter().skip(from).take(limit).copied().collect();
        (self.next, self.limit, self.by_index, self.touched) =
            ((from + ids.len()).min(self.ids.len()), limit, by_index, Instant::now());
        Dealt { ids, total: self.ids.len() }
    }
}

fn kept<K: std::hash::Hash + Eq, V>(cache: &Kept<K, V>, key: &K, stamp: Stamp) -> Option<Arc<V>> {
    let map = cache.lock().unwrap_or_else(PoisonError::into_inner);
    map.get(key).filter(|(s, _)| *s == stamp).map(|(_, v)| v.clone())
}

fn keep<K: std::hash::Hash + Eq, V>(cache: &Kept<K, V>, key: K, stamp: Stamp, value: &Arc<V>) {
    let mut map = cache.lock().unwrap_or_else(PoisonError::into_inner);
    if map.len() >= KEPT {
        map.clear();
    }
    map.insert(key, (stamp, value.clone()));
}

async fn stamp(svc: Services<'_>, user: UserId) -> Result<Stamp> {
    Ok((svc.store.user_change_seq(user).await?, svc.store.library_generation().await?))
}

impl Lists {
    /// The user's marks and plays, as of now.
    pub async fn marks(&self, svc: Services<'_>, user: UserId) -> Result<Arc<Marks>> {
        let at = stamp(svc, user).await?;
        if let Some(m) = kept(&self.marks, &user, at) {
            return Ok(m);
        }
        let personal = svc.store.personal(user).await?;
        let Counts { songs, albums, .. } = self.counts(svc, user, at.0).await?;
        let marks = Arc::new(Marks { personal, song_plays: songs, album_plays: albums });
        keep(&self.marks, user, at, &marks);
        Ok(marks)
    }

    async fn counts(&self, svc: Services<'_>, user: UserId, seq: i64) -> Result<Counts> {
        let before = self.counts.lock().unwrap_or_else(PoisonError::into_inner).get(&user).cloned();
        if let Some(c) = before.filter(|c| c.seq == seq && c.at.elapsed() < COUNTS_GOOD) {
            return Ok(c);
        }
        let at = Instant::now();
        let songs = svc.store.play_counts(user).await?;
        let albums = svc.store.album_play_counts(&songs).await?;
        let fresh = Counts { seq, at, songs: Arc::new(songs), albums: Arc::new(albums) };
        self.counts.lock().unwrap_or_else(PoisonError::into_inner).insert(user, fresh.clone());
        Ok(fresh)
    }

    /// The whole list `wish` asks for, as row ids in its order.
    pub async fn ids(&self, svc: Services<'_>, user: UserId, kind: ListKind, wish: ListWish) -> Result<Arc<Vec<i64>>> {
        let at = stamp(svc, user).await?;
        let key = (user, kind, wish);
        if let Some(ids) = kept(&self.orders, &key, at) {
            return Ok(ids);
        }
        let marks = self.marks(svc, user).await?;
        let wish = &key.2;
        let facts = match kind {
            ListKind::Songs => svc.store.song_facts(&wish.scope).await?,
            ListKind::Albums => svc.store.album_facts(&wish.scope).await?,
            ListKind::Artists { leads } => svc.store.artist_facts(leads, &wish.scope).await?,
        };
        let ids = Arc::new(ordered(facts, kind, wish, &marks));
        if !wish.sorts.iter().any(|(s, _)| *s == ListSort::Random) {
            keep(&self.orders, key, at, &ids);
        }
        Ok(ids)
    }

    /// `limit` rows of a shuffled list from `start`, without repeats while a device goes through it.
    pub async fn deal(
        &self,
        svc: Services<'_>,
        (user, device): (UserId, DeviceId),
        kind: ListKind,
        wish: ListWish,
        (start, limit): (usize, usize),
        first: FirstPage,
    ) -> Result<Dealt> {
        let key = (device, kind, wish);
        if let Some(dealt) = self.dealt(&key, (start, limit), first) {
            return Ok(dealt);
        }
        let ids = self.ids(svc, user, kind, key.2.clone()).await?;
        let mut deck = Deck::new(ids);
        let dealt = deck.deal(start, limit, start > 0);
        if start > 0 || dealt.ids.len() == limit {
            let mut decks = self.decks.lock().unwrap_or_else(PoisonError::into_inner);
            if decks.len() >= KEPT {
                decks.clear();
            }
            decks.insert(key, deck);
        }
        Ok(dealt)
    }

    /// The page from the device's deck, if it has one that goes on.
    fn dealt(
        &self,
        key: &(DeviceId, ListKind, ListWish),
        (start, limit): (usize, usize),
        first: FirstPage,
    ) -> Option<Dealt> {
        let mut decks = self.decks.lock().unwrap_or_else(PoisonError::into_inner);
        decks.retain(|_, d| d.touched.elapsed() < DECK_QUIET);
        let deck = decks.get_mut(key)?;
        let from = deck.from(start, limit, first)?;
        let dealt = deck.deal(from, limit, start > 0);
        if start == 0 && dealt.ids.len() < limit {
            // The short page that ends the list; the next one is another shuffle.
            decks.remove(key);
        }
        Some(dealt)
    }
}

/// A row with the keys it is compared by.
struct Entry {
    facts: ListFacts,
    name: String,
    artist: String,
    album: String,
    plays: (u32, i64),
    rating: u8,
    dice: u64,
}

fn ordered(facts: Vec<ListFacts>, kind: ListKind, wish: &ListWish, marks: &Marks) -> Vec<i64> {
    let without: HashSet<i64> = wish.without.iter().copied().collect();
    let names = &wish.names;
    let of_name = if matches!(kind, ListKind::Artists { .. }) { KeyKind::Artist } else { KeyKind::Text };
    let key =
        |s: &Option<String>| s.as_deref().map(|s| sort_key(&reading(s, []), KeyKind::Text)).filter(|s| !s.is_empty());
    let (starts, from, below) = (key(&names.starts_with), key(&names.from), key(&names.below));
    let wants = |s: ListSort| wish.sorts.iter().any(|(w, _)| *w == s);
    let (by_artist, by_album, dice) = (wants(ListSort::Artist), wants(ListSort::Album), RandomState::new());
    let mut rows: Vec<Entry> = facts
        .into_iter()
        .filter(|f| !without.contains(&f.id))
        .filter(|f| wish.loved.is_none_or(|w| w == marks.loved(kind, f.id)))
        .filter(|f| wish.played.is_none_or(|w| w == (marks.plays(kind, f.id).0 > 0)))
        .filter(|f| wish.years.is_empty() || f.year.is_some_and(|y| wish.years.iter().any(|w| i64::from(*w) == y)))
        .map(|f| Entry {
            name: sort_key(&f.name, of_name),
            artist: if by_artist { sort_key(&f.artist, KeyKind::Artist) } else { String::new() },
            album: if by_album { sort_key(&f.album, KeyKind::Text) } else { String::new() },
            plays: marks.plays(kind, f.id),
            rating: marks.rating(kind, f.id),
            dice: dice.hash_one(f.id),
            facts: f,
        })
        .filter(|e| starts.as_ref().is_none_or(|s| e.name.starts_with(s.as_str())))
        .filter(|e| from.as_ref().is_none_or(|s| e.name >= *s))
        .filter(|e| below.as_ref().is_none_or(|s| e.name < *s))
        .collect();
    rows.sort_by(|a, b| {
        let by_wish = wish.sorts.iter().fold(Ordering::Equal, |so_far, (sort, turned)| {
            so_far.then_with(|| if *turned { compare(b, a, *sort) } else { compare(a, b, *sort) })
        });
        by_wish.then(a.facts.id.cmp(&b.facts.id))
    });
    rows.into_iter().map(|e| e.facts.id).collect()
}

fn compare(a: &Entry, b: &Entry, by: ListSort) -> Ordering {
    match by {
        ListSort::Name => a.name.cmp(&b.name),
        ListSort::Artist => a.artist.cmp(&b.artist),
        ListSort::Album => a.album.cmp(&b.album),
        ListSort::Disc => a.facts.disc.cmp(&b.facts.disc),
        ListSort::Number => a.facts.number.cmp(&b.facts.number),
        ListSort::Year => a.facts.year.cmp(&b.facts.year),
        ListSort::Added => a.facts.added.cmp(&b.facts.added),
        ListSort::Length => a.facts.duration_ms.cmp(&b.facts.duration_ms),
        ListSort::Plays => a.plays.0.cmp(&b.plays.0),
        ListSort::LastPlayed => a.plays.1.cmp(&b.plays.1),
        ListSort::Rating => a.rating.cmp(&b.rating),
        ListSort::Random => a.dice.cmp(&b.dice),
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::time::UnixMs;

    use super::*;

    fn fact(id: i64, name: &str, year: Option<i64>, number: i64) -> ListFacts {
        ListFacts {
            id,
            name: name.into(),
            artist: String::new(),
            album: String::new(),
            disc: 1,
            number,
            year,
            added: id,
            duration_ms: 0,
        }
    }

    fn some() -> Vec<ListFacts> {
        vec![fact(1, "Zebra", Some(2001), 2), fact(2, "ábaco", None, 1), fact(3, "Bird", Some(1990), 1)]
    }

    fn wish(sorts: &[(ListSort, bool)]) -> ListWish {
        ListWish { sorts: sorts.to_vec(), ..ListWish::default() }
    }

    #[test]
    fn sorts_combine_and_turn_round() {
        let marks = Marks { song_plays: Arc::new([(3, (5, UnixMs(9)))].into()), ..Marks::default() };
        let of = |w: &ListWish| ordered(some(), ListKind::Songs, w, &marks);
        assert_eq!(of(&wish(&[(ListSort::Name, false)])), [2, 3, 1], "accents and case don't count");
        assert_eq!(of(&wish(&[(ListSort::Name, true)])), [1, 3, 2]);
        assert_eq!(of(&wish(&[(ListSort::Number, false), (ListSort::Name, true)])), [3, 2, 1]);
        assert_eq!(of(&wish(&[(ListSort::Plays, true)])), [3, 1, 2], "then by id");
        assert_eq!(of(&wish(&[(ListSort::Random, false)])).len(), 3);
    }

    #[test]
    fn filters_leave_out_what_they_say() {
        let marks = Marks { song_plays: Arc::new([(3, (5, UnixMs(9)))].into()), ..Marks::default() };
        let of = |w: ListWish| ordered(some(), ListKind::Songs, &w, &marks);
        assert_eq!(of(ListWish { played: Some(true), ..ListWish::default() }), [3]);
        assert_eq!(of(ListWish { played: Some(false), without: vec![1], ..ListWish::default() }), [2]);
        assert_eq!(of(ListWish { years: vec![2001], ..ListWish::default() }), [1]);
        assert_eq!(of(ListWish { loved: Some(true), ..ListWish::default() }), [0_i64; 0]);
        let names = NameRange { from: Some("B".into()), below: Some("Z".into()), ..NameRange::default() };
        assert_eq!(of(ListWish { names, ..ListWish::default() }), [3]);
        let names = NameRange { starts_with: Some("A".into()), ..NameRange::default() };
        assert_eq!(of(ListWish { names, ..ListWish::default() }), [2]);
    }
}
