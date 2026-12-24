//! How a user's listens lie over the hours, the years the music is from, its genres and its artists: what
//! ListenBrainz's statistics tell beside the top lists (docs/design/SCROBBLES.md). All times are UTC,
//! as there, and both ends of a time are included.

use std::collections::BTreeMap;

use chorus_domain::id::{ArtistId, Id, ReleaseId, UserId};
use chorus_domain::time::UnixMs;

use crate::browse::{id_list, u32_of};
use crate::{Result, Store};

/// The listens of one hour of one day of the week.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HourOfWeek {
    /// 0 is Sunday.
    pub weekday: u8,
    pub hour: u8,
    pub listens: u32,
}

/// The listens of a genre's songs at one hour of the day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenreAtHour {
    pub genre: String,
    pub hour: u8,
    pub listens: u32,
}

/// The listens of an artist in one step of a time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistInStep {
    /// `strftime`'s number of the day of the week (0 is Sunday), day of the month, month or year.
    pub step: u16,
    pub artist: ArtistId,
    pub listens: u32,
}

/// What [`Store::artists_by_step`] tells apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListenStep {
    Weekday,
    Day,
    Month,
    Year,
}

impl ListenStep {
    const fn format(self) -> &'static str {
        match self {
            Self::Weekday => "%w",
            Self::Day => "%d",
            Self::Month => "%m",
            Self::Year => "%Y",
        }
    }
}

/// A small number SQLite counted (an hour, a weekday).
fn small(n: i64) -> u8 {
    u8::try_from(n).unwrap_or(0)
}

impl Store {
    /// The user's listens by day of the week and hour; the silent hours are left out.
    pub async fn listens_by_hour(&self, user: UserId, from: UnixMs, until: UnixMs) -> Result<Vec<HourOfWeek>> {
        let rows: Vec<(i64, i64, i64)> = sqlx::query_as(
            "SELECT CAST(strftime('%w', listened_at / 1000, 'unixepoch') AS INTEGER), listened_at / 3600000 % 24, count(*)
             FROM listen WHERE user_id = ?1 AND listened_at BETWEEN ?2 AND ?3 GROUP BY 1, 2 ORDER BY 1, 2",
        )
        .bind(user.raw())
        .bind(from.0)
        .bind(until.0)
        .fetch_all(self.reader())
        .await?;
        let row =
            |(day, hour, n): (i64, i64, i64)| HourOfWeek { weekday: small(day), hour: small(hour), listens: u32_of(n) };
        Ok(rows.into_iter().map(row).collect())
    }

