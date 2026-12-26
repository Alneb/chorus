//! Recently and most played albums and songs [G-116]: the user's listens, through the links that
//! say which recording a text is. What all of them add up to is `listen_stats.rs`.

use std::collections::HashMap;

use chorus_domain::id::{ArtistId, RecordingId, UserId};
use chorus_domain::time::UnixMs;
use sqlx::AssertSqlSafe;

use crate::browse::{id_list, u32_of};
use crate::{AlbumRow, ArtistRow, Result, Store, TrackRow};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeardOrder {
    /// The last one played first.
    Recent,
    /// The one played most first; equals by the last play.
    Most,
    /// Not what was heard: what was begun and skipped before it counted, the most often first [G-056].
    Skipped,
}

/// Which listens count, and how much of the answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeardQuery {
    pub order: HeardOrder,
    /// Only listens from this time on.
    pub since: UnixMs,
    /// And only until this one, itself included.
    pub until: UnixMs,
    /// Only songs the library has a file of, or only those it hasn't (artists: all of them).
    pub owned: Option<bool>,
    pub limit: u32,
    pub offset: u32,
}

/// An album or a song with what its listens add up to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard<T> {
    pub item: T,
    pub plays: u32,
    pub last: UnixMs,
}

/// What [`Store::played`] counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayedOf {
    Song(RecordingId),
    Artist(ArtistId),
}

/// How often something was played, first and last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Played {
    pub plays: u32,
    pub first: UnixMs,
    pub last: UnixMs,
}

/// A song not played for long ([`Store::forgotten_songs`]), by raw ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Forgotten {
    pub track: i64,
    pub artist: Option<i64>,
    pub plays: u32,
    pub last: UnixMs,
}

/// The track a heard song (`h.rec`) is shown as: on what the library has, an album before a single, the oldest first.
const SHOWN_ON: &str = "SELECT t.id FROM track t JOIN release r ON r.id = t.release_id
        JOIN release_group g ON g.id = r.release_group_id
        WHERE t.recording_id = h.rec AND r.hidden = 0
        ORDER BY r.owned DESC, g.primary_type IS NOT 'album', r.date_year IS NULL, r.date_year, t.id LIMIT 1";

/// Of more than this many the newest listens alone aren't asked.
const MOST_LATEST: i64 = 500;

#[derive(sqlx::FromRow)]
pub(crate) struct Counted {
    pub id: i64,
    pub plays: i64,
    pub last: i64,
}

impl Store {
    /// The albums the user played. A song on several counts for one of them: an album before a
    /// single, the oldest first.
    pub async fn heard_albums(&self, user: UserId, q: HeardQuery) -> Result<Vec<Heard<AlbumRow>>> {
        let counted = self.counted(user, true, q).await?;
        let rows = self.album_rows(&ids(&counted)).await?;
        Ok(joined(&counted, rows, |a| a.id.raw()))
    }

    pub async fn heard_songs(&self, user: UserId, q: HeardQuery) -> Result<Vec<Heard<TrackRow>>> {
        let counted = self.counted(user, false, q).await?;
        let rows = self.track_rows(&ids(&counted)).await?;
        Ok(joined(&counted, rows, |t| t.id.raw()))
    }

