//! A year of listening told as a story, after Spotify's Wrapped (`GET /api/wrapped`).
//!
//! It counts from 1 January to 15 November and comes out on 1 December, like theirs. Everything is worked out from the
//! person's own listens; nothing compares them with anybody else, so the listening age and the personality are measured
//! in themselves and not against others.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use chorus_domain::entity::{Artist, Recording};
use chorus_domain::id::{Id, UserId};
use chorus_domain::time::UnixMs;
use chorus_store::{ArtistRow, SongFacts, Told, TrackRow};
use chorus_wire::wrapped::{Habits, ListeningAge, LongestDay};
use chrono::{DateTime, Datelike, NaiveDate, Timelike};

use crate::error::{Result, ServiceError};
use crate::services::area;

type Song = Id<Recording>;
type Who = Id<Artist>;

/// With fewer plays than this a year has no story.
const ENOUGH: usize = 50;
/// A day needs this many plays to be remarkable for what was played.
const FULL_DAY: usize = 15;
/// The next song of an album follows within this time.
const GOES_ON_MS: i64 = 20 * 60_000;
const DAY_MS: i64 = 86_400_000;

area! {
    /// Years told as stories.
    WrappedYears, wrapped
}

/// How far the person's clock is ahead of UTC, in winter and in summer. Between the two it is an hour wrong for the
/// few days between the change of the clock and the next month.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Clock {
    pub january_minutes: i32,
    pub july_minutes: i32,
}

impl Clock {
    fn here(self, at: UnixMs) -> DateTime<chrono::Utc> {
        let utc = DateTime::from_timestamp_millis(at.0).unwrap_or_default();
        let ahead = if (4..=10).contains(&utc.month()) { self.july_minutes } else { self.january_minutes };
        DateTime::from_timestamp_millis(at.0 + i64::from(ahead) * 60_000).unwrap_or_default()
    }
}

/// One play on the person's clock.
#[derive(Debug, Clone, Copy)]
struct Play {
    at: UnixMs,
    day: NaiveDate,
    hour: u32,
    minute: u32,
    song: Song,
    artist: Who,
}

/// The story with ids, before names and pictures are put to them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Story {
    pub until: NaiveDate,
    pub plays: u32,
    pub minutes: u32,
    pub days: Vec<u32>,
    pub longest: Option<LongestDay>,
    /// Its track, the date and `HH:MM`.
    pub first: Option<(i64, String, String)>,
    /// Tracks and plays.
    pub songs: Vec<(i64, u32)>,
    pub artists: Vec<(Who, u32, Vec<u32>)>,
    pub remarkable: Vec<(NaiveDate, Why)>,
    pub personality: Option<(&'static str, Habits, Option<Habits>)>,
    pub age: Option<ListeningAge>,
    pub night: Option<Part>,
    pub morning: Option<Part>,
    /// The artist, the plays, and the last day.
    pub got_away: Option<(Who, u32, NaiveDate)>,
    /// The track, this year's plays, and the last day before.
    pub came_back: Vec<(i64, u32, NaiveDate)>,
    pub years: Vec<(i32, Who, u32)>,
    /// Tracks.
    pub most_played: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    OneArtist { artist: Who, plays: u32, of: u32 },
    NewArtists(u32),
    Old(i32),
    Unusual(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub plays: u32,
    pub artists: Vec<Who>,
    pub theirs: u32,
}

/// The first and the last day that count.
fn span(year: u16) -> Option<(NaiveDate, NaiveDate)> {
    let y = i32::from(year);
    Some((NaiveDate::from_ymd_opt(y, 1, 1)?, NaiveDate::from_ymd_opt(y, 11, 15)?))
}

/// From 1 December of its year on.
fn is_out(year: u16, today: NaiveDate) -> bool {
    NaiveDate::from_ymd_opt(i32::from(year), 12, 1).is_some_and(|out| today >= out)
}

impl WrappedYears<'_> {
    /// The story of `year`; `None` when too little was played.
    ///
    /// # Errors
    /// The year's story isn't out yet, or the listens couldn't be read.
    pub async fn story(&self, user: UserId, year: u16, clock: Clock, now: UnixMs) -> Result<Option<Story>> {
        let today = clock.here(now).date_naive();
        let Some((from, until)) = span(year).filter(|_| is_out(year, today)) else {
            return Err(ServiceError::Refused(format!("the story of {year} comes out on 1 December")));
        };
        // A day more on both ends: the clock decides below.
        let end = until.and_hms_opt(0, 0, 0).map_or(0, |d| d.and_utc().timestamp_millis()) + 2 * DAY_MS;
        let plays: Vec<Play> = self
            .store
            .listens_told(user, UnixMs(end))
            .await?
            .into_iter()
            .map(|t| on_clock(t, clock))
            .filter(|p| p.day <= until)
            .collect();
        let since = from.with_year(from.year() - 1).unwrap_or(from);
        let lately: HashSet<Song> = plays.iter().filter(|p| p.day >= since).map(|p| p.song).collect();
        let facts = self.store.facts_of_songs(&lately.into_iter().collect::<Vec<_>>()).await?;
        // Sorting a hundred thousand plays in a few ways: not on the thread that serves everybody.
        let told = tokio::task::spawn_blocking(move || tell(&plays, &facts, (from, until))).await;
        told.map_err(|e| ServiceError::Refused(e.to_string()))
    }
}

