//! The song file (docs/design/DISCOVERY.md §11, `docs/scripts/song-map.py`): each song's numbers, made from public
//! listening data. Read when somebody's list is made and not kept in memory.

use std::path::Path;

use chorus_metadata::lookup::SourceError;
use chorus_metadata::songs::{Alike, FileSong, SongMap, SongsFuture};
use serde::Serialize;
use sqlx::Row;
use sqlx::sqlite::SqliteRow;

use crate::data_file::{DataFile, Kind};

const KIND: Kind = Kind { name: "song file", version: "2", at_once: 2 };
const AT_ONCE: i64 = 20_000;
const OF_ARTISTS: &str = "SELECT s.id, s.artist, a.mbid, s.mbid, s.title, s.credit, s.famous, s.unit, s.v
    FROM json_each(?) j JOIN artist a ON a.mbid = j.value JOIN song s ON s.artist = a.id ORDER BY s.id";
const OF_IDS: &str = "SELECT s.id, s.artist, a.mbid, s.mbid, s.title, s.credit, s.famous, s.unit, s.v
    FROM json_each(?) j JOIN song s ON s.id = j.value JOIN artist a ON a.id = s.artist";

#[derive(Debug)]
pub struct SongFile(DataFile);

fn json(list: &impl Serialize) -> String {
    serde_json::to_string(list).unwrap_or_else(|_| "[]".to_owned())
}

/// The song's numbers: signed bytes, each worth `unit`.
fn numbers(v: &[u8], unit: f32) -> impl Iterator<Item = f32> {
    v.iter().map(move |b| f32::from(b.cast_signed()) * unit)
}

fn song(row: &SqliteRow) -> Result<FileSong, sqlx::Error> {
    Ok(FileSong {
        id: row.try_get(0)?,
        artist: row.try_get(1)?,
        artist_mbid: row.try_get(2)?,
        mbid: row.try_get(3)?,
        title: row.try_get(4)?,
        credit: row.try_get(5)?,
        famous: row.try_get(6)?,
        place: numbers(row.try_get(8)?, row.try_get(7)?).collect(),
    })
}

impl SongFile {
    pub async fn open(path: &Path) -> Result<Self, SourceError> {
        Ok(Self(DataFile::open(KIND, path).await?))
    }

    /// Whole songs, by a query whose one value is a JSON list.
    async fn read(&self, query: &'static str, list: &impl Serialize) -> Result<Vec<FileSong>, sqlx::Error> {
        let rows = sqlx::query(query).bind(json(list)).fetch_all(&self.0.db().await).await?;
        rows.iter().map(song).collect()
    }

    async fn compared(&self, taste: &[f32]) -> Result<Vec<Alike>, sqlx::Error> {
        let db = self.0.db().await;
        let mut out: Vec<Alike> = Vec::new();
        loop {
            // In parts, as all of them at once are some 100 MB.
            let rows = sqlx::query("SELECT id, artist, share, unit, v FROM song WHERE id > ? ORDER BY id LIMIT ?")
                .bind(out.last().map_or(0, |a| a.song))
                .bind(AT_ONCE)
                .fetch_all(&db)
                .await?;
            if rows.is_empty() {
                return Ok(out);
            }
            for row in rows {
                let near = numbers(row.try_get(4)?, row.try_get(3)?).zip(taste).map(|(a, b)| a * b).sum();
                out.push(Alike { song: row.try_get(0)?, artist: row.try_get(1)?, share: row.try_get(2)?, near });
            }
        }
    }

    async fn known(&self, artists: &[String]) -> Result<Vec<(String, i64)>, sqlx::Error> {
        sqlx::query_as("SELECT a.mbid, a.id FROM json_each(?) j JOIN artist a ON a.mbid = j.value")
            .bind(json(&artists))
            .fetch_all(&self.0.db().await)
            .await
    }
}

