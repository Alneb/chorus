//! The facts a list is filtered and ordered by, for lists that combine any filter with any order
//! (chorus-services `listing`; the Jellyfin adapter). One plain read per kind: the order is worked out in
//! Rust, so a new sort is a match arm there, not another query here. The rows themselves are read
//! for the page shown only (`track_rows`, `album_rows`, `artist_rows`).

use std::collections::HashMap;

use chorus_domain::entity::{Artist, Genre, Playlist, Release, Track};
use chorus_domain::id::{Id, Uid, UserId};
use chorus_domain::time::UnixMs;
use uuid::Uuid;

use crate::browse::{id_list, u32_of, uid_of};
use crate::{Result, Store};

/// What a list is ordered and filtered by. Fields a kind lacks are empty; a name in another script is its reading
/// (`sorts_as.rs`).
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ListFacts {
    pub id: i64,
    pub name: String,
    pub artist: String,
    pub album: String,
    pub disc: i64,
    pub number: i64,
    pub year: Option<i64>,
    pub added: i64,
    pub duration_ms: i64,
}

/// Which rows a list is over; `None` leaves that side open. Several ids are "any of these".
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct ListScope {
    pub albums: Option<Vec<i64>>,
    /// Credited on the song (or, for albums, on the album).
    pub artists: Option<Vec<i64>>,
    /// Credited on the album the song is on.
    pub album_artists: Option<Vec<i64>>,
    pub genres: Option<Vec<i64>>,
    /// Albums only: one edition of each (its default).
    pub front: bool,
    /// Also what only plays from a stream. A whole library's lists are what is here; a search, what
    /// somebody loves or played, and an artist's or album's own page show all that plays.
    pub streams: bool,
    /// Also the streamed albums this person saved with their songs, and the streamed songs they love: with what is
    /// here, that is their library ("All" in every client; chorus-client-core `where_is`).
    pub saved_by: Option<UserId>,
}

/// The library item a public id names, whatever its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Named {
    Track(Id<Track>),
    Album(Id<Release>),
    Artist(Id<Artist>),
    Playlist(Id<Playlist>),
    Genre(Id<Genre>),
}

/// Plays and the last one, by row id.
pub type PlayCounts = HashMap<i64, (u32, UnixMs)>;

fn list(ids: Option<&Vec<i64>>) -> Result<Option<String>> {
    ids.map(|v| id_list(v)).transpose()
}

impl ListScope {
    /// Its sides as the queries take them: albums, artists, album artists, genres.
    fn sides(&self) -> Result<[Option<String>; 4]> {
        let Self { albums, artists, album_artists, genres, front: _, streams: _, saved_by: _ } = self;
        Ok([list(albums.as_ref())?, list(artists.as_ref())?, list(album_artists.as_ref())?, list(genres.as_ref())?])
    }
}

impl Named {
    /// A row's id with its kind as the redirects name it.
    fn of(kind: &str, id: i64) -> Option<Self> {
        Some(match kind {
            "track" => Self::Track(Id::from_raw(id)),
            "release" => Self::Album(Id::from_raw(id)),
            "artist" => Self::Artist(Id::from_raw(id)),
            "playlist" => Self::Playlist(Id::from_raw(id)),
            "genre" => Self::Genre(Id::from_raw(id)),
            _ => return None,
        })
    }
}

impl Store {
    /// The songs of `scope` that are here and shown.
    pub async fn song_facts(&self, scope: &ListScope) -> Result<Vec<ListFacts>> {
        let mut all = self.song_facts_among(scope, None).await?;
        let asks = || crate::own_library::here().and_then(|a| a.user).filter(|_| scope.streams);
        if let Some(user) = scope.saved_by.or_else(asks) {
            let silent = self.silent_kept(user, !scope.streams).await?;
            if !silent.is_empty() {
                // What they keep that only another library has is theirs like a song that streams.
                all.extend(crate::own_library::over_all(self.song_facts_among(scope, Some(&silent))).await?);
            }
        }
        Ok(all)
    }

