//! The map file (docs/design/RADIO.md, `docs/scripts/music-map.py`): one SQLite file made from public
//! listening data, opened read-only, absent on most servers.

use std::collections::HashMap;
use std::path::Path;

use chorus_metadata::lookup::SourceError;
use chorus_metadata::map::{
    MapArtist, MapFuture, MapName, MapNear, MapSong, MusicMap, NamesFuture, NearFuture, Surroundings,
};
use futures_util::future::{try_join_all, try_join3};
use serde::Serialize;
use sqlx::sqlite::SqlitePool;

use crate::data_file::{DataFile, Kind};

/// An artist's number, MusicBrainz id, key, name, genres and languages.
type ArtistRow = (i64, Option<String>, String, String, String, String);

/// Artists, songs by their artist, and pairs with how near they are.
type Told = (Vec<ArtistRow>, Vec<(i64, String)>, Vec<(i64, i64, f64)>);

const KIND: Kind = Kind { name: "map file", version: "1", at_once: 6 };
/// Artists nearest to the start that lead to others, and how many each leads to.
const LEADING: i64 = 25;
const LED_TO: i64 = 25;
/// Parts a long list is read in, at the same time: what the map says of an artist lies anywhere in the file, and one
/// after the other the first reads of a radio took seconds.
const AT_ONCE: usize = 4;

#[derive(Debug)]
pub struct MapFile(DataFile);

fn failed(e: &sqlx::Error) -> SourceError {
    KIND.failed(e)
}

fn words(json: &str) -> Vec<String> {
    serde_json::from_str(json).unwrap_or_default()
}

fn list<T: Serialize>(of: &[T]) -> String {
    serde_json::to_string(of).unwrap_or_else(|_| "[]".to_owned())
}

/// What `ask` answers for each part of `all`, in its order.
async fn in_parts<T: Sync, R, F>(all: &[T], ask: impl Fn(&[T]) -> F) -> Result<Vec<R>, sqlx::Error>
where
    F: Future<Output = Result<Vec<R>, sqlx::Error>>,
{
    let parts = all.chunks(all.len().div_ceil(AT_ONCE).max(1)).map(ask);
    Ok(try_join_all(parts).await?.into_iter().flatten().collect())
}

impl MapFile {
    pub async fn open(path: &Path) -> Result<Self, SourceError> {
        Ok(Self(DataFile::open(KIND, path).await?))
    }

    async fn ids(db: &SqlitePool, names: &[MapName]) -> Result<Vec<i64>, sqlx::Error> {
        let others = Self::has_other_names(db).await?;
        let mut out = Vec::new();
        for n in names {
            // By name only without an id: two bands can share one.
            let id: Option<i64> = sqlx::query_scalar(
                "SELECT id FROM artist WHERE mbid = ?1
                 UNION ALL SELECT id FROM (SELECT id FROM artist WHERE key = ?2 AND NOT EXISTS (SELECT 1 FROM artist WHERE mbid = ?1)
                                           ORDER BY listeners DESC LIMIT 1) LIMIT 1",
            )
            .bind(&n.mbid)
            .bind(&n.key)
            .fetch_optional(db)
            .await?;
            // "Hikaru Utada" is there as 宇多田ヒカル.
            let id = match id {
                None if others => {
                    sqlx::query_scalar("SELECT artist FROM other_name WHERE key = ?")
                        .bind(&n.key)
                        .fetch_optional(db)
                        .await?
                }
                id => id,
            };
            out.extend(id.filter(|i| !out.contains(i)));
        }
        Ok(out)
    }