/// The rows of everything a story names.
#[derive(Debug, Default)]
pub struct Named {
    pub tracks: HashMap<i64, TrackRow>,
    pub artists: HashMap<Who, ArtistRow>,
}

impl WrappedYears<'_> {
    /// Names and pictures for what `story` holds.
    pub async fn named(&self, s: &Story) -> Result<Named> {
        let mut tracks: Vec<i64> = s.first.iter().map(|f| f.0).collect();
        tracks.extend(s.songs.iter().map(|x| x.0));
        tracks.extend(s.came_back.iter().map(|x| x.0));
        tracks.extend(&s.most_played);
        let mut artists: Vec<i64> = s.artists.iter().map(|x| x.0.raw()).collect();
        artists.extend(s.remarkable.iter().filter_map(|(_, why)| match why {
            Why::OneArtist { artist, .. } => Some(artist.raw()),
            _ => None,
        }));
        artists.extend([&s.night, &s.morning].into_iter().flatten().flat_map(|p| p.artists.iter().map(|a| a.raw())));
        artists.extend(s.got_away.iter().map(|x| x.0.raw()));
        artists.extend(s.years.iter().map(|x| x.1.raw()));
        for ids in [&mut tracks, &mut artists] {
            ids.sort_unstable();
            ids.dedup();
        }
        let tracks = self.store.track_rows(&tracks).await?;
        let artists = self.store.artist_rows(&artists).await?;
        Ok(Named {
            tracks: tracks.into_iter().map(|t| (t.id.raw(), t)).collect(),
            artists: artists.into_iter().map(|a| (a.id, a)).collect(),
        })
    }
}

fn on_clock(t: Told, clock: Clock) -> Play {
    let here = clock.here(t.at);
    Play { at: t.at, day: here.date_naive(), hour: here.hour(), minute: here.minute(), song: t.song, artist: t.artist }
}

type Facts = HashMap<Song, SongFacts>;

/// How often each comes, the most first; of equals the one that came first.
fn most<K: Eq + Hash + Copy>(all: impl Iterator<Item = K>) -> Vec<(K, u32)> {
    let mut counted: HashMap<K, (u32, usize)> = HashMap::new();
    for (i, k) in all.enumerate() {
        counted.entry(k).or_insert((0, i)).0 += 1;
    }
    let mut sorted: Vec<_> = counted.into_iter().collect();
    sorted.sort_unstable_by_key(|(_, (n, first))| (std::cmp::Reverse(*n), *first));
    sorted.into_iter().map(|(k, (n, _))| (k, n)).collect()
}

