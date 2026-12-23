//! A year or a month of listening told back [G-228]: what it adds up to, what was played most, whom
//! the user met in it, the busiest day and the longest run of days with music.

use chorus_domain::id::UserId;
use chorus_domain::time::UnixMs;

use crate::browse::u32_of;
use crate::heard::{Counted, ids, joined};
use crate::{
    AlbumRow, ArtistRow, Heard, HeardFamily, HeardOrder, HeardQuery, ListenStats, Result, StatsPoint, StatsQuery,
    Store, TrackRow,
};

const DAY_MS: i64 = 86_400_000;

/// Which year, or which month of it, on the user's clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecapQuery {
    pub year: u16,
    /// 1 to 12.
    pub month: Option<u8>,
    pub utc_offset_minutes: i32,
    /// How many of the most played songs, albums and artists.
    pub most: u32,
    /// The most played artists with those of their family counted in ([`Store::heard_families`]).
    pub families: bool,
}

/// The longest run of days with a listen on each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Streak {
    pub days: u32,
    /// Its first day, `YYYY-MM-DD`.
    pub start: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Recap {
    pub stats: ListenStats,
    /// The listens of the year or month before; 0 also when there were none.
    pub before: u32,
    pub songs: Vec<Heard<TrackRow>>,
    pub albums: Vec<Heard<AlbumRow>>,
    pub artists: Vec<HeardFamily>,
    /// Artists first heard in this time, the most played first, and how many there were in all.
    pub met: Vec<Heard<ArtistRow>>,
    pub met_in_all: u32,
    pub busiest: Option<StatsPoint>,
    pub streak: Option<Streak>,
    /// The year of the user's first listen.
    pub first_year: Option<u16>,
}

/// A time in ms, both ends included.
#[derive(Debug, Clone, Copy)]
struct Time {
    from: i64,
    to: i64,
}

impl Store {
    pub async fn recap(&self, user: UserId, q: RecapQuery) -> Result<Recap> {
        let ahead = i64::from(q.utc_offset_minutes) * 60_000;
        let time = self.time_of(q, ahead, 0).await?;
        let earlier = self.time_of(q, ahead, -1).await?;
        let stats = StatsQuery {
            since: Some(UnixMs(time.from)),
            until: UnixMs(time.to),
            utc_offset_minutes: q.utc_offset_minutes,
        };
        let most = HeardQuery {
            order: HeardOrder::Most,
            since: UnixMs(time.from),
            until: UnixMs(time.to),
            owned: None,
            limit: q.most,
            offset: 0,
        };
        let (met, met_in_all) = self.artists_met(user, time, q.most).await?;
        let days = self.days_heard(user, time, ahead).await?;
        let artists = if q.families {
            self.heard_families(user, most).await?
        } else {
            let alone = |heard| HeardFamily { heard, with: Vec::new() };
            self.heard_artists(user, most).await?.into_iter().map(alone).collect()
        };
        Ok(Recap {
            stats: self.listen_stats(user, stats).await?,
            before: self.listens_in(user, earlier).await?,
            songs: self.heard_songs(user, most).await?,
            albums: self.heard_albums(user, most).await?,
            artists,
            met,
            met_in_all,
            busiest: busiest(&days),
            streak: streak(&days),
            first_year: self.first_year(user, ahead).await?,
        })
    }

    /// The year or month asked for, moved by `moved` of its own length.
    async fn time_of(&self, q: RecapQuery, ahead: i64, moved: i64) -> Result<Time> {
        let first = format!("{:04}-{:02}-01", q.year, q.month.unwrap_or(1));
        let unit = if q.month.is_some() { "months" } else { "years" };
        let (start, end) = (format!("{moved:+} {unit}"), format!("{:+} {unit}", moved + 1));
        let r = sqlx::query!(
            r#"SELECT CAST(strftime('%s', ?1, ?2) AS INTEGER) * 1000 AS "from!: i64",
                      CAST(strftime('%s', ?1, ?3) AS INTEGER) * 1000 AS "to!: i64""#,
            first,
            start,
            end
        )
        .fetch_one(self.reader())
        .await?;
        Ok(Time { from: r.from - ahead, to: r.to - ahead - 1 })
    }

