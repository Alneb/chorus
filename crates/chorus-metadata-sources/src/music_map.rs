//! The map file (docs/design/RADIO.md, `docs/scripts/music-map.py`): one SQLite file made from public
//! listening data, opened read-only, absent on most servers.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock};
use std::time::{Duration, SystemTime};

use chorus_domain::retry::RetryClass;
use chorus_metadata::lookup::SourceError;
use chorus_metadata::map::{MapArtist, MapFuture, MapName, MapSong, MusicMap, Surroundings};
use chorus_metadata::model::Source;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};
use tracing::{info, warn};

/// An artist's number, MusicBrainz id, key, name, genres and languages.
type ArtistRow = (i64, Option<String>, String, String, String, String);

const SCHEMA_VERSION: &str = "1";
/// Artists nearest to the start that lead to others, and how many each leads to.
const LEADING: i64 = 25;
const LED_TO: i64 = 25;

/// Which file it is: another one put in its place has another time or size.
type Stamp = (SystemTime, u64);

#[derive(Debug)]
pub struct MapFile {
    path: PathBuf,
    now: RwLock<(Stamp, SqlitePool)>,
}

fn stamp(path: &Path) -> std::io::Result<Stamp> {
    let m = std::fs::metadata(path)?;
    Ok((m.modified()?, m.len()))
}

fn failed(e: &sqlx::Error) -> SourceError {
    refused(format!("map file: {e}"))
}

fn refused(message: String) -> SourceError {
    // Its data are ListenBrainz's.
    SourceError { origin: Source::ListenBrainz, class: RetryClass::Permanent, message }
}

fn words(json: &str) -> Vec<String> {
    serde_json::from_str(json).unwrap_or_default()
}

async fn read(path: &Path) -> Result<SqlitePool, SourceError> {
    let options = SqliteConnectOptions::new().filename(path).read_only(true).busy_timeout(Duration::from_secs(5));
    // Opened once and kept: opened again later, it would be whatever file lies there by then.
    let pool = SqlitePoolOptions::new().min_connections(2).max_connections(2).idle_timeout(None).max_lifetime(None);
    let db = pool.connect_with(options).await.map_err(|e| failed(&e))?;
    let meta: HashMap<String, String> = sqlx::query_as("SELECT key, value FROM meta")
        .fetch_all(&db)
        .await
        .map_err(|e| failed(&e))?
        .into_iter()
        .collect();
    let version = meta.get("schema_version").map_or("", String::as_str);
    if version != SCHEMA_VERSION {
        return Err(refused(format!("the map file has format {version:?}, this chorus reads {SCHEMA_VERSION}")));
    }
    let of = |k: &str| meta.get(k).cloned().unwrap_or_default();
    info!(path = %path.display(), artists = of("artists"), listeners = of("listeners"), "music map opened");
    Ok(db)
}

impl MapFile {
    pub async fn open(path: &Path) -> Result<Self, SourceError> {
        let when = stamp(path).map_err(|e| refused(format!("map file: {e}")))?;
        Ok(Self { path: path.to_owned(), now: RwLock::new((when, read(path).await?)) })
    }

    /// The map as it is on the disk now: a new one is taken up without a restart. One that can't be read leaves
    /// the old one in use.
    async fn db(&self) -> SqlitePool {
        let (was, db) = self.now.read().unwrap_or_else(PoisonError::into_inner).clone();
        let Some(when) = stamp(&self.path).ok().filter(|w| *w != was) else { return db };
        let new = match read(&self.path).await {
            Ok(new) => new,
            Err(e) => {
                warn!(error = %e, "the new music map can't be read: the old one stays");
                db
            }
        };
        *self.now.write().unwrap_or_else(PoisonError::into_inner) = (when, new.clone());
        new
    }

    async fn ids(db: &SqlitePool, names: &[MapName]) -> Result<Vec<i64>, sqlx::Error> {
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
            out.extend(id.filter(|i| !out.contains(i)));
        }
        Ok(out)
    }

    async fn look(&self, names: &[MapName], most: usize) -> Result<Surroundings, sqlx::Error> {
        let db = &self.db().await;
        let start = Self::ids(db, names).await?;
        if start.is_empty() {
            return Ok(Surroundings::default());
        }
        let list = |ids: &[i64]| serde_json::to_string(ids).unwrap_or_else(|_| "[]".to_owned());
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
        let rows: Vec<ArtistRow> = sqlx::query_as(
            "SELECT id, mbid, key, name, genres, languages FROM artist WHERE id IN (SELECT value FROM json_each(?))",
        )
        .bind(&all)
        .fetch_all(db)
        .await?;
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
        let songs: Vec<(i64, String)> = sqlx::query_as(
            "SELECT artist, title FROM song WHERE artist IN (SELECT value FROM json_each(?)) ORDER BY artist, place",
        )
        .bind(&all)
        .fetch_all(db)
        .await?;
        for (artist, title) in songs {
            if let Some(a) = place.get(&artist).and_then(|i| artists.get_mut(*i)) {
                a.songs.push(MapSong { title });
            }
        }
        let near: Vec<(i64, i64, f64)> = sqlx::query_as(
            "SELECT artist, other, share FROM near WHERE artist IN (SELECT value FROM json_each(?1))
               AND other IN (SELECT value FROM json_each(?1))",
        )
        .bind(&all)
        .fetch_all(db)
        .await?;
        let near = near.into_iter().filter_map(|(a, b, n)| Some((*place.get(&a)?, *place.get(&b)?, n))).collect();
        Ok(Surroundings { artists, near, start: (0..start.len()).collect() })
    }
}

impl MusicMap for MapFile {
    fn around<'a>(&'a self, start: &'a [MapName], most: usize) -> MapFuture<'a> {
        Box::pin(async move { self.look(start, most).await.map_err(|e| failed(&e)) })
    }
}

#[cfg(test)]
mod tests {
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