fn small(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[expect(clippy::cast_precision_loss, reason = "a share to show")]
fn share(some: usize, all: usize) -> f32 {
    if all == 0 { 0.0 } else { some as f32 / all as f32 }
}

fn tell(plays: &[Play], facts: &Facts, (from, until): (NaiveDate, NaiveDate)) -> Option<Story> {
    let begins = plays.partition_point(|p| p.day < from);
    let (before, year) = plays.split_at(begins);
    if year.len() < ENOUGH {
        return None;
    }
    let days: Vec<&[Play]> = year.chunk_by(|a, b| a.day == b.day).collect();
    let first_heard = first_heard(plays);
    let last_year = {
        let since = from.with_year(from.year() - 1).unwrap_or(from);
        &before[before.partition_point(|p| p.day < since)..]
    };
    let was = |of: &[Play]| (of.len() >= ENOUGH).then(|| habits(of, facts, &first_heard));
    let is = habits(year, facts, &first_heard);
    let middle = |of: &[Play], y: i32| middle_year(of, facts).map(|m| (m, age(y, m)));
    let by_artist = most(year.iter().map(|p| p.artist));
    let songs: Vec<(i64, u32)> =
        most(year.iter().map(|p| p.song)).into_iter().filter_map(|(s, n)| Some((facts.get(&s)?.track, n))).collect();
    let minutes =
        |of: &[Play]| of.iter().filter_map(|p| facts.get(&p.song)).map(|f| f.duration_ms).sum::<u64>() / 60_000;
    let whole = |m: u64| u32::try_from(m).unwrap_or(u32::MAX);
    let first = year[0];
    Some(Story {
        until,
        plays: small(year.len()),
        minutes: whole(minutes(year)),
        days: per_day(&days, from, until),
        longest: days
            .iter()
            .max_by_key(|d| minutes(d))
            .map(|d| LongestDay { date: d[0].day.to_string(), minutes: whole(minutes(d)) }),
        first: facts
            .get(&first.song)
            .map(|f| (f.track, first.day.to_string(), format!("{:02}:{:02}", first.hour, first.minute))),
        artists: by_artist.iter().take(5).map(|(a, n)| (*a, *n, by_month(year, *a, until))).collect(),
        remarkable: remarkable(&days, year, facts, &first_heard),
        personality: Some((name_of(is), is, was(last_year))),
        age: middle(year, from.year()).map(|(middle_year, age)| ListeningAge {
            age,
            middle_year,
            was: middle(last_year, from.year() - 1).map(|(_, age)| age),
        }),
        night: part(year, 0..5),
        morning: part(year, 6..11),
        got_away: got_away(year, &by_artist, until),
        came_back: came_back(before, year, facts),
        years: years(plays),
        most_played: songs.iter().take(100).map(|(t, _)| *t).collect(),
        songs: songs.into_iter().take(5).collect(),
    })
}

/// When each artist was first heard of all.
fn first_heard(plays: &[Play]) -> HashMap<Who, UnixMs> {
    let mut first = HashMap::new();
    for p in plays {
        first.entry(p.artist).or_insert(p.at);
    }
    first
}

fn per_day(days: &[&[Play]], from: NaiveDate, until: NaiveDate) -> Vec<u32> {
    let place = |day: NaiveDate| usize::try_from((day - from).num_days()).unwrap_or(0);
    let mut all = vec![0; place(until) + 1];
    for d in days {
        if let Some(slot) = all.get_mut(place(d[0].day)) {
            *slot = small(d.len());
        }
    }
    all
}

fn by_month(year: &[Play], artist: Who, until: NaiveDate) -> Vec<u32> {
    let theirs = |month| year.iter().filter(|p| p.artist == artist && p.day.month() == month).count();
    (1..=until.month()).map(|m| small(theirs(m))).collect()
}

fn habits(plays: &[Play], facts: &Facts, first_heard: &HashMap<Who, UnixMs>) -> Habits {
    let Some(first) = plays.first() else { return Habits::default() };
    let new = plays.iter().filter(|p| first_heard.get(&p.artist).is_some_and(|at| *at >= first.at)).count();
    let often = most(plays.iter().map(|p| p.song));
    let rare: u32 = often.iter().filter(|(_, n)| *n < 5).map(|(_, n)| n).sum();
    let ages: Vec<i32> = plays.iter().filter_map(|p| Some(p.day.year() - facts.get(&p.song)?.year?)).collect();
    let album = |p: &Play| facts.get(&p.song).map(|f| f.album);
    let on = plays
        .windows(2)
        .filter(|w| w[1].at.0 - w[0].at.0 < GOES_ON_MS && w[0].song != w[1].song)
        .filter(|w| album(&w[0]).is_some() && album(&w[0]) == album(&w[1]))
        .count();
    Habits {
        new_artists: share(new, plays.len()),
        variety: share(usize::try_from(rare).unwrap_or(0), plays.len()),
        new_releases: share(ages.iter().filter(|a| **a <= 3).count(), ages.len()),
        albums: share(on, plays.len()),
    }
}

/// Sixteen names, one for each way to answer the four questions.
fn name_of(h: Habits) -> &'static str {
    const NAMES: [&str; 16] = [
        "The Loyalist",
        "The Keeper",
        "The Looper",
        "The Superfan",
        "The Jukebox",
        "The Librarian",
        "The Curator",
        "The Regular",
        "The Treasure Hunter",
        "The Time Traveller",
        "The Trendsetter",
        "The Discoverer",
        "The Crate Digger",
        "The Archaeologist",
        "The Radar",
        "The Scout",
    ];
    let place = usize::from(h.new_artists >= 0.25) * 8
        + usize::from(h.variety >= 0.5) * 4
        + usize::from(h.new_releases >= 0.25) * 2
        + usize::from(h.albums >= 0.15);
    NAMES[place]
}