    /// [`Self::song_facts`] over the files that are seen here; with `only`, of these tracks alone.
    async fn song_facts_among(&self, scope: &ListScope, only: Option<&[i64]>) -> Result<Vec<ListFacts>> {
        let [albums, artists, album_artists, genres] = scope.sides()?;
        Ok(sqlx::query_as::<_, ListFacts>(
            r"SELECT t.id AS id, ifnull(t.sorts_as, t.title) AS name, coalesce(c.sorts_as, c.credited_as, '') AS artist,
                      ifnull(ra.sorts_as, ra.text) AS album, m.position AS disc, ifnull(t.position, 1000000) AS number,
                      y.year AS year, rec.created_at AS added, ifnull(rec.duration_ms, 0) AS duration_ms
               FROM track t
               JOIN recording rec ON rec.id = t.recording_id AND rec.hidden = 0 AND (?5 OR ?6 IS NOT NULL OR rec.owned = 1)
               JOIN release r ON r.id = t.release_id AND r.hidden = 0
               JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
               JOIN medium m ON m.id = t.medium_id
               LEFT JOIN release_year y ON y.release_id = r.id
               LEFT JOIN artist_credit_part c ON c.credit_id = t.credit_id AND c.position = 0
               WHERE EXISTS (SELECT 1 FROM track_copy k WHERE k.track_id = t.id AND k.playable = 1)
                 AND (?5 OR r.owned = 1
                      OR rec.owned = 1 AND (t.listed = 1 OR EXISTS (SELECT 1 FROM copy k WHERE k.track_id = t.id))
                      OR EXISTS (SELECT 1 FROM liked l WHERE l.user_id = ?6 AND l.recording_id = rec.id AND l.feeling = 'love')
                      OR EXISTS (SELECT 1 FROM star s WHERE s.user_id = ?6 AND s.release_group_id = r.release_group_id))
                 AND (?1 IS NULL OR t.release_id IN (SELECT value FROM json_each(?1)))
                 AND (?2 IS NULL OR t.credit_id IN (SELECT p.credit_id FROM artist_credit_part p WHERE p.artist_id IN (SELECT value FROM json_each(?2))))
                 AND (?3 IS NULL OR r.credit_id IN (SELECT p.credit_id FROM artist_credit_part p WHERE p.artist_id IN (SELECT value FROM json_each(?3))))
                 AND (?4 IS NULL OR t.id IN (SELECT g.track_id FROM track_genre g WHERE g.genre_id IN (SELECT value FROM json_each(?4))))
                 AND (?7 IS NULL OR t.id IN (SELECT value FROM json_each(?7)))",
        )
        .bind(albums)
        .bind(artists)
        .bind(album_artists)
        .bind(genres)
        .bind(scope.streams)
        .bind(scope.saved_by.map(UserId::raw))
        .bind(only.map(id_list).transpose()?)
        .fetch_all(self.reader())
        .await?)
    }

    /// The albums of `scope` that are here and shown, every edition. An artist of `artists` is on
    /// the album or on one of its songs; one of `album_artists` is on the album.
    pub async fn album_facts(&self, scope: &ListScope) -> Result<Vec<ListFacts>> {
        let [albums, artists, album_artists, genres] = scope.sides()?;
        Ok(sqlx::query_as::<_, ListFacts>(
            r"SELECT r.id AS id, ifnull(ra.sorts_as, ra.text) AS name, coalesce(c.sorts_as, c.credited_as, '') AS artist,
                      ifnull(ra.sorts_as, ra.text) AS album, 0 AS disc, 0 AS number,
                      y.year AS year, r.created_at AS added,
                      ifnull((SELECT sum(rec.duration_ms) FROM track t JOIN recording rec ON rec.id = t.recording_id
                              WHERE t.release_id = r.id), 0) AS duration_ms
               FROM release r
               JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
               LEFT JOIN release_year y ON y.release_id = r.id
               LEFT JOIN artist_credit_part c ON c.credit_id = r.credit_id AND c.position = 0
               WHERE r.hidden = 0 AND (r.owned = 1 OR (?6 AND EXISTS (SELECT 1 FROM track t JOIN track_copy k ON k.track_id = t.id
                              WHERE t.release_id = r.id AND k.playable = 1))
                      OR EXISTS (SELECT 1 FROM star s WHERE s.user_id = ?7 AND s.release_group_id = r.release_group_id))
                 AND (?1 IS NULL OR r.id IN (SELECT value FROM json_each(?1)))
                 AND (?2 IS NULL OR r.credit_id IN (SELECT p.credit_id FROM artist_credit_part p WHERE p.artist_id IN (SELECT value FROM json_each(?2)))
                      OR r.id IN (SELECT t.release_id FROM track t JOIN artist_credit_part p ON p.credit_id = t.credit_id WHERE p.artist_id IN (SELECT value FROM json_each(?2))))
                 AND (?3 IS NULL OR r.credit_id IN (SELECT p.credit_id FROM artist_credit_part p WHERE p.artist_id IN (SELECT value FROM json_each(?3))))
                 AND (?4 IS NULL OR r.id IN (SELECT t.release_id FROM track_genre g JOIN track t ON t.id = g.track_id WHERE g.genre_id IN (SELECT value FROM json_each(?4))))
                 AND (NOT ?5 OR r.id IN (SELECT f.release_id FROM album_front f))",
        )
        .bind(albums)
        .bind(artists)
        .bind(album_artists)
        .bind(genres)
        .bind(scope.front)
        .bind(scope.streams)
        .bind(scope.saved_by.map(UserId::raw))
        .fetch_all(self.reader())
        .await?)
    }

