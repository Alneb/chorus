//! Lists in any order: songs, albums and artists under any combination of filters, sorted by any
//! of [`ListSort`], for adapters whose apps ask that way (chorus-jellyfin).
//!
//! A list's order is worked out once and kept ([`Lists`]) until something of the user's or the
//! library changes, so an app that scrolls ten thousand songs a page at a time costs one sort and
//! then only its pages' rows. The key is the one [`PersonalCache`](crate::per_user::PersonalCache)
//! uses: the user's newest change and the library generation, two single-row index reads.
//! A random order is never kept: each request for one gets its own.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};
use std::sync::{Arc, Mutex, PoisonError};

use chorus_domain::id::{ArtistId, Id, ReleaseId, TrackId, UserId};
use chorus_domain::key::{KeyKind, sort_key};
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
    pub song_plays: PlayCounts,
    pub album_plays: PlayCounts,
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

/// The lists' caches, one per adapter.
#[derive(Debug, Default)]
pub struct Lists {
    marks: Kept<UserId, Marks>,
    orders: Kept<(UserId, ListKind, ListWish), Vec<i64>>,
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
        let (personal, songs, albums) = tokio::try_join!(
            svc.store.personal(user),
            svc.store.play_counts(user, false),
            svc.store.play_counts(user, true)
        )?;
        let marks = Arc::new(Marks { personal, song_plays: songs, album_plays: albums });
        keep(&self.marks, user, at, &marks);
        Ok(marks)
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
            ListKind::Artists { leads } => svc.store.artist_facts(leads, wish.scope.genres.as_ref()).await?,
        };
        let ids = Arc::new(ordered(facts, kind, wish, &marks));
        if !wish.sorts.iter().any(|(s, _)| *s == ListSort::Random) {
            keep(&self.orders, key, at, &ids);
        }
        Ok(ids)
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
    let key = |s: &Option<String>| s.as_deref().map(|s| sort_key(s, KeyKind::Text)).filter(|s| !s.is_empty());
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
        let marks = Marks { song_plays: [(3, (5, UnixMs(9)))].into(), ..Marks::default() };
        let of = |w: &ListWish| ordered(some(), ListKind::Songs, w, &marks);
        assert_eq!(of(&wish(&[(ListSort::Name, false)])), [2, 3, 1], "accents and case don't count");
        assert_eq!(of(&wish(&[(ListSort::Name, true)])), [1, 3, 2]);
        assert_eq!(of(&wish(&[(ListSort::Number, false), (ListSort::Name, true)])), [3, 2, 1]);
        assert_eq!(of(&wish(&[(ListSort::Plays, true)])), [3, 1, 2], "then by id");
        assert_eq!(of(&wish(&[(ListSort::Random, false)])).len(), 3);
    }

    #[test]
    fn filters_leave_out_what_they_say() {
        let marks = Marks { song_plays: [(3, (5, UnixMs(9)))].into(), ..Marks::default() };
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