/// Half of the plays came out then or later. With few songs whose year is known there is none.
fn middle_year(plays: &[Play], facts: &Facts) -> Option<i32> {
    let mut years: Vec<i32> = plays.iter().filter_map(|p| facts.get(&p.song)?.year).collect();
    years.sort_unstable();
    (years.len() >= ENOUGH).then(|| years[years.len() / 2])
}

fn age(year: i32, middle: i32) -> u32 {
    u32::try_from(year - middle + 18).unwrap_or(18)
}

fn part(year: &[Play], hours: std::ops::Range<u32>) -> Option<Part> {
    let by = most(year.iter().filter(|p| hours.contains(&p.hour)).map(|p| p.artist));
    let plays: u32 = by.iter().map(|(_, n)| n).sum();
    let theirs = by.first()?.1;
    (plays >= 20).then(|| Part { plays, artists: by.iter().take(3).map(|(a, _)| *a).collect(), theirs })
}

/// One of the year's favourites that wasn't played for its last three months.
fn got_away(year: &[Play], by_artist: &[(Who, u32)], until: NaiveDate) -> Option<(Who, u32, NaiveDate)> {
    by_artist.iter().take(60).filter(|(_, n)| *n >= 25).find_map(|(artist, n)| {
        let last = year.iter().rev().find(|p| p.artist == *artist)?.day;
        ((until - last).num_days() >= 90).then_some((*artist, *n, last))
    })
}

fn came_back(before: &[Play], year: &[Play], facts: &Facts) -> Vec<(i64, u32, NaiveDate)> {
    let mut known: HashMap<Song, (u32, NaiveDate)> = HashMap::new();
    for p in before {
        let k = known.entry(p.song).or_insert((0, p.day));
        *k = (k.0 + 1, p.day);
    }
    let mut again: HashMap<Song, NaiveDate> = HashMap::new();
    for p in year {
        again.entry(p.song).or_insert(p.day);
    }
    let back = most(year.iter().map(|p| p.song)).into_iter().filter(|(_, n)| *n >= 3).filter_map(|(song, n)| {
        let (plays, last) = known.get(&song)?;
        let silent = (*again.get(&song)? - *last).num_days();
        (*plays >= 3 && silent >= 730).then_some((facts.get(&song)?.track, n, *last))
    });
    back.take(3).collect()
}

/// Who was played most in each year with enough plays; the one being told ends where it does.
fn years(plays: &[Play]) -> Vec<(i32, Who, u32)> {
    plays
        .chunk_by(|a, b| a.day.year() == b.day.year())
        .filter(|y| y.len() >= ENOUGH)
        .filter_map(|y| most(y.iter().map(|p| p.artist)).first().map(|(a, n)| (y[0].day.year(), *a, *n)))
        .collect()
}

/// The genres of a day's plays, three of each song. "Music" says nothing.
fn genres<'a>(day: &'a [Play], facts: &'a Facts) -> impl Iterator<Item = &'a str> {
    day.iter()
        .filter_map(move |p| facts.get(&p.song))
        .flat_map(|f| f.genres.iter().take(3).map(String::as_str))
        .filter(|g| !g.eq_ignore_ascii_case("music"))
}