impl SongMap for SongFile {
    fn by_artists<'a>(&'a self, artists: &'a [String]) -> SongsFuture<'a, Vec<FileSong>> {
        Box::pin(async move { self.read(OF_ARTISTS, &artists).await.map_err(|e| KIND.failed(&e)) })
    }

    fn numbers<'a>(&'a self, artists: &'a [String]) -> SongsFuture<'a, Vec<(String, i64)>> {
        Box::pin(async move { self.known(artists).await.map_err(|e| KIND.failed(&e)) })
    }

    fn beside<'a>(&'a self, taste: &'a [f32]) -> SongsFuture<'a, Vec<Alike>> {
        Box::pin(async move { self.compared(taste).await.map_err(|e| KIND.failed(&e)) })
    }

    fn songs<'a>(&'a self, ids: &'a [i64]) -> SongsFuture<'a, Vec<FileSong>> {
        Box::pin(async move { self.read(OF_IDS, &ids).await.map_err(|e| KIND.failed(&e)) })
    }
}

#[cfg(test)]
mod tests {
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePool};

    use super::*;

    /// As docs/scripts/song-map.py writes it.
    const FILE: &str = "
        CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
        INSERT INTO meta VALUES ('schema_version', '2');
        CREATE TABLE artist (id INTEGER PRIMARY KEY, mbid TEXT NOT NULL UNIQUE);
        CREATE TABLE song (id INTEGER PRIMARY KEY, artist INTEGER NOT NULL, mbid TEXT NOT NULL, title TEXT NOT NULL,
            credit TEXT NOT NULL, share REAL NOT NULL, famous INTEGER NOT NULL, unit REAL NOT NULL, v BLOB NOT NULL);
        INSERT INTO artist VALUES (1, 'a'), (2, 'b');
        INSERT INTO song VALUES (1, 1, 'r1', 'One', 'A', 1.0, 1, 0.5, x'02FE'), (2, 1, 'r2', 'Two', 'A', 0.25, 0, 1.0, x'0001'),
            (3, 2, 'r3', 'Three', 'B & A', 1.0, 0, 0.5, x'7F80');";

    async fn file(sql: &str) -> (tempfile::TempDir, Result<SongFile, SourceError>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song-map.db");
        let options = SqliteConnectOptions::new().filename(&path).create_if_missing(true);
        let db = SqlitePool::connect_with(options).await.unwrap();
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned())).execute(&db).await.unwrap();
        db.close().await;
        let opened = SongFile::open(&path).await;
        (dir, opened)
    }

    #[tokio::test]
    async fn songs_are_found_by_artist_and_stand_beside_a_taste() {
        let (_dir, songs) = file(FILE).await;
        let songs = songs.unwrap();
        let of = songs.by_artists(&["a".to_owned(), "nobody".to_owned()]).await.unwrap();
        assert_eq!(
            of.iter().map(|s| (s.title.as_str(), s.place.clone())).collect::<Vec<_>>(),
            [("One", vec![1.0, -1.0]), ("Two", vec![0.0, 1.0])]
        );
        assert_eq!(of.iter().map(|s| s.famous).collect::<Vec<_>>(), [true, false]);
        let near = songs.beside(&[2.0, 1.0]).await.unwrap();
        let near: Vec<_> = near.iter().map(|a| (a.song, a.artist, a.share, a.near)).collect();
        assert_eq!(near, [(1, 1, 1.0, 1.0), (2, 1, 0.25, 1.0), (3, 2, 1.0, 63.0)]);
        let three = songs.songs(&[3, 9]).await.unwrap();
        assert_eq!((three.len(), three[0].credit.as_str(), three[0].artist_mbid.as_str()), (1, "B & A", "b"));
        assert_eq!(songs.numbers(&["b".to_owned(), "x".to_owned()]).await.unwrap(), [("b".to_owned(), 2)]);
    }

    #[tokio::test]
    async fn a_map_of_music_in_its_place_is_refused() {
        let (_dir, songs) = file("CREATE TABLE meta (key TEXT, value TEXT);").await;
        assert!(songs.unwrap_err().message.starts_with("song file: "));
    }
}