    async fn listens_in(&self, user: UserId, time: Time) -> Result<u32> {
        let user = user.raw();
        let n = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!: i64" FROM listen WHERE user_id = ? AND listened_at BETWEEN ? AND ?"#,
            user,
            time.from,
            time.to
        )
        .fetch_one(self.reader())
        .await?;
        Ok(u32_of(n))
    }

    async fn first_year(&self, user: UserId, ahead: i64) -> Result<Option<u16>> {
        let user = user.raw();
        let year = sqlx::query_scalar!(
            r#"SELECT CAST(strftime('%Y', (min(listened_at) + ?) / 1000, 'unixepoch') AS INTEGER) AS "year?: i64"
               FROM listen WHERE user_id = ?"#,
            ahead,
            user
        )
        .fetch_one(self.reader())
        .await?;
        Ok(year.and_then(|y| u16::try_from(y).ok()))
    }

    /// Artists of songs whose first listen of all falls in `time`: the most played, and how many.
    async fn artists_met(&self, user: UserId, time: Time, limit: u32) -> Result<(Vec<Heard<ArtistRow>>, u32)> {
        let (user, limit) = (user.raw(), i64::from(limit));
        let rows = sqlx::query!(
            r#"WITH keyed AS MATERIALIZED (
                   SELECT messy_key, min(listened_at) AS first, max(listened_at) AS last,
                          sum(listened_at >= ?2) AS plays
                   FROM listen WHERE user_id = ?1 AND listened_at <= ?3 GROUP BY messy_key)
               SELECT p.artist_id AS "id!: i64", sum(l.plays) AS "plays!: i64", max(l.last) AS "last!: i64",
                      count(*) OVER () AS "all!: i64"
               FROM keyed l JOIN listen_link k ON k.user_id = ?1 AND k.messy_key = l.messy_key
               JOIN recording c ON c.id = k.recording_id JOIN artist_credit_part p ON p.credit_id = c.credit_id
               JOIN artist a ON a.id = p.artist_id AND a.hidden = 0
               GROUP BY 1 HAVING min(l.first) >= ?2 ORDER BY 2 DESC, 3 DESC, 1 LIMIT ?4"#,
            user,
            time.from,
            time.to,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        let all = rows.first().map_or(0, |r| u32_of(r.all));
        let counted: Vec<Counted> =
            rows.into_iter().map(|r| Counted { id: r.id, plays: r.plays, last: r.last }).collect();
        let artists = self.artist_rows(&ids(&counted)).await?;
        Ok((joined(&counted, artists, |a| a.id.raw()), all))
    }

    /// Each day with a listen, as days since 1970 on the user's clock, and how many it had.
    async fn days_heard(&self, user: UserId, time: Time, ahead: i64) -> Result<Vec<Day>> {
        let user = user.raw();
        let rows = sqlx::query!(
            r#"SELECT (listened_at + ?1) / ?2 AS "day!: i64", count(*) AS "listens!: i64",
                      date((listened_at + ?1) / 1000, 'unixepoch') AS "date!: String"
               FROM listen WHERE user_id = ?3 AND listened_at BETWEEN ?4 AND ?5 GROUP BY 1 ORDER BY 1"#,
            ahead,
            DAY_MS,
            user,
            time.from,
            time.to
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(|r| Day { number: r.day, date: r.date, listens: u32_of(r.listens) }).collect())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Day {
    number: i64,
    date: String,
    listens: u32,
}

/// The day with most listens, the first of equals.
fn busiest(days: &[Day]) -> Option<StatsPoint> {
    let most = days.iter().map(|d| d.listens).max()?;
    days.iter().find(|d| d.listens == most).map(|d| StatsPoint { start: d.date.clone(), listens: d.listens })
}

/// The longest run of days that follow each other, the first of equals.
fn streak(days: &[Day]) -> Option<Streak> {
    let runs = days.chunk_by(|a, b| b.number == a.number + 1);
    let longest = runs.clone().map(<[Day]>::len).max()?;
    let run = runs.into_iter().find(|r| r.len() == longest)?;
    Some(Streak { days: u32::try_from(longest).unwrap_or(u32::MAX), start: run.first()?.date.clone() })
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};

    use super::*;
    use crate::testutil::{add_file, file, scrobbler, store};

    /// 2025-12-31 23:30 UTC.
    const LATE: i64 = 1_767_223_800_000;

    /// A listen half an hour before the new year is next year's for somebody an hour east.
    #[tokio::test]
    async fn a_year_is_told_on_the_users_clock() {
        let (store, _dir) = store().await;
        let (_, track) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
        let song = store.recording_of_track(track).await.unwrap().unwrap();
        let mut tx = store.write().await.unwrap();
        let (user, client) = scrobbler(&mut tx).await;
        // That evening, the two days after it, and twice on the 5th of January.
        for (day, more) in [(0, 0), (1, 0), (2, 0), (5, 0), (5, 60_000)] {
            let l = NewListen {
                user,
                at: UnixMs(LATE + day * DAY_MS + more),
                text: ListenText::new("Burial", "Archangel", Some("Untrue")).unwrap(),
                origin: ListenOrigin::External { client },
                recording: Some(song),
            };
            tx.insert_listen(&l, None, None).await.unwrap();
        }
        tx.commit().await.unwrap();

        let q = RecapQuery { year: 2026, month: None, utc_offset_minutes: 0, most: 5, families: false };
        let r = store.recap(user, q).await.unwrap();
        assert_eq!((r.stats.listens, r.before, r.first_year), (4, 1, Some(2025)));
        assert_eq!((r.met.len(), r.met_in_all), (0, 0), "heard before already");
        assert_eq!(r.busiest.unwrap(), StatsPoint { start: "2026-01-05".into(), listens: 2 });
        assert_eq!(r.streak.unwrap(), Streak { days: 2, start: "2026-01-01".into() });
        assert_eq!((r.stats.over_time.len(), r.stats.over_time[0].listens), (12, 4), "every month of it");

        let r = store.recap(user, RecapQuery { utc_offset_minutes: 60, ..q }).await.unwrap();
        assert_eq!((r.stats.listens, r.before, r.met_in_all), (5, 0, 1), "met this year, east of here");
        assert_eq!((r.met[0].item.name.as_str(), r.met[0].plays, r.songs[0].plays), ("Burial", 5, 5));
        assert_eq!(r.streak.unwrap().days, 3);

        let december = RecapQuery { year: 2025, month: Some(12), ..q };
        let r = store.recap(user, december).await.unwrap();
        assert_eq!((r.stats.listens, r.stats.over_time.len(), r.albums[0].plays), (1, 31, 1));
        let empty = store.recap(user, RecapQuery { year: 2020, ..q }).await.unwrap();
        assert_eq!((empty.stats.listens, empty.busiest, empty.streak), (0, None, None));
    }
}