    /// The artists with something here: on an album (`leads`), or on any song or album. Of `scope` only
    /// the genres and `streams` (every artist chorus knows with something that plays) count.
    pub async fn artist_facts(&self, leads: bool, scope: &ListScope) -> Result<Vec<ListFacts>> {
        let genres = list(scope.genres.as_ref())?;
        Ok(sqlx::query_as::<_, ListFacts>(
            r"SELECT a.id AS id, ifnull(al.sorts_as, al.text) AS name, ifnull(al.sorts_as, al.text) AS artist, '' AS album,
                      0 AS disc, 0 AS number, NULL AS year, a.created_at AS added, 0 AS duration_ms
               FROM artist a JOIN artist_alias al ON al.artist_id = a.id AND al.is_primary = 1
               WHERE a.hidden = 0
                 AND (EXISTS (SELECT 1 FROM artist_credit_part c JOIN release r ON r.credit_id = c.credit_id
                              WHERE c.artist_id = a.id AND r.hidden = 0 AND (r.owned = 1 OR EXISTS (SELECT 1 FROM star s WHERE s.user_id = ?4 AND s.release_group_id = r.release_group_id)
                                      OR (?3 AND EXISTS (SELECT 1 FROM track t JOIN track_copy k ON k.track_id = t.id
                                              WHERE t.release_id = r.id AND k.playable = 1))))
                      OR (NOT ?1 AND EXISTS (SELECT 1 FROM artist_credit_part c JOIN track t ON t.credit_id = c.credit_id
                              JOIN recording rec ON rec.id = t.recording_id
                              WHERE c.artist_id = a.id AND rec.hidden = 0 AND (rec.owned = 1 OR (?3 AND EXISTS (SELECT 1 FROM track_copy k WHERE k.track_id = t.id AND k.playable = 1)))))
                      OR EXISTS (SELECT 1 FROM star s WHERE s.user_id = ?4 AND s.artist_id = a.id))
                 AND (?2 IS NULL OR a.id IN (SELECT c.artist_id FROM track_genre g JOIN track t ON t.id = g.track_id
                              JOIN release r ON r.id = t.release_id
                              JOIN artist_credit_part c ON c.credit_id = r.credit_id OR (NOT ?1 AND c.credit_id = t.credit_id)
                              WHERE g.genre_id IN (SELECT value FROM json_each(?2))))",
        )
        .bind(leads)
        .bind(genres)
        .bind(scope.streams)
        .bind(scope.saved_by.map(UserId::raw))
        .fetch_all(self.reader())
        .await?)
    }