    /// The same of the songs that credit `artist`. `q.owned` says nothing here, and skips aren't counted.
    pub async fn heard_songs_of(&self, user: UserId, artist: ArtistId, q: HeardQuery) -> Result<Vec<Heard<TrackRow>>> {
        let counted: Vec<Counted> = sqlx::query_as(
            "WITH heard AS (
               SELECT c.id AS song, count(*) AS plays, max(l.listened_at) AS last
               FROM artist_credit_part p JOIN recording c ON c.credit_id = p.credit_id AND c.hidden = 0
               JOIN listen_link k ON k.recording_id = c.id AND k.user_id = ?1
               JOIN listen l ON l.user_id = ?1 AND l.messy_key = k.messy_key
               WHERE p.artist_id = ?2 AND l.listened_at BETWEEN ?3 AND ?4 GROUP BY c.id),
             placed AS (
               SELECT (SELECT t.id FROM track t JOIN release r ON r.id = t.release_id JOIN release_group g ON g.id = r.release_group_id
                       WHERE t.recording_id = h.song AND r.hidden = 0
                       ORDER BY r.owned DESC, g.primary_type IS NOT 'album', r.date_year IS NULL, r.date_year, t.id LIMIT 1) AS track, h.plays, h.last
               FROM heard h)
             SELECT track AS id, plays, last FROM placed WHERE track IS NOT NULL
             ORDER BY CASE WHEN ?5 THEN plays END DESC, last DESC, track LIMIT ?6 OFFSET ?7",
        )
        .bind(user.raw())
        .bind(artist.raw())
        .bind(q.since.0)
        .bind(q.until.0)
        .bind(q.order == HeardOrder::Most)
        .bind(i64::from(q.limit))
        .bind(i64::from(q.offset))
        .fetch_all(self.reader())
        .await?;
        let rows = self.track_rows(&ids(&counted)).await?;
        Ok(joined(&counted, rows, |t| t.id.raw()))
    }

    /// How often and when last `user` played each song, by row id.
    pub async fn play_counts(&self, user: UserId) -> Result<crate::PlayCounts> {
        let every = HeardQuery {
            order: HeardOrder::Recent,
            since: UnixMs(0),
            until: UnixMs(i64::MAX),
            owned: None,
            limit: u32::MAX,
            offset: 0,
        };
        let counted = self.counted(user, false, every).await?;
        Ok(counted.into_iter().map(|c| (c.id, (u32_of(c.plays), UnixMs(c.last)))).collect())
    }

    /// The same of each album, added up from its songs' `plays`: the listens aren't read again.
    pub async fn album_play_counts(&self, plays: &crate::PlayCounts) -> Result<crate::PlayCounts> {
        let songs = id_list(&plays.keys().copied().collect::<Vec<_>>())?;
        let rows: Vec<(i64, i64)> =
            sqlx::query_as("SELECT t.id, t.release_id FROM json_each(?) j JOIN track t ON t.id = j.value")
                .bind(songs)
                .fetch_all(self.reader())
                .await?;
        let mut albums = crate::PlayCounts::new();
        for (song, album) in rows {
            if let Some((n, last)) = plays.get(&song) {
                let of = albums.entry(album).or_insert((0, *last));
                *of = (of.0.saturating_add(*n), of.1.max(*last));
            }
        }
        Ok(albums)
    }

    /// How often `user` played this song, or (`artist`) any song that credits this artist; `None`: never.
    pub async fn played(&self, user: UserId, of: PlayedOf) -> Result<Option<Played>> {
        let (user, song, artist) = match of {
            PlayedOf::Song(id) => (user.raw(), Some(id.raw()), None),
            PlayedOf::Artist(id) => (user.raw(), None, Some(id.raw())),
        };
        let row = sqlx::query!(
            r#"SELECT count(*) AS "plays!: i64", min(l.listened_at) AS "first: i64", max(l.listened_at) AS "last: i64"
               FROM (SELECT ?2 AS id WHERE ?2 IS NOT NULL
                     UNION SELECT c.id FROM artist_credit_part p JOIN recording c ON c.credit_id = p.credit_id
                     WHERE p.artist_id = ?3) s
               JOIN listen_link k ON k.recording_id = s.id AND k.user_id = ?1
               JOIN listen l ON l.user_id = ?1 AND l.messy_key = k.messy_key"#,
            user,
            song,
            artist
        )
        .fetch_one(self.reader())
        .await?;
        Ok(row.first.zip(row.last).map(|(first, last)| Played {
            plays: u32_of(row.plays),
            first: UnixMs(first),
            last: UnixMs(last),
        }))
    }

    /// The artists the user played: everybody a song credits counts.
    pub async fn heard_artists(&self, user: UserId, q: HeardQuery) -> Result<Vec<Heard<ArtistRow>>> {
        let (user, most) = (user.raw(), q.order == HeardOrder::Most);
        let (limit, offset) = (i64::from(q.limit), i64::from(q.offset));
        let counted = sqlx::query_as!(
            Counted,
            r#"SELECT p.artist_id AS "id!: i64", count(*) AS "plays!: i64", max(l.listened_at) AS "last!: i64"
               FROM listen l JOIN listen_link k ON k.user_id = l.user_id AND k.messy_key = l.messy_key
               JOIN recording c ON c.id = k.recording_id JOIN artist_credit_part p ON p.credit_id = c.credit_id
               JOIN artist a ON a.id = p.artist_id AND a.hidden = 0
               WHERE l.user_id = ?1 AND l.listened_at >= ?2 AND l.listened_at <= ?6
               GROUP BY 1 ORDER BY CASE WHEN ?3 THEN count(*) END DESC, 3 DESC, 1 LIMIT ?4 OFFSET ?5"#,
            user,
            q.since.0,
            most,
            limit,
            offset,
            q.until.0
        )
        .fetch_all(self.reader())
        .await?;
        let rows = self.artist_rows(&ids(&counted)).await?;
        Ok(joined(&counted, rows, |a| a.id.raw()))
    }

    /// Songs the user played at least `plays` times and not since `before`, without the ones they
    /// hate or left out of shuffles: their ids, main artist and plays, the most played first.
    pub async fn forgotten_songs(
        &self,
        user: UserId,
        before: UnixMs,
        plays: u32,
        limit: u32,
    ) -> Result<Vec<Forgotten>> {
        let (user, plays, limit) = (user.raw(), i64::from(plays), i64::from(limit));
        let rows = sqlx::query!(
            r#"SELECT (SELECT t.id FROM track t JOIN release r ON r.id = t.release_id
                       WHERE t.recording_id = c.id AND r.hidden = 0 ORDER BY t.id LIMIT 1) AS "track?: i64",
                      p.artist_id AS "artist?: i64", count(*) AS "plays!: i64", max(l.listened_at) AS "last!: i64"
               FROM listen l JOIN listen_link k ON k.user_id = l.user_id AND k.messy_key = l.messy_key
               JOIN recording c ON c.id = k.recording_id AND c.hidden = 0
               LEFT JOIN artist_credit_part p ON p.credit_id = c.credit_id AND p.position = 0
               WHERE l.user_id = ?1
                 AND NOT EXISTS (SELECT 1 FROM liked f WHERE f.user_id = ?1 AND f.recording_id = c.id AND f.feeling = 'hate')
                 AND NOT EXISTS (SELECT 1 FROM exclusion x WHERE x.user_id = ?1 AND x.scope = 'shuffle_radio'
                                 AND (x.recording_id = c.id OR x.artist_id = p.artist_id))
               GROUP BY c.id HAVING count(*) >= ?2 AND max(l.listened_at) < ?3
               ORDER BY 3 DESC, 4 DESC LIMIT ?4"#,
            user,
            plays,
            before.0,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|r| {
                let plays = u32::try_from(r.plays).unwrap_or(u32::MAX);
                Some(Forgotten { track: r.track?, artist: r.artist, plays, last: UnixMs(r.last) })
            })
            .collect())
    }

    /// [`Self::forgotten_songs`] as rows, in the order given.
    pub async fn heard_again(&self, songs: &[Forgotten]) -> Result<Vec<Heard<TrackRow>>> {
        let counted: Vec<Counted> =
            songs.iter().map(|s| Counted { id: s.track, plays: i64::from(s.plays), last: s.last.0 }).collect();
        let rows = self.track_rows(&ids(&counted)).await?;
        Ok(joined(&counted, rows, |t| t.id.raw()))
    }

    /// Plays per release (`albums`) or per track.
    async fn counted(&self, user: UserId, albums: bool, q: HeardQuery) -> Result<Vec<Counted>> {
        match q.order {
            HeardOrder::Skipped => return self.skipped(user, albums, q).await,
            HeardOrder::Recent => {
                if let Some(latest) = self.latest(user, albums, q).await? {
                    return Ok(latest);
                }
            }
            HeardOrder::Most => {}
        }
        self.counted_all(user, albums, q).await
    }

    /// The things played last, read from the newest listens alone: all of somebody's took 0.2 s for the six albums a
    /// home screen begins with, and seconds on a busy server (2026-12-25). `None`: too few things are in those.
    async fn latest(&self, user: UserId, albums: bool, q: HeardQuery) -> Result<Option<Vec<Counted>>> {
        let wanted = i64::from(q.limit) + i64::from(q.offset);
        if wanted > MOST_LATEST {
            return Ok(None);
        }
        let from: Option<i64> = sqlx::query_scalar(
            "SELECT listened_at FROM listen WHERE user_id = ?1 AND listened_at >= ?2 AND listened_at <= ?3
             ORDER BY listened_at DESC LIMIT 1 OFFSET ?4",
        )
        .bind(user.raw())
        .bind(q.since.0)
        .bind(q.until.0)
        .bind(500 + 20 * wanted)
        .fetch_optional(self.reader())
        .await?;
        // There are no more than that: counting them all is as quick.
        let Some(from) = from else { return Ok(None) };
        let mut found = self.counted_all(user, albums, HeardQuery { since: UnixMs(from), ..q }).await?;
        if found.len() < q.limit as usize {
            return Ok(None);
        }
        let which = if albums { "release_id" } else { "id" };
        // From the few songs to their listens; SQLite would begin at the listens.
        let plays: Vec<(i64, i64)> = sqlx::query_as(AssertSqlSafe(format!(
            "WITH near AS MATERIALIZED (
                   SELECT DISTINCT recording_id AS rec FROM track WHERE {which} IN (SELECT value FROM json_each(?2))),
               heard AS MATERIALIZED (
                   SELECT n.rec, count(*) AS plays
                   FROM near n CROSS JOIN listen_link k ON k.recording_id = n.rec AND k.user_id = ?1
                   CROSS JOIN listen l ON l.user_id = ?1 AND l.messy_key = k.messy_key
                   WHERE l.listened_at >= ?3 AND l.listened_at <= ?4 GROUP BY n.rec),
               placed AS MATERIALIZED (SELECT ({SHOWN_ON}) AS track, h.plays FROM heard h)
               SELECT t.{which}, sum(p.plays) FROM placed p JOIN track t ON t.id = p.track GROUP BY 1"
        )))
        .bind(user.raw())
        .bind(id_list(&ids(&found))?)
        .bind(q.since.0)
        .bind(q.until.0)
        .fetch_all(self.reader())
        .await?;
        let plays: HashMap<i64, i64> = plays.into_iter().collect();
        for one in &mut found {
            one.plays = plays.get(&one.id).copied().unwrap_or(one.plays);
        }
        Ok(Some(found))
    }

    /// Counted per text first, from an index alone: the joins then run once a text, not once a listen (0.28 s became
    /// 0.11 s with 106,000 of them, 2026-12-16).
    async fn counted_all(&self, user: UserId, albums: bool, q: HeardQuery) -> Result<Vec<Counted>> {
        // Of a stretch of time its listens are found by when they were. Of all time, they are read text by text from
        // the index that has them in that order (the `+` hides the time from SQLite): 0.18 s became 0.11 s.
        let by_text = if q.since.0 <= 0 { "+" } else { "" };
        let which = if albums { "release_id" } else { "id" };
        Ok(sqlx::query_as(AssertSqlSafe(format!(
            "WITH keyed AS MATERIALIZED (
                   SELECT messy_key, count(*) AS plays, max(listened_at) AS last
                   FROM listen WHERE user_id = ?1 AND {by_text}listened_at >= ?2 AND {by_text}listened_at <= ?3
                   GROUP BY messy_key),
               heard AS MATERIALIZED (
                   SELECT k.recording_id AS rec, sum(l.plays) AS plays, max(l.last) AS last
                   FROM keyed l JOIN listen_link k ON k.user_id = ?1 AND k.messy_key = l.messy_key
                   JOIN recording c ON c.id = k.recording_id AND c.hidden = 0
                   WHERE ?4 IS NULL OR c.owned = ?4 GROUP BY k.recording_id),
               placed AS MATERIALIZED (SELECT ({SHOWN_ON}) AS track, h.plays, h.last FROM heard h)
               SELECT t.{which} AS id, sum(p.plays) AS plays, max(p.last) AS last
               FROM placed p JOIN track t ON t.id = p.track
               GROUP BY 1 ORDER BY CASE WHEN ?5 THEN sum(p.plays) END DESC, max(p.last) DESC, 1 LIMIT ?6 OFFSET ?7"
        )))
        .bind(user.raw())
        .bind(q.since.0)
        .bind(q.until.0)
        .bind(q.owned)
        .bind(q.order == HeardOrder::Most)
        .bind(i64::from(q.limit))
        .bind(i64::from(q.offset))
        .fetch_all(self.reader())
        .await?)
    }

    /// Skips per release (`albums`) or per track: plays that ended by moving on and never counted.
    async fn skipped(&self, user: UserId, albums: bool, q: HeardQuery) -> Result<Vec<Counted>> {
        let (user, limit, offset) = (user.raw(), i64::from(q.limit), i64::from(q.offset));
        Ok(sqlx::query_as!(
            Counted,
            r#"WITH skipped AS MATERIALIZED (
                   SELECT p.recording_id AS rec, count(*) AS plays, max(p.started_at) AS last
                   FROM play p JOIN recording c ON c.id = p.recording_id AND c.hidden = 0
                   WHERE p.user_id = ?1 AND p.started_at >= ?2 AND p.started_at <= ?7 AND p.ended = 'skipped' AND p.listens_emitted = 0
                     AND (?6 IS NULL OR c.owned = ?6) GROUP BY +p.recording_id),
               placed AS MATERIALIZED (
                   SELECT (SELECT t.id FROM track t JOIN release r ON r.id = t.release_id
                           WHERE t.recording_id = s.rec AND r.hidden = 0
                           ORDER BY r.owned DESC, r.date_year IS NULL, r.date_year, t.id LIMIT 1) AS track, s.plays, s.last
                   FROM skipped s)
               SELECT CASE WHEN ?3 THEN t.release_id ELSE t.id END AS "id!: i64", sum(w.plays) AS "plays!: i64", max(w.last) AS "last!: i64"
               FROM placed w JOIN track t ON t.id = w.track
               GROUP BY 1 ORDER BY 2 DESC, 3 DESC, 1 LIMIT ?4 OFFSET ?5"#,
            user,
            q.since.0,
            albums,
            limit,
            offset,
            q.owned,
            q.until.0
        )
        .fetch_all(self.reader())
        .await?)
    }
}