    /// Whether a map tells an artist's names from the credits they share: those made since 2026-12-24.
    async fn has_other_names(db: &SqlitePool) -> Result<bool, sqlx::Error> {
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name = 'other_name')").fetch_one(db).await
    }

    async fn named(&self, key: &str) -> Result<Vec<MapArtist>, sqlx::Error> {
        let db = &self.0.db().await;
        // In an older map a joint credit stands for one of its artists.
        if !Self::has_other_names(db).await? {
            return Ok(Vec::new());
        }
        let rows: Vec<(i64, Option<String>, String, Option<String>)> = sqlx::query_as(
            "SELECT a.id, a.mbid, a.name, s.title FROM artist a LEFT JOIN song s ON s.artist = a.id
              WHERE a.key = ?1 OR a.id IN (SELECT artist FROM other_name WHERE key = ?1 AND credit = 0)
              ORDER BY a.listeners DESC, a.id, s.place",
        )
        .bind(key)
        .fetch_all(db)
        .await?;
        let mut out: Vec<(i64, MapArtist)> = Vec::new();
        for (id, mbid, name, title) in rows {
            if out.last().is_none_or(|(last, _)| *last != id) {
                out.push((id, MapArtist { mbid, key: key.to_owned(), name, ..MapArtist::default() }));
            }
            if let (Some((_, a)), Some(title)) = (out.last_mut(), title) {
                a.songs.push(MapSong { title });
            }
        }
        Ok(out.into_iter().map(|(_, a)| a).collect())
    }

    async fn near(&self, artists: &[String]) -> Result<Vec<MapNear>, sqlx::Error> {
        let db = &self.0.db().await;
        let ask = |part: &[String]| {
            sqlx::query_as(
                "SELECT a.mbid, a.name, b.mbid, b.name, n.share FROM json_each(?) j JOIN artist a ON a.mbid = j.value
               JOIN near n ON n.artist = a.id JOIN artist b ON b.id = n.other
              WHERE b.mbid IS NOT NULL ORDER BY j.key, n.place",
            )
            .bind(list(part))
            .fetch_all(db)
        };
        let rows: Vec<(String, String, String, String, f64)> = in_parts(artists, ask).await?;
        let near = |(from, from_name, to, name, near)| MapNear { from, from_name, to, name, near };
        Ok(rows.into_iter().map(near).collect())
    }

    /// The artists `ids`, their songs, and how near they are to each other. `all` is the same as a list for the file.
    async fn of_these(db: &SqlitePool, ids: &[i64], all: &str) -> Result<Told, sqlx::Error> {
        let artists = sqlx::query_as(
            "SELECT id, mbid, key, name, genres, languages FROM artist WHERE id IN (SELECT value FROM json_each(?))",
        )
        .bind(all)
        .fetch_all(db);
        let songs = in_parts(ids, |part| {
            sqlx::query_as(
                "SELECT artist, title FROM song WHERE artist IN (SELECT value FROM json_each(?)) ORDER BY artist, place",
            )
            .bind(list(part))
            .fetch_all(db)
        });
        let near = in_parts(ids, |part| {
            sqlx::query_as(
                "SELECT artist, other, share FROM near WHERE artist IN (SELECT value FROM json_each(?1))
                   AND other IN (SELECT value FROM json_each(?2))",
            )
            .bind(list(part))
            .bind(all)
            .fetch_all(db)
        });
        try_join3(artists, songs, near).await
    }

    async fn look(&self, names: &[MapName], most: usize) -> Result<Surroundings, sqlx::Error> {
        let db = &self.0.db().await;
        let start = Self::ids(db, names).await?;
        if start.is_empty() {
            return Ok(Surroundings::default());
        }
        let limit = i64::try_from(most.saturating_sub(start.len())).unwrap_or(i64::MAX);
        // The start's own, and those near the nearest of them: a radio that wanders needs somewhere to go.
        let ring: Vec<(i64,)> = sqlx::query_as(
            "WITH one AS MATERIALIZED (
                 SELECT n.other AS id, max(n.share) AS share FROM json_each(?1) j JOIN near n ON n.artist = j.value
                 GROUP BY 1 ORDER BY 2 DESC),
             two AS (
                 SELECT n.other AS id, max(o.share * n.share * 0.6) AS share
                 FROM (SELECT * FROM one LIMIT ?3) o JOIN near n ON n.artist = o.id AND n.place < ?4 GROUP BY 1)
             SELECT id FROM (SELECT * FROM one UNION ALL SELECT * FROM two)
             WHERE id NOT IN (SELECT value FROM json_each(?1))
             GROUP BY id ORDER BY max(share) DESC, id LIMIT ?2",
        )
        .bind(list(&start))
        .bind(limit)
        .bind(LEADING)
        .bind(LED_TO)
        .fetch_all(db)
        .await?;
        let ids: Vec<i64> = start.iter().copied().chain(ring.into_iter().map(|r| r.0)).collect();
        let all = list(&ids);
        let place: HashMap<i64, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        let mut artists = vec![MapArtist::default(); ids.len()];
        let (rows, songs, near) = Self::of_these(db, &ids, &all).await?;
        for (id, mbid, key, name, genres, languages) in rows {
            if let Some(a) = place.get(&id).and_then(|i| artists.get_mut(*i)) {
                *a = MapArtist {
                    mbid,
                    key,
                    name,
                    genres: words(&genres),
                    languages: words(&languages),
                    songs: Vec::new(),
                };
            }
        }
        for (artist, title) in songs {
            if let Some(a) = place.get(&artist).and_then(|i| artists.get_mut(*i)) {
                a.songs.push(MapSong { title });
            }
        }
        let near = near.into_iter().filter_map(|(a, b, n)| Some((*place.get(&a)?, *place.get(&b)?, n))).collect();
        Ok(Surroundings { artists, near, start: (0..start.len()).collect() })
    }
}