    /// How many of each album's playable songs are files here.
    pub async fn files_of(&self, releases: &[i64]) -> Result<HashMap<i64, u32>> {
        let rows: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT t.release_id, COUNT(*) FROM track t
             WHERE t.release_id IN (SELECT value FROM json_each(?1))
               AND EXISTS (SELECT 1 FROM copy k WHERE k.track_id = t.id AND k.kind = 'local' AND k.status = 'present')
             GROUP BY t.release_id",
        )
        .bind(id_list(releases)?)
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(|(id, n)| (id, u32_of(n))).collect())
    }

    /// The public id and name of every shown genre.
    pub async fn genre_ids(&self) -> Result<Vec<(Uid<Genre>, String)>> {
        let rows = sqlx::query!(
            r#"SELECT uuid AS "uid!: String", name AS "name!: String" FROM genre WHERE hidden = 0 ORDER BY id"#
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(|r| Ok((uid_of("genre", r.uid)?, r.name))).collect()
    }

    /// What each of these ids names, in one read. An id merged away leads to its survivor; an
    /// unknown one is left out. An album without an edition said, as the phone knows them, is its edition shown.
    pub async fn named(&self, ids: &[Uuid]) -> Result<HashMap<Uuid, Named>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let wanted: Vec<String> = ids.iter().map(Uuid::to_string).collect();
        let wanted = serde_json::to_string(&wanted).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        let rows = sqlx::query!(
            r#"WITH w AS MATERIALIZED (SELECT value AS uuid FROM json_each(?1))
               SELECT 'track' AS "kind!: String", t.id AS "id!: i64", t.uuid AS "uid!: String" FROM w JOIN track t ON t.uuid = w.uuid
               UNION ALL SELECT 'release', r.id, r.uuid FROM w JOIN release r ON r.uuid = w.uuid
               UNION ALL SELECT 'release', f.release_id, g.uuid FROM w JOIN release_group g ON g.uuid = w.uuid
                 JOIN album_front f ON f.release_group_id = g.id WHERE f.release_id IS NOT NULL
               UNION ALL SELECT 'artist', a.id, a.uuid FROM w JOIN artist a ON a.uuid = w.uuid
               UNION ALL SELECT 'playlist', p.id, p.uuid FROM w JOIN playlist p ON p.uuid = w.uuid
               UNION ALL SELECT 'genre', g.id, g.uuid FROM w JOIN genre g ON g.uuid = w.uuid
               UNION ALL SELECT d.entity, d.new_id, d.old_uuid FROM w JOIN redirect d ON d.old_uuid = w.uuid"#,
            wanted
        )
        .fetch_all(self.reader())
        .await?;
        let named = rows.into_iter().filter_map(|r| Some((Uuid::parse_str(&r.uid).ok()?, Named::of(&r.kind, r.id)?)));
        Ok(named.collect())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use super::*;
    use crate::testutil::{add_file, file, store};

    fn names(facts: &[ListFacts]) -> Vec<&str> {
        let mut out: Vec<_> = facts.iter().map(|f| f.name.as_str()).collect();
        out.sort_unstable();
        out
    }

    #[tokio::test]
    async fn lists_are_over_their_scope_and_ids_say_what_they_name() {
        let (store, _dir) = store().await;
        for (n, (album, genre)) in [("Red", "Rock"), ("Blue", "Jazz")].into_iter().enumerate() {
            let mut f = file(&format!("{album}/1.opus"), album, u32::try_from(n).unwrap() + 1, Codec::Opus);
            f.tags.album = album.to_owned();
            f.tags.genres = vec![genre.to_owned()];
            add_file(&store, &f).await;
        }
        let all = store.song_facts(&ListScope::default()).await.unwrap();
        assert_eq!(all.len(), 2);
        let albums = store.album_facts(&ListScope::default()).await.unwrap();
        assert_eq!(names(&albums), ["Blue", "Red"]);

        let jazz = store.genre_named("jazz").await.unwrap().unwrap();
        let of_jazz = ListScope { genres: Some(vec![jazz.raw()]), ..ListScope::default() };
        assert_eq!(names(&store.album_facts(&of_jazz).await.unwrap()), ["Blue"]);
        assert_eq!(store.song_facts(&of_jazz).await.unwrap().len(), 1);
        assert_eq!(store.artist_facts(true, &of_jazz).await.unwrap().len(), 1);

        let blue = albums.iter().find(|a| a.name == "Blue").unwrap().id;
        let on_blue = ListScope { albums: Some(vec![blue]), ..ListScope::default() };
        assert_eq!(store.song_facts(&on_blue).await.unwrap()[0].album, "Blue");

        let row = store.album(Id::from_raw(blue)).await.unwrap().unwrap();
        let artist = row.artist_id.unwrap();
        let by = ListScope { album_artists: Some(vec![artist.raw()]), ..ListScope::default() };
        assert_eq!(store.album_facts(&by).await.unwrap().len(), 2);
        let nobody = ListScope { artists: Some(Vec::new()), ..ListScope::default() };
        assert!(store.album_facts(&nobody).await.unwrap().is_empty(), "no artist is not every artist");

        let (genre, _) = store.genre_ids().await.unwrap().into_iter().find(|(_, n)| n == "Jazz").unwrap();
        let found = store.named(&[row.uid.uuid(), genre.uuid(), Uuid::from_u128(7)]).await.unwrap();
        assert_eq!(found.get(&row.uid.uuid()), Some(&Named::Album(row.id)));
        assert_eq!(found.get(&genre.uuid()), Some(&Named::Genre(jazz)));
        assert_eq!(found.len(), 2);
        let album: String = sqlx::query_scalar(
            "SELECT g.uuid FROM release_group g JOIN release r ON r.release_group_id = g.id WHERE r.id = ?",
        )
        .bind(blue)
        .fetch_one(store.reader())
        .await
        .unwrap();
        let album = Uuid::parse_str(&album).unwrap();
        assert_eq!(store.named(&[album]).await.unwrap().get(&album), Some(&Named::Album(row.id)));
    }
}