    /// The user's listens by the year their song first came out, where the library knows it.
    pub async fn listens_by_release_year(&self, user: UserId, from: UnixMs, until: UnixMs) -> Result<Vec<(i64, u32)>> {
        let rows: Vec<(i64, i64)> = sqlx::query_as(
            "WITH keyed AS MATERIALIZED (
               SELECT messy_key, count(*) AS plays FROM listen
               WHERE user_id = ?1 AND listened_at BETWEEN ?2 AND ?3 GROUP BY messy_key),
             heard AS MATERIALIZED (
               SELECT k.recording_id AS song, sum(l.plays) AS plays
               FROM keyed l JOIN listen_link k ON k.user_id = ?1 AND k.messy_key = l.messy_key GROUP BY 1),
             dated AS MATERIALIZED (
               SELECT (SELECT min(COALESCE(CAST(substr(g.first_date, 1, 4) AS INTEGER), r.date_year))
                       FROM track t JOIN release r ON r.id = t.release_id AND r.hidden = 0
                       JOIN release_group g ON g.id = r.release_group_id WHERE t.recording_id = h.song) AS year, h.plays
               FROM heard h)
             SELECT year, sum(plays) FROM dated WHERE year IS NOT NULL GROUP BY 1 ORDER BY 1",
        )
        .bind(user.raw())
        .bind(from.0)
        .bind(until.0)
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(|(year, n): (i64, i64)| (year, u32_of(n))).collect())
    }

    /// The user's listens by genre and hour of the day. A song counts for each genre it shows.
    pub async fn genres_by_hour(&self, user: UserId, from: UnixMs, until: UnixMs) -> Result<Vec<GenreAtHour>> {
        let rows: Vec<(i64, i64, i64)> = sqlx::query_as(
            "WITH heard AS MATERIALIZED (
               SELECT k.recording_id AS song, l.listened_at / 3600000 % 24 AS hour, count(*) AS plays
               FROM listen l JOIN listen_link k ON k.user_id = l.user_id AND k.messy_key = l.messy_key
               WHERE l.user_id = ?1 AND l.listened_at BETWEEN ?2 AND ?3 GROUP BY 1, 2),
             placed AS (
               SELECT (SELECT min(t.id) FROM track t WHERE t.recording_id = h.song) AS track, h.hour, h.plays FROM heard h)
             SELECT track, hour, plays FROM placed WHERE track IS NOT NULL",
        )
        .bind(user.raw())
        .bind(from.0)
        .bind(until.0)
        .fetch_all(self.reader())
        .await?;
        let mut tracks: Vec<i64> = rows.iter().map(|r| r.0).collect();
        tracks.sort_unstable();
        tracks.dedup();
        let genres = self.genres_of_tracks(&id_list(&tracks)?).await?;
        let mut sums: BTreeMap<(&str, i64), i64> = BTreeMap::new();
        for (track, hour, plays) in &rows {
            for genre in genres.get(track).into_iter().flatten() {
                *sums.entry((genre.as_str(), *hour)).or_default() += plays;
            }
        }
        let row = |((genre, hour), n): ((&str, i64), i64)| GenreAtHour {
            genre: genre.to_owned(),
            hour: small(hour),
            listens: u32_of(n),
        };
        Ok(sums.into_iter().map(row).collect())
    }

    /// The user's listens of these artists in each step of a time, the steps in order.
    pub async fn artists_by_step(
        &self,
        user: UserId,
        from: UnixMs,
        until: UnixMs,
        artists: &[ArtistId],
        step: ListenStep,
    ) -> Result<Vec<ArtistInStep>> {
        let list = id_list(&artists.iter().map(|a| a.raw()).collect::<Vec<_>>())?;
        let rows: Vec<(i64, i64, i64)> = sqlx::query_as(
            "SELECT CAST(strftime(?4, l.listened_at / 1000, 'unixepoch') AS INTEGER), p.artist_id, count(*)
             FROM listen l JOIN listen_link k ON k.user_id = l.user_id AND k.messy_key = l.messy_key
             JOIN recording c ON c.id = k.recording_id JOIN artist_credit_part p ON p.credit_id = c.credit_id
             WHERE l.user_id = ?1 AND l.listened_at BETWEEN ?2 AND ?3 AND +p.artist_id IN (SELECT value FROM json_each(?5))
             GROUP BY 1, 2 ORDER BY 1, 3 DESC, 2",
        )
        .bind(user.raw())
        .bind(from.0)
        .bind(until.0)
        .bind(step.format())
        .bind(list)
        .fetch_all(self.reader())
        .await?;
        let row = |(step, artist, n): (i64, i64, i64)| ArtistInStep {
            step: u16::try_from(step).unwrap_or(0),
            artist: Id::from_raw(artist),
            listens: u32_of(n),
        };
        Ok(rows.into_iter().map(row).collect())
    }

    /// The albums the user heard songs of these artists from, the most played first. A song on several
    /// counts for one of them, as in [`Store::heard_albums`].
    pub async fn albums_by_artist(
        &self,
        user: UserId,
        from: UnixMs,
        until: UnixMs,
        artists: &[ArtistId],
    ) -> Result<Vec<(ArtistId, ReleaseId, u32)>> {
        let list = id_list(&artists.iter().map(|a| a.raw()).collect::<Vec<_>>())?;
        let rows: Vec<(i64, i64, i64)> = sqlx::query_as(
            "WITH keyed AS MATERIALIZED (
               SELECT messy_key, count(*) AS plays FROM listen
               WHERE user_id = ?1 AND listened_at BETWEEN ?2 AND ?3 GROUP BY messy_key),
             heard AS MATERIALIZED (
               SELECT k.recording_id AS song, sum(l.plays) AS plays
               FROM keyed l JOIN listen_link k ON k.user_id = ?1 AND k.messy_key = l.messy_key GROUP BY 1),
             placed AS MATERIALIZED (
               SELECT p.artist_id AS artist, h.plays,
                      (SELECT r.id FROM track t JOIN release r ON r.id = t.release_id JOIN release_group g ON g.id = r.release_group_id
                       WHERE t.recording_id = h.song AND r.hidden = 0
                       ORDER BY r.owned DESC, g.primary_type IS NOT 'album', r.date_year IS NULL, r.date_year, t.id LIMIT 1) AS album
               FROM heard h JOIN recording c ON c.id = h.song JOIN artist_credit_part p ON p.credit_id = c.credit_id
               WHERE +p.artist_id IN (SELECT value FROM json_each(?4)))
             SELECT artist, album, sum(plays) FROM placed WHERE album IS NOT NULL
             GROUP BY 1, 2 ORDER BY 3 DESC, 1, 2",
        )
        .bind(user.raw())
        .bind(from.0)
        .bind(until.0)
        .bind(list)
        .fetch_all(self.reader())
        .await?;
        let row = |(artist, album, n): (i64, i64, i64)| (Id::from_raw(artist), Id::from_raw(album), u32_of(n));
        Ok(rows.into_iter().map(row).collect())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};

    use super::*;
    use crate::testutil::{add_file, file, scrobbler, store};

    /// 2023-11-14 at 22:13 UTC.
    const TUESDAY: i64 = 1_700_000_000_000;

    #[tokio::test]
    async fn listens_are_told_by_hour_year_and_artist() {
        let (store, _dir) = store().await;
        let (song, track) = add_file(&store, &file("Sync/a.opus", "Pebble", 1, Codec::Opus)).await;
        let mut tx = store.write().await.unwrap();
        let (user, client) = scrobbler(&mut tx).await;
        for at in [TUESDAY, TUESDAY + 3_600_000] {
            let l = NewListen {
                user,
                at: UnixMs(at),
                text: ListenText::new("Burial", "Pebble", Some("Untrue")).unwrap(),
                origin: ListenOrigin::External { client },
                recording: Some(song),
            };
            tx.insert_listen(&l, None, None).await.unwrap();
        }
        tx.commit().await.unwrap();
        let all = (UnixMs(0), UnixMs(i64::MAX));

        let hour = |hour| HourOfWeek { weekday: 2, hour, listens: 1 };
        assert_eq!(store.listens_by_hour(user, all.0, all.1).await.unwrap(), [hour(22), hour(23)]);
        let before = UnixMs(TUESDAY + 1);
        assert_eq!(store.listens_by_hour(user, all.0, before).await.unwrap(), [hour(22)]);
        assert_eq!(store.listens_by_release_year(user, all.0, all.1).await.unwrap(), [(2007, 2)]);
        assert_eq!(store.genres_by_hour(user, all.0, all.1).await.unwrap(), [], "nobody named one");

        let row = store.track_rows(&[track.raw()]).await.unwrap().remove(0);
        let artist = row.artist_id.unwrap();
        let steps = store.artists_by_step(user, all.0, all.1, &[artist], ListenStep::Month).await.unwrap();
        assert_eq!(steps, [ArtistInStep { step: 11, artist, listens: 2 }]);
        assert_eq!(store.artists_by_step(user, all.0, all.1, &[], ListenStep::Year).await.unwrap(), []);
        let albums = store.albums_by_artist(user, all.0, all.1, &[artist]).await.unwrap();
        assert_eq!(albums, [(artist, row.album_id, 2)]);
    }
}