/// The days worth telling, each for another reason and none twice.
fn remarkable(
    days: &[&[Play]],
    year: &[Play],
    facts: &Facts,
    first_heard: &HashMap<Who, UnixMs>,
) -> Vec<(NaiveDate, Why)> {
    let full: Vec<&[Play]> = days.iter().copied().filter(|d| d.len() >= FULL_DAY).collect();
    let mut told: Vec<(NaiveDate, Why)> = Vec::new();

    // Mostly one artist: the more plays the better, but at least half of the day.
    let one = |d: &&[Play]| most(d.iter().map(|p| p.artist)).first().copied().map_or((0, None), |(a, n)| (n, Some(a)));
    let best = full.iter().filter(|d| one(d).0 * 2 >= small(d.len())).max_by_key(|d| one(d).0);
    told.extend(best.and_then(|d| {
        let (plays, artist) = one(d);
        Some((d[0].day, Why::OneArtist { artist: artist?, plays, of: small(d.len()) }))
    }));

    let new = |d: &[Play]| {
        let theirs = d.iter().filter(|p| first_heard.get(&p.artist) == Some(&p.at)).map(|p| p.artist);
        small(theirs.collect::<HashSet<_>>().len())
    };
    let taken = told_days(&told);
    let best = days.iter().filter(|d| !taken.contains(&d[0].day)).max_by_key(|d| new(d));
    told.extend(best.map(|d| (d[0].day, new(d))).filter(|(_, n)| *n >= 5).map(|(day, n)| (day, Why::NewArtists(n))));

    let average = |d: &[Play]| {
        let years: Vec<i32> = d.iter().filter_map(|p| facts.get(&p.song)?.year).collect();
        (years.len() >= FULL_DAY).then(|| years.iter().sum::<i32>() / i32::try_from(years.len()).unwrap_or(1))
    };
    let taken = told_days(&told);
    let oldest = full
        .iter()
        .filter(|d| !taken.contains(&d[0].day))
        .filter_map(|d| Some((average(d)?, d[0].day)))
        .min_by_key(|(y, _)| *y);
    told.extend(oldest.map(|(y, day)| (day, Why::Old(y))));

    let taken = told_days(&told);
    told.extend(unusual(&full, year, facts, &taken));
    told
}

fn told_days(told: &[(NaiveDate, Why)]) -> Vec<NaiveDate> {
    told.iter().map(|(d, _)| *d).collect()
}

