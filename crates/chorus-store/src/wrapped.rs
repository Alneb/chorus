//! What a year told as a story is worked out from (`chorus_services::wrapped`): every listen of one person that has
//! its song, and what is known about songs. All of it is read once and added up in memory: 107,000 listens take half
//! a second (measured 2026-12-29), and most parts of the story need the years before too.

use std::collections::HashMap;

use chorus_domain::entity::{Artist, Recording};
use chorus_domain::id::{Id, UserId};
use chorus_domain::time::UnixMs;

use crate::browse::id_list;
use crate::{Result, Store};

/// One listen: when, which song, and whose it is mainly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Told {
    pub at: UnixMs,
    pub song: Id<Recording>,
    pub artist: Id<Artist>,
}

/// What is known about a song.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SongFacts {
    /// The appearance it is shown as, and the album that is on.
    pub track: i64,
    pub album: i64,
    /// When it first came out.
    pub year: Option<i32>,
    pub duration_ms: u64,
    /// The strongest first.
    pub genres: Vec<String>,
}

#[derive(sqlx::FromRow)]
struct FactRow {
    song: i64,
    track: i64,
    album: i64,
    year: Option<i64>,
    duration_ms: Option<i64>,
}

impl Store {
    /// All the user's listens until then that have a song, the oldest first.
    pub async fn listens_told(&self, user: UserId, until: UnixMs) -> Result<Vec<Told>> {
        let rows: Vec<(i64, i64, i64)> = sqlx::query_as(
            "SELECT l.listened_at, k.recording_id, p.artist_id
               FROM listen l JOIN listen_link k ON k.user_id = l.user_id AND k.messy_key = l.messy_key
               JOIN recording c ON c.id = k.recording_id AND c.hidden = 0
               JOIN artist_credit_part p ON p.credit_id = c.credit_id AND p.position = 0
              WHERE l.user_id = ?1 AND l.listened_at <= ?2 ORDER BY l.listened_at",
        )
        .bind(user.raw())
        .bind(until.0)
        .fetch_all(self.reader())
        .await?;
        let told = |(at, song, artist)| Told { at: UnixMs(at), song: Id::from_raw(song), artist: Id::from_raw(artist) };
        Ok(rows.into_iter().map(told).collect())
    }

    /// What is known about these songs. One on no album that is shown is left out.
    pub async fn facts_of_songs(&self, songs: &[Id<Recording>]) -> Result<HashMap<Id<Recording>, SongFacts>> {
        let list = id_list(&songs.iter().map(|s| s.raw()).collect::<Vec<_>>())?;
        let rows: Vec<FactRow> = sqlx::query_as(
            "WITH shown AS MATERIALIZED (
               SELECT s.value AS song, (SELECT t.id FROM track t JOIN release r ON r.id = t.release_id
                       JOIN release_group g ON g.id = r.release_group_id
                       WHERE t.recording_id = s.value AND r.hidden = 0
                       ORDER BY r.owned DESC, g.primary_type IS NOT 'album', r.date_year IS NULL, r.date_year, t.id LIMIT 1) AS track,
                      (SELECT min(COALESCE(CAST(substr(g.first_date, 1, 4) AS INTEGER), r.date_year))
                       FROM track t JOIN release r ON r.id = t.release_id AND r.hidden = 0
                       JOIN release_group g ON g.id = r.release_group_id WHERE t.recording_id = s.value) AS year
               FROM json_each(?1) s)
             SELECT w.song, w.track, t.release_id AS album, w.year, c.duration_ms
               FROM shown w JOIN track t ON t.id = w.track JOIN recording c ON c.id = w.song",
        )
        .bind(list)
        .fetch_all(self.reader())
        .await?;
        let tracks: Vec<i64> = rows.iter().map(|r| r.track).collect();
        let mut genres = self.genres_of_tracks(&id_list(&tracks)?).await?;
        let facts = |r: FactRow| {
            let known = SongFacts {
                track: r.track,
                album: r.album,
                year: r.year.and_then(|y| i32::try_from(y).ok()),
                duration_ms: r.duration_ms.and_then(|d| u64::try_from(d).ok()).unwrap_or(0),
                genres: genres.remove(&r.track).unwrap_or_default(),
            };
            (Id::from_raw(r.song), known)
        };
        Ok(rows.into_iter().map(facts).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{add_file, file, scrobbler, store};
    use chorus_domain::audio::Codec;
    use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};

    #[tokio::test]
    async fn listens_come_with_their_artist_and_songs_with_their_facts() {
        let (store, _dir) = store().await;
        let (song, track) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
        let mut tx = store.write().await.unwrap();
        let (user, client) = scrobbler(&mut tx).await;
        for at in [1_200_000, 600_000, 5_400_000] {
            let l = NewListen {
                user,
                at: UnixMs(at),
                text: ListenText::new("Burial", "Archangel", Some("Untrue")).unwrap(),
                origin: ListenOrigin::External { client },
                recording: Some(song),
            };
            tx.insert_listen(&l, None, None).await.unwrap();
        }
        tx.commit().await.unwrap();
        let told = store.listens_told(user, UnixMs(3_000_000)).await.unwrap();
        assert_eq!(told.iter().map(|t| t.at.0).collect::<Vec<_>>(), [600_000, 1_200_000]);
        let row = store.track_rows(&[track.raw()]).await.unwrap().remove(0);
        assert_eq!((told[0].song, Some(told[0].artist)), (song, row.artist_id));
        let facts = store.facts_of_songs(&[song]).await.unwrap();
        assert_eq!((facts[&song].track, facts[&song].album), (track.raw(), row.album_id.raw()));
        assert_eq!(facts[&song].year, Some(2007));
    }
}