impl MusicMap for MapFile {
    fn around<'a>(&'a self, start: &'a [MapName], most: usize) -> MapFuture<'a> {
        Box::pin(async move { self.look(start, most).await.map_err(|e| failed(&e)) })
    }

    fn called<'a>(&'a self, key: &'a str) -> NamesFuture<'a> {
        Box::pin(async move { self.named(key).await.map_err(|e| failed(&e)) })
    }

    fn near_each<'a>(&'a self, artists: &'a [String]) -> NearFuture<'a> {
        Box::pin(async move { self.near(artists).await.map_err(|e| failed(&e)) })
    }
}

#[cfg(test)]
mod tests {
    use sqlx::sqlite::SqliteConnectOptions;

    use super::*;

    const FILE: &str = "
        CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
        INSERT INTO meta VALUES ('schema_version', '1'), ('artists', '4'), ('listeners', '9');
        CREATE TABLE artist (id INTEGER PRIMARY KEY, mbid TEXT, key TEXT NOT NULL, name TEXT NOT NULL,
            listeners INTEGER NOT NULL, genres TEXT NOT NULL, languages TEXT NOT NULL);
        CREATE TABLE near (artist INTEGER, place INTEGER, other INTEGER, share REAL, PRIMARY KEY (artist, place)) WITHOUT ROWID;
        CREATE TABLE song (artist INTEGER, place INTEGER, title TEXT, PRIMARY KEY (artist, place)) WITHOUT ROWID;
        INSERT INTO artist VALUES (1, 'm1', 'a', 'A', 50, '[\"folk\"]', '[\"it\"]'), (2, NULL, 'b', 'B', 40, '[]', '[]'),
            (3, NULL, 'c', 'C', 30, '[]', '[]'), (4, 'm4', 'a', 'A', 90, '[]', '[]');
        INSERT INTO near VALUES (1, 0, 2, 0.9), (2, 0, 3, 0.8), (3, 0, 2, 0.7);
        INSERT INTO song VALUES (2, 1, 'second'), (2, 0, 'first');";