/// The day whose genres are the rarest of the year, and its first three of them.
#[expect(clippy::cast_precision_loss, reason = "only compared")]
fn unusual(full: &[&[Play]], year: &[Play], facts: &Facts, taken: &[NaiveDate]) -> Option<(NaiveDate, Why)> {
    let mut often: HashMap<&str, u32> = HashMap::new();
    for g in genres(year, facts) {
        *often.entry(g).or_default() += 1;
    }
    let all: u32 = often.values().sum();
    let rare = |d: &[Play]| {
        let each: Vec<f64> = genres(d, facts).map(|g| (f64::from(all) / f64::from(often[g])).ln()).collect();
        if each.len() < FULL_DAY { 0.0 } else { each.iter().sum::<f64>() / each.len() as f64 }
    };
    let day = full
        .iter()
        .filter(|d| !taken.contains(&d[0].day))
        .max_by(|a, b| rare(a).total_cmp(&rare(b)))
        .filter(|d| rare(d) > 0.0)?;
    let names = most(genres(day, facts)).into_iter().take(3).map(|(g, _)| g.to_owned()).collect();
    Some((day[0].day, Why::Unusual(names)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    /// `n` plays of `song` by `artist` from that hour on, a minute apart.
    fn heard(on: &str, hour: u32, song: i64, artist: i64, n: u32) -> Vec<Play> {
        let at = |m: u32| day(on).and_hms_opt(hour, m, 0).unwrap().and_utc().timestamp_millis();
        let play = |m| Told { at: UnixMs(at(m)), song: Id::from_raw(song), artist: Id::from_raw(artist) };
        (0..n).map(|m| on_clock(play(m), Clock::default())).collect()
    }

    fn facts(all: &[(i64, i32, &str)]) -> Facts {
        let one = |(song, year, genre): &(i64, i32, &str)| {
            let known = SongFacts {
                track: song * 10,
                album: *song,
                year: Some(*year),
                duration_ms: 180_000,
                genres: vec!["Music".to_owned(), (*genre).to_owned()],
            };
            (Id::from_raw(*song), known)
        };
        all.iter().map(one).collect()
    }

    const YEAR: (&str, &str) = ("2026-01-01", "2026-11-15");

    fn story(plays: &[Play], facts: &Facts) -> Option<Story> {
        tell(plays, facts, (day(YEAR.0), day(YEAR.1)))
    }

    #[test]
    fn a_year_is_told_from_its_plays_and_the_years_before() {
        let facts = facts(&[(1, 1978, "rock"), (2, 2025, "jazz"), (3, 2024, "pop"), (4, 2023, "folk")]);
        let plays: Vec<Play> = [
            heard("2023-05-01", 12, 3, 30, 5),
            heard("2025-03-01", 12, 1, 10, 55),
            heard("2026-01-01", 1, 2, 20, 1),
            heard("2026-02-10", 9, 1, 10, 30),
            heard("2026-03-10", 3, 2, 20, 40),
            heard("2026-10-01", 18, 3, 30, 6),
            heard("2026-11-14", 18, 1, 10, 4),
        ]
        .concat();
        let s = story(&plays, &facts).unwrap();
        assert_eq!((s.plays, s.minutes, s.days.len()), (81, 243, 319));
        assert_eq!((s.days[0], s.days[317]), (1, 4));
        assert_eq!(s.first, Some((20, "2026-01-01".into(), "01:00".into())));
        assert_eq!(s.songs, [(20, 41), (10, 34), (30, 6)]);
        assert_eq!(s.artists[0].0, Id::from_raw(20));
        assert_eq!(s.artists[0].2[..3], [1, 0, 40]);
        assert_eq!(s.got_away, Some((Id::from_raw(20), 41, day("2026-03-10"))), "not since March");
        assert_eq!(s.came_back, [(30, 6, day("2023-05-01"))], "silent for three years");
        assert_eq!(s.age.map(|a| (a.age, a.middle_year, a.was)), Some((19, 2025, Some(65))));
        let night = s.night.unwrap();
        assert_eq!((night.plays, night.theirs), (41, 41));
        assert_eq!(s.morning.unwrap().artists, [Id::from_raw(10)]);
        assert_eq!(s.years, [(2025, Id::from_raw(10), 55), (2026, Id::from_raw(20), 41)]);
        assert_eq!(
            s.remarkable,
            [
                (day("2026-03-10"), Why::OneArtist { artist: Id::from_raw(20), plays: 40, of: 40 }),
                (day("2026-02-10"), Why::Old(1978)),
            ],
            "no day twice, and one new artist is nothing to tell"
        );
        let (name, is, was) = s.personality.unwrap();
        assert_eq!(name, "The Trendsetter");
        assert!(is.new_artists > 0.5 && is.variety < 0.01 && is.new_releases > 0.5, "{is:?}");
        assert!(was.unwrap().new_releases < 0.01);
    }

    #[test]
    fn a_year_with_little_in_it_has_no_story() {
        assert_eq!(story(&heard("2026-02-10", 9, 1, 10, 49), &facts(&[(1, 1978, "rock")])), None);
        assert_eq!(story(&[], &Facts::new()), None);
    }

    #[test]
    fn a_story_comes_out_in_december() {
        assert!(!is_out(2026, day("2026-11-30")));
        assert!(is_out(2026, day("2026-12-01")));
        assert!(is_out(2025, day("2026-01-01")));
    }

    #[test]
    fn the_clock_follows_the_summer() {
        let madrid = Clock { january_minutes: 60, july_minutes: 120 };
        let hour =
            |on: &str| madrid.here(UnixMs(day(on).and_hms_opt(12, 0, 0).unwrap().and_utc().timestamp_millis())).hour();
        assert_eq!((hour("2026-01-10"), hour("2026-07-10")), (13, 14));
    }

    #[test]
    fn an_album_played_through_counts_as_one() {
        let mut facts = facts(&[(1, 2000, "rock"), (2, 2000, "rock"), (3, 2000, "rock")]);
        facts.get_mut(&Id::from_raw(2)).unwrap().album = 1;
        let plays = [heard("2026-01-01", 1, 1, 1, 1), heard("2026-01-01", 1, 2, 1, 1), heard("2026-01-01", 1, 3, 1, 1)];
        let h = habits(&plays.concat(), &facts, &HashMap::new());
        assert!((h.albums - 1.0 / 3.0).abs() < 0.01, "{h:?}");
        assert_eq!(name_of(Habits::default()), "The Loyalist");
        assert_eq!(name_of(Habits { new_artists: 0.27, variety: 0.64, new_releases: 0.39, albums: 0.2 }), "The Scout");
    }
}
