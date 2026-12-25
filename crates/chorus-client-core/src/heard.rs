//! What a home screen says of what was played: the last albums, the week, what was on most this month, and
//! favourites nobody has put on for long. Asked of the server and kept beside the mirror, so the screen is
//! there at once, and without the server too.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chorus_domain::time::UnixMs;
use chorus_wire::plays::{HeardAlbum, HeardSong};
use serde::{Deserialize, Serialize};

use crate::api::{Api, Failure};
use crate::cover::write_atomically;

const MINUTE: i64 = 60_000;
const DAY: i64 = 86_400_000;
/// An album not played for this long is missed.
const MISSED_AFTER: i64 = 182 * DAY;
/// Played this often, an album is a favourite.
const FAVOURITE: u32 = 3;
const SHELF: usize = 24;
/// The most listens the server answers at once.
const LISTENS: u32 = 500;
/// The newest of them, asked for to join those already known.
const NEWEST: u32 = 30;
/// All of it is asked for again after this long: a listen may have been taken out or brought in from elsewhere.
const WHOLE_EVERY: i64 = DAY;
const WEEKDAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Heard {
    /// The last albums played.
    pub recent: Vec<HeardAlbum>,
    /// The albums and songs played most in the last 30 days.
    pub month: Vec<HeardAlbum>,
    pub songs: Vec<HeardSong>,
    /// Favourites not played for half a year.
    pub missed: Vec<HeardAlbum>,
    /// When something of whom was played, newest first.
    lately: Vec<(UnixMs, String)>,
    /// When all of it was asked for last.
    whole: Option<UnixMs>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Week {
    /// The last seven days, today last.
    pub days: Vec<Day>,
    pub songs: u32,
    /// The artist played most.
    pub mostly: Option<String>,
    /// There may have been more than the server answered.
    pub more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Day {
    pub name: String,
    pub songs: u32,
}

/// What the server knows of it now. `before`: what it said last, so that little is asked for after each song.
pub async fn read(api: &Api, before: &Heard, now: UnixMs) -> Result<Heard, Failure> {
    if before.whole.is_none_or(|at| !(0..WHOLE_EVERY).contains(&(now.0 - at.0))) {
        return Box::pin(whole(api, now)).await;
    }
    let (recent, month, songs, newest) = tokio::try_join!(
        albums(api, false, None, 6),
        albums(api, true, Some(30), 24),
        api.heard_songs(true, Some(30), 50),
        api.listens(None, Some(NEWEST)),
    )?;
    let Some(lately) = joined(&before.lately, newest.into_iter().map(|l| (l.at, l.artist)).collect()) else {
        return Box::pin(whole(api, now)).await;
    };
    Ok(Heard { recent, month, songs, missed: before.missed.clone(), lately, whole: before.whole })
}

/// The albums played. Those are the library's, which a guest is refused; the songs and the week are told to everybody.
async fn albums(api: &Api, most: bool, days: Option<u32>, limit: u32) -> Result<Vec<HeardAlbum>, Failure> {
    match api.heard_albums(most, days, limit).await {
        Err(Failure::Status { status, .. }) if status == reqwest::StatusCode::FORBIDDEN => Ok(Vec::new()),
        said => said,
    }
}

/// The newest listens before those known from earlier; `None` when some between them are missing.
fn joined(known: &[(UnixMs, String)], newest: Vec<(UnixMs, String)>) -> Option<Vec<(UnixMs, String)>> {
    let size = |n: u32| usize::try_from(n).unwrap_or(usize::MAX);
    if newest.len() < size(NEWEST) {
        return Some(newest);
    }
    let from = newest.last()?.0;
    if known.first()?.0 < from {
        return None;
    }
    let older = known.iter().filter(|(at, _)| *at < from).cloned();
    Some(newest.into_iter().chain(older).take(size(LISTENS)).collect())
}

async fn whole(api: &Api, now: UnixMs) -> Result<Heard, Failure> {
    let (recent, month, songs, ever, listens) = tokio::try_join!(
        albums(api, false, None, 6),
        albums(api, true, Some(30), 24),
        api.heard_songs(true, Some(30), 50),
        albums(api, true, None, 200),
        api.listens(None, Some(LISTENS)),
    )?;
    let lately = listens.into_iter().map(|l| (l.at, l.artist)).collect();
    Ok(Heard { recent, month, songs, missed: missed(ever, now), lately, whole: Some(now) })
}

impl Heard {
    /// What [`Self::keep`] left for this mirror; nothing when it can't be read.
    pub fn kept(mirror: &Path) -> Self {
        let read = std::fs::read(beside(mirror)).ok();
        read.and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    pub fn keep(&self, mirror: &Path) -> std::io::Result<()> {
        write_atomically(&beside(mirror), &serde_json::to_vec(self)?)
    }

    /// The last seven days on a clock so far ahead of UTC; `None` when nothing was played in them.
    pub fn week(&self, now: UnixMs, utc_offset_minutes: i32) -> Option<Week> {
        let day = |at: UnixMs| (at.0 + i64::from(utc_offset_minutes) * MINUTE).div_euclid(DAY);
        let first = day(now) - 6;
        let mut days: Vec<Day> = (first..first + 7).map(|d| Day { name: weekday(d).to_owned(), songs: 0 }).collect();
        let mut artists: BTreeMap<&str, u32> = BTreeMap::new();
        let mut songs = 0;
        for (at, artist) in &self.lately {
            let Some(d) = usize::try_from(day(*at) - first).ok().and_then(|i| days.get_mut(i)) else { continue };
            d.songs += 1;
            songs += 1;
            *artists.entry(artist).or_default() += 1;
        }
        let mostly = artists.iter().rev().max_by_key(|(_, n)| **n).map(|(a, _)| (*a).to_owned());
        let full = self.lately.len() >= usize::try_from(LISTENS).unwrap_or(usize::MAX);
        let more = full && self.lately.iter().all(|(at, _)| day(*at) >= first);
        (songs > 0).then_some(Week { days, songs, mostly, more })
    }
}

/// `day`: days since 1970-01-01, a Thursday.
fn weekday(day: i64) -> &'static str {
    usize::try_from(day.rem_euclid(7)).ok().and_then(|i| WEEKDAYS.get(i)).copied().unwrap_or_default()
}

fn missed(ever: Vec<HeardAlbum>, now: UnixMs) -> Vec<HeardAlbum> {
    let long_ago = |h: &HeardAlbum| h.plays >= FAVOURITE && h.last_at.0 < now.0 - MISSED_AFTER;
    ever.into_iter().filter(long_ago).take(SHELF).collect()
}

fn beside(mirror: &Path) -> PathBuf {
    mirror.with_extension("heard.json")
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;
    use chorus_wire::library::AlbumDto;

    use super::*;

    /// 2026-12-22, a Tuesday, 00:30 UTC.
    const NOW: UnixMs = UnixMs(1_797_899_400_000);

    fn heard(ago_days: i64, plays: u32) -> HeardAlbum {
        let album = AlbumDto {
            id: Uid::from_u128(1),
            name: "Untrue".into(),
            artist: "Burial".into(),
            artist_id: None,
            year: None,
            track_count: 1,
            duration_ms: 1,
            cover_url: None,
            files: None,
        };
        HeardAlbum { album, plays, last_at: UnixMs(NOW.0 - ago_days * DAY) }
    }

    fn lately(listens: &[(i64, &str)]) -> Heard {
        let lately = listens.iter().map(|(ago_ms, artist)| (UnixMs(NOW.0 - ago_ms), (*artist).to_owned()));
        Heard { lately: lately.collect(), ..Heard::default() }
    }

    #[test]
    fn a_week_is_counted_on_the_persons_own_clock() {
        let h = lately(&[(0, "Burial"), (60 * MINUTE, "Can"), (61 * MINUTE, "Can"), (8 * DAY, "Neu!")]);
        let week = h.week(NOW, 0).unwrap();
        let days = |w: &Week| w.days.iter().map(|d| (d.name.clone(), d.songs)).collect::<Vec<_>>();
        assert_eq!(days(&week).last(), Some(&("Tue".to_owned(), 1)), "the others were played before midnight");
        assert_eq!((week.songs, week.mostly.as_deref(), week.more), (3, Some("Can"), false));
        let east = h.week(NOW, 120).unwrap();
        assert_eq!(days(&east).last(), Some(&("Tue".to_owned(), 3)));
        let west = h.week(NOW, -60).unwrap();
        assert_eq!(days(&west).last(), Some(&("Mon".to_owned(), 3)));
        assert_eq!(lately(&[(8 * DAY, "Neu!")]).week(NOW, 0), None);
    }

    #[test]
    fn the_newest_listens_join_those_already_known() {
        let at = |minutes: std::ops::Range<i64>| minutes.map(|m| (UnixMs(NOW.0 - m * MINUTE), "Can".to_owned()));
        let newest: Vec<_> = at(0..30).collect();
        let all: Vec<_> = at(0..50).collect();
        assert_eq!(joined(&all[10..], newest.clone()).as_ref(), Some(&all), "each one once");
        assert_eq!(joined(&at(40..50).collect::<Vec<_>>(), newest.clone()), None, "some are missing between them");
        assert_eq!(joined(&[], newest), None);
        let few: Vec<_> = at(0..3).collect();
        assert_eq!(joined(&all, few.clone()), Some(few), "the server has no more");
    }

    #[test]
    fn only_favourites_nobody_put_on_for_long_are_missed() {
        let of = |h: Vec<HeardAlbum>| missed(h, NOW).len();
        assert_eq!([of(vec![heard(200, 3)]), of(vec![heard(200, 2)]), of(vec![heard(100, 9)])], [1, 0, 0]);
    }

    #[test]
    fn it_is_read_back_and_a_broken_file_is_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mirror = dir.path().join("someone.db");
        assert_eq!(Heard::kept(&mirror), Heard::default());
        let h = Heard { recent: vec![heard(1, 1)], ..lately(&[(0, "Can")]) };
        h.keep(&mirror).unwrap();
        assert_eq!(Heard::kept(&mirror), h);
        std::fs::write(beside(&mirror), "{").unwrap();
        assert_eq!(Heard::kept(&mirror), Heard::default());
    }
}