    async fn file(sql: &str) -> (tempfile::TempDir, Result<MapFile, SourceError>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map.db");
        let db = SqlitePool::connect_with(SqliteConnectOptions::new().filename(&path).create_if_missing(true))
            .await
            .unwrap();
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned())).execute(&db).await.unwrap();
        db.close().await;
        let opened = MapFile::open(&path).await;
        (dir, opened)
    }

    #[tokio::test]
    async fn the_near_ones_and_those_near_them_are_around_a_start() {
        let (_dir, map) = file(FILE).await;
        let map = map.unwrap();
        let name = |mbid: Option<&str>, key: &str| MapName { mbid: mbid.map(ToOwned::to_owned), key: key.to_owned() };
        let s = map.around(&[name(Some("m1"), "a")], 10).await.unwrap();
        let names: Vec<_> = s.artists.iter().map(|a| a.name.as_str()).collect();
        assert_eq!((names, s.start), (vec!["A", "B", "C"], vec![0]));
        assert_eq!(s.near, [(0, 1, 0.9), (1, 2, 0.8), (2, 1, 0.7)]);
        assert_eq!(s.artists[1].songs.iter().map(|x| x.title.as_str()).collect::<Vec<_>>(), ["first", "second"]);
        assert_eq!(
            (s.artists[0].genres.as_slice(), s.artists[0].languages.as_slice()),
            (["folk".to_owned()].as_slice(), ["it".to_owned()].as_slice())
        );
        assert_eq!(map.around(&[name(Some("m1"), "a")], 2).await.unwrap().artists.len(), 2);
        // An id the map doesn't have: the best known one of the name.
        assert_eq!(map.around(&[name(Some("other"), "a")], 9).await.unwrap().artists[0].mbid.as_deref(), Some("m4"));
        assert_eq!(map.around(&[name(None, "nobody")], 9).await.unwrap(), Surroundings::default());
    }

    #[tokio::test]
    async fn those_near_each_artist_come_with_their_ids() {
        let more =
            "UPDATE artist SET mbid = 'm3' WHERE id = 3; INSERT INTO near VALUES (1, 1, 3, 0.4), (4, 0, 1, 1.5);";
        let (_dir, map) = file(&format!("{FILE} {more}")).await;
        let near = map.unwrap().near_each(&["m4".to_owned(), "m1".to_owned(), "nobody".to_owned()]).await.unwrap();
        let said: Vec<_> = near.iter().map(|n| (n.from.as_str(), n.to.as_str(), n.name.as_str(), n.near)).collect();
        assert_eq!(said, [("m4", "m1", "A", 1.5), ("m1", "m3", "C", 0.4)], "B has no id");
    }

    #[tokio::test]
    async fn an_artist_is_found_by_another_of_their_names() {
        let (_dir, map) = file(&format!(
            "{FILE} CREATE TABLE other_name (key TEXT PRIMARY KEY, artist INTEGER NOT NULL, credit INTEGER NOT NULL) WITHOUT ROWID;
             INSERT INTO other_name VALUES ('bee', 2, 0), ('b and somebody', 2, 1);"
        ))
        .await;
        let map = map.unwrap();
        let first = async |key: &str| {
            let found = map.around(&[MapName { mbid: None, key: key.to_owned() }], 1).await.unwrap();
            found.artists.first().map(|a| a.name.clone())
        };
        assert_eq!(first("bee").await.as_deref(), Some("B"));
        assert_eq!(first("b and somebody").await.as_deref(), Some("B"));
        assert_eq!(first("nobody").await, None);

        // Who somebody is: never by a joint credit, and not from a map that doesn't tell them apart.
        let called = async |map: &MapFile, key: &str| {
            let found = map.called(key).await.unwrap();
            found.into_iter().map(|a| (a.name, a.songs.len())).collect::<Vec<_>>()
        };
        assert_eq!(called(&map, "bee").await, [("B".to_owned(), 2)]);
        let both = map.called("a").await.unwrap();
        assert_eq!(both[0].mbid.as_deref(), Some("m4"), "the best known first");
        assert_eq!(both.len(), 2);
        assert_eq!(called(&map, "b and somebody").await, []);
        let (_dir, old) = file(FILE).await;
        assert_eq!(called(&old.unwrap(), "b").await, []);
    }

    #[tokio::test]
    async fn a_new_file_in_its_place_is_taken_up_and_a_broken_one_is_not() {
        let (dir, map) = file(FILE).await;
        let map = map.unwrap();
        let who = [MapName { mbid: Some("m1".to_owned()), key: "a".to_owned() }];
        let name = async || map.around(&who, 1).await.unwrap().artists[0].name.clone();
        let place = dir.path().join("map.db");
        let (other, _) = file(&FILE.replace("'a', 'A', 50", "'a', 'New A with a longer name', 50")).await;
        assert_eq!(name().await, "A");
        std::fs::rename(other.path().join("map.db"), &place).unwrap();
        assert_eq!(name().await, "New A with a longer name");
        let broken = dir.path().join("broken");
        std::fs::write(&broken, "not a map").unwrap();
        std::fs::rename(&broken, &place).unwrap();
        for _ in 0..3 {
            // Several at once need more than one connection.
            let all = tokio::join!(name(), name(), name());
            assert_eq!(all.0, "New A with a longer name", "the old one stays");
        }
    }

    #[tokio::test]
    async fn a_file_of_another_format_is_refused() {
        let (_dir, map) =
            file("CREATE TABLE meta (key TEXT, value TEXT); INSERT INTO meta VALUES ('schema_version', '9');").await;
        assert!(map.unwrap_err().message.contains("format \"9\""));
    }
}