pub(crate) fn ids(counted: &[Counted]) -> Vec<i64> {
    counted.iter().map(|c| c.id).collect()
}

/// The rows keep the counts' order; one that vanished in between is left out.
pub(crate) fn joined<T>(counted: &[Counted], rows: Vec<T>, id: impl Fn(&T) -> i64) -> Vec<Heard<T>> {
    let mut rest = counted.iter();
    rows.into_iter()
        .filter_map(|item| {
            let c = rest.find(|c| c.id == id(&item))?;
            Some(Heard { item, plays: u32_of(c.plays), last: UnixMs(c.last) })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};
    use chorus_domain::user::UserName;

    use super::*;
    use crate::testutil::{add_file, file, scrobbler, store};
    use crate::{StatsQuery, StatsStep};

    const DAY: i64 = 86_400_000;

    async fn tx_user(store: &Store) -> UserId {
        let mut tx = store.write().await.unwrap();
        let id = tx.create_user(&UserName::parse("silent").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        id
    }

    #[tokio::test]
    async fn plays_are_counted_per_song_and_album_for_one_user_and_time() {
        let (store, _dir) = store().await;
        let mut songs = Vec::new();
        for (path, title, n) in [("Sync/a.opus", "Archangel", 1), ("Sync/b.opus", "Near Dark", 2)] {
            let (_, track) = add_file(&store, &file(path, title, n, Codec::Opus)).await;
            songs.push((title, store.recording_of_track(track).await.unwrap().unwrap()));
        }
        let mut tx = store.write().await.unwrap();
        let (user, client) = scrobbler(&mut tx).await;
        let other = tx.create_user(&UserName::parse("other").unwrap(), false).await.unwrap();
        // Archangel twice long ago, Near Dark once today; somebody else's listens don't count.
        let listens = [(user, 0, 10), (user, 0, 11), (user, 1, 100), (other, 1, 101), (other, 1, 102)];
        for (who, song, day) in listens {
            let (title, recording) = songs[song];
            let text = ListenText::new("Burial", title, Some("Untrue")).unwrap();
            let at = UnixMs(1_700_000_000_000 + day * DAY);
            let l = NewListen {
                user: who,
                at,
                text,
                origin: ListenOrigin::External { client },
                recording: Some(recording),
            };
            tx.insert_listen(&l, None, None).await.unwrap();
        }
        tx.commit().await.unwrap();

        let q = HeardQuery {
            order: HeardOrder::Most,
            since: UnixMs(0),
            until: UnixMs(i64::MAX),
            owned: None,
            limit: 10,
            offset: 0,
        };
        let told = |h: Vec<Heard<TrackRow>>| -> Vec<(String, u32)> {
            h.into_iter().map(|h| (h.item.title, h.plays)).collect()
        };
        let most = told(store.heard_songs(user, q).await.unwrap());
        assert_eq!(most, [("Archangel".to_owned(), 2), ("Near Dark".to_owned(), 1)]);
        let recent = told(store.heard_songs(user, HeardQuery { order: HeardOrder::Recent, ..q }).await.unwrap());
        assert_eq!(recent, [("Near Dark".to_owned(), 1), ("Archangel".to_owned(), 2)]);
        let early = HeardQuery { until: UnixMs(1_700_000_000_000 + 50 * DAY), ..q };
        assert_eq!(told(store.heard_songs(user, early).await.unwrap()), [("Archangel".to_owned(), 2)]);
        assert_eq!(store.heard_artists(user, early).await.unwrap()[0].plays, 2);
        let burial = store.artists().await.unwrap()[0].id;
        let day = |n: i64| UnixMs(1_700_000_000_000 + n * DAY);
        let song = store.played(user, PlayedOf::Song(songs[0].1)).await.unwrap();
        assert_eq!(song, Some(Played { plays: 2, first: day(10), last: day(11) }));
        let artist = store.played(user, PlayedOf::Artist(burial)).await.unwrap();
        assert_eq!(artist, Some(Played { plays: 3, first: day(10), last: day(100) }));
        assert_eq!(store.played(other, PlayedOf::Song(songs[0].1)).await.unwrap(), None);
        let late = HeardQuery { since: UnixMs(1_700_000_000_000 + 50 * DAY), ..q };
        assert_eq!(told(store.heard_songs(user, late).await.unwrap()), [("Near Dark".to_owned(), 1)]);
        assert_eq!(
            told(store.heard_songs(user, HeardQuery { offset: 1, ..q }).await.unwrap()),
            [("Near Dark".to_owned(), 1)]
        );

        // Played, but not in the library.
        let not_owned = HeardQuery { owned: Some(false), ..q };
        assert_eq!(told(store.heard_songs(user, not_owned).await.unwrap()), []);
        assert_eq!(store.heard_songs(user, HeardQuery { owned: Some(true), ..q }).await.unwrap().len(), 2);
        let mut tx = store.write().await.unwrap();
        let near_dark = songs[1].1.raw();
        sqlx::query("UPDATE recording SET owned = 0 WHERE id = ?").bind(near_dark).execute(tx.conn()).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(told(store.heard_songs(user, not_owned).await.unwrap()), [("Near Dark".to_owned(), 1)]);

        let artists = store.heard_artists(user, q).await.unwrap();
        assert_eq!(artists.iter().map(|h| (h.item.name.as_str(), h.plays)).collect::<Vec<_>>(), [("Burial", 3)]);

        // Counted on the user's own clock: two hours east, the same times are two hours later.
        let all = StatsQuery { since: None, until: UnixMs(1_700_000_000_000 + 100 * DAY), utc_offset_minutes: 0 };
        let s = store.listen_stats(user, all).await.unwrap();
        assert_eq!((s.listens, s.songs, s.artists, s.step), (3, 2, 1, StatsStep::Day));
        assert_eq!((s.over_time.len(), s.over_time[0].listens, s.over_time[1].listens), (91, 1, 1));
        assert_eq!(s.over_time[0].start, "2023-11-24");
        assert_eq!((s.by_hour[22], s.by_hour.iter().sum::<u32>()), (3, 3));
        let east = store.listen_stats(user, StatsQuery { utc_offset_minutes: 120, ..all }).await.unwrap();
        assert_eq!((east.over_time[0].start.as_str(), east.by_hour[0]), ("2023-11-25", 3));
        let year = StatsQuery { until: UnixMs(1_700_000_000_000 + 400 * DAY), ..all };
        let s = store.listen_stats(user, year).await.unwrap();
        assert_eq!((s.step, s.over_time.len(), s.over_time[0].listens), (StatsStep::Month, 14, 2));
        let nobody = tx_user(&store).await;
        assert_eq!(store.listen_stats(nobody, all).await.unwrap().over_time, []);

        let albums = store.heard_albums(user, q).await.unwrap();
        assert_eq!(albums.len(), 1, "both songs are on one album");
        assert_eq!((albums[0].plays, albums[0].last), (3, UnixMs(1_700_000_000_000 + 100 * DAY)));
        let counts = store.album_play_counts(&store.play_counts(user).await.unwrap()).await.unwrap();
        assert_eq!(counts.get(&albums[0].item.id.raw()), Some(&(3, albums[0].last)), "added up from its songs");
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};

    use super::*;
    use crate::testutil::{add_file, file, scrobbler, store};

    /// The things played last are read from the newest listens, and say what all of them say.
    #[tokio::test]
    async fn the_newest_listens_name_the_same_as_all_of_them() {
        let (store, _dir) = store().await;
        let mut songs = Vec::new();
        for i in 0..14 {
            let mut f = file(&format!("Sync/{i}.opus"), &format!("Song {i}"), 1, Codec::Opus);
            f.tags.album = format!("Album {}", i / 2);
            songs.push(add_file(&store, &f).await.0);
        }
        let mut tx = store.write().await.unwrap();
        let (user, client) = scrobbler(&mut tx).await;
        for n in 0..900_i64 {
            // The last songs were only heard long ago.
            let i = usize::try_from(n * 7 % if n < 100 { 14 } else { 11 }).unwrap();
            let l = NewListen {
                user,
                at: UnixMs(1_700_000_000_000 + n * 60_000),
                text: ListenText::new("Burial", &format!("Song {i}"), None).unwrap(),
                origin: ListenOrigin::External { client },
                recording: Some(songs[i]),
            };
            tx.insert_listen(&l, None, None).await.unwrap();
        }
        tx.commit().await.unwrap();

        let all = |limit, offset| HeardQuery {
            order: HeardOrder::Recent,
            since: UnixMs(0),
            until: UnixMs(i64::MAX),
            owned: None,
            limit,
            offset,
        };
        let told = |c: &[Counted]| c.iter().map(|c| (c.id, c.plays, c.last)).collect::<Vec<_>>();
        for albums in [true, false] {
            for q in [all(3, 0), all(2, 1), HeardQuery { owned: Some(true), ..all(3, 0) }] {
                let latest = store.latest(user, albums, q).await.unwrap().expect("there are enough of them");
                assert_eq!(told(&latest), told(&store.counted_all(user, albums, q).await.unwrap()), "{q:?}");
            }
        }
        assert!(store.latest(user, false, all(13, 0)).await.unwrap().is_none(), "too few in the newest");
        assert_eq!(store.heard_songs(user, all(14, 0)).await.unwrap().len(), 14);
    }
}
