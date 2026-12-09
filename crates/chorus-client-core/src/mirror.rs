//! The local SQLite mirror (docs/design/CLIENT-CORE.md §Mirror): copies of what the server
//! answered, the sync cursor, and the play-event outbox. One file per server and user.
//!
//! Writes go through [`MirrorTx`], so the sync engine applies a page's rows **and** its cursor
//! in one transaction: a crash leaves the old cursor and the page is simply applied again.
//! Queries are runtime-checked (`sqlx::query`): the workspace's offline query data describes the
//! server's schema, not this one. Every query is exercised by a test.

use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use chorus_domain::audio::Codec;
use chorus_domain::id::{ArtistUid, RecordingUid, ReleaseUid, TrackUid, Uid};
use chorus_domain::like::Feeling;
use chorus_wire::library::{AlbumDto, AlbumPage, ArtistDto, TrackDto};
use chorus_wire::likes::LikeDto;
use chorus_wire::queue::QueueDto;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Row, Sqlite, Transaction};
use thiserror::Error;

static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// The track query with a static tail (sqlx accepts only static SQL strings: no injection by
/// construction).
macro_rules! track_select {
    ($tail:literal) => {
        concat!(
            "SELECT id, recording_id, album_id, title, artist, artist_id, disc, number, year, duration_ms, codec, bitrate_kbps
             FROM track ",
            $tail
        )
    };
}

#[derive(Debug, Error)]
pub enum MirrorError {
    #[error("mirror database: {0}")]
    Db(#[from] sqlx::Error),
    #[error("mirror database migration: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    /// Opening another server's or user's mirror would mix two libraries.
    #[error("this mirror belongs to {server} as {user}; open the one for {wanted}")]
    Foreign { server: String, user: String, wanted: String },
    /// A row this crate wrote that it can't read back (a bug, or a hand-edited file).
    #[error("mirror row is corrupt: {0}")]
    Corrupt(String),
}

pub type Result<T, E = MirrorError> = std::result::Result<T, E>;

/// Where the sync engine is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncState {
    /// The last change seq applied; `None` until the first snapshot finished.
    pub cursor: Option<i64>,
    /// A snapshot in progress will continue from here.
    pub snapshot_from: Option<i64>,
}

/// A mirrored track (a [`chorus_wire::library::TrackDto`] without its short-lived signed URL).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub id: TrackUid,
    pub recording: RecordingUid,
    pub album: ReleaseUid,
    pub title: String,
    pub artist: String,
    pub artist_id: Option<ArtistUid>,
    pub disc: Option<u32>,
    pub number: Option<u32>,
    pub year: Option<i32>,
    pub duration_ms: Option<u64>,
    pub codec: Codec,
    pub bitrate_kbps: Option<u32>,
}

/// A mirrored album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Album {
    pub id: ReleaseUid,
    pub name: String,
    pub artist: String,
    pub artist_id: Option<ArtistUid>,
    pub year: Option<i32>,
    pub track_count: u32,
    pub duration_ms: u64,
}

/// How much is mirrored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub artists: u64,
    pub albums: u64,
    pub tracks: u64,
    pub likes: u64,
}

/// The mirror database.
#[derive(Debug, Clone)]
pub struct Mirror {
    pool: SqlitePool,
}

impl Mirror {
    /// Open (or create) the mirror at `path` for `server` and `user`. A file that belongs to
    /// another server or user is refused, never reused.
    pub async fn open(path: &Path, server: &str, user: &str) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| MirrorError::Db(sqlx::Error::Io(e)))?;
        }
        let opts = SqliteConnectOptions::from_str("sqlite:")?
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));
        // A few connections: the UI reads while sync or the outbox writes (WAL lets them).
        let pool = SqlitePoolOptions::new().max_connections(4).connect_with(opts).await?;
        MIGRATOR.run(&pool).await?;
        let mirror = Self { pool };
        mirror.claim(server, user).await?;
        Ok(mirror)
    }

    async fn claim(&self, server: &str, user: &str) -> Result<()> {
        sqlx::query("INSERT OR IGNORE INTO sync_state (id, server, user_name) VALUES (1, ?, ?)")
            .bind(server)
            .bind(user)
            .execute(&self.pool)
            .await?;
        let row = sqlx::query("SELECT server, user_name FROM sync_state WHERE id = 1").fetch_one(&self.pool).await?;
        let (s, u): (String, String) = (row.try_get(0)?, row.try_get(1)?);
        if s != server || u != user {
            return Err(MirrorError::Foreign { server: s, user: u, wanted: format!("{server} as {user}") });
        }
        Ok(())
    }

    pub(crate) fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    pub async fn state(&self) -> Result<SyncState> {
        let row =
            sqlx::query("SELECT cursor, snapshot_from FROM sync_state WHERE id = 1").fetch_one(&self.pool).await?;
        Ok(SyncState { cursor: row.try_get(0)?, snapshot_from: row.try_get(1)? })
    }

    /// Start a write transaction.
    pub async fn write(&self) -> Result<MirrorTx> {
        let mut tx = self.pool.begin().await?;
        let snap: i64 = sqlx::query_scalar("SELECT snap FROM sync_state WHERE id = 1").fetch_one(&mut *tx).await?;
        Ok(MirrorTx { tx, snap })
    }

    pub async fn counts(&self) -> Result<Counts> {
        let row = sqlx::query(
            "SELECT (SELECT count(*) FROM artist), (SELECT count(*) FROM album), (SELECT count(*) FROM track),
                    (SELECT count(*) FROM liked)",
        )
        .fetch_one(&self.pool)
        .await?;
        let n = |i: usize| -> Result<u64> { Ok(u64::try_from(row.try_get::<i64, _>(i)?).unwrap_or(0)) };
        Ok(Counts { artists: n(0)?, albums: n(1)?, tracks: n(2)?, likes: n(3)? })
    }

    /// Every artist, by name.
    pub async fn artists(&self) -> Result<Vec<(ArtistUid, String)>> {
        let rows =
            sqlx::query("SELECT id, name FROM artist ORDER BY name COLLATE NOCASE, id").fetch_all(&self.pool).await?;
        rows.iter().map(|r| Ok((uid(r.try_get::<&str, _>(0)?)?, r.try_get(1)?))).collect()
    }

    /// Every album, by name.
    pub async fn albums(&self) -> Result<Vec<Album>> {
        let rows = sqlx::query(
            "SELECT id, name, artist, artist_id, year, track_count, duration_ms FROM album ORDER BY name COLLATE NOCASE, id",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(album_of).collect()
    }

    /// An album's tracks in disc/number order (the server's album order); empty when unknown.
    pub async fn album_tracks(&self, album: ReleaseUid) -> Result<Vec<Track>> {
        let rows =
            sqlx::query(track_select!("WHERE album_id = ? ORDER BY COALESCE(disc, 1), COALESCE(number, 0), title, id"))
                .bind(album.to_string())
                .fetch_all(&self.pool)
                .await?;
        rows.iter().map(track_of).collect()
    }

    pub async fn track(&self, id: TrackUid) -> Result<Option<Track>> {
        let row = sqlx::query(track_select!("WHERE id = ?")).bind(id.to_string()).fetch_optional(&self.pool).await?;
        row.as_ref().map(track_of).transpose()
    }

    /// The albums whose mirrored tracks are appearances of `recording`.
    pub async fn albums_holding(&self, recording: RecordingUid) -> Result<Vec<ReleaseUid>> {
        let rows = sqlx::query_scalar::<_, String>(
            "SELECT DISTINCT album_id FROM track WHERE recording_id = ? ORDER BY album_id",
        )
        .bind(recording.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(|s| uid(s)).collect()
    }

    pub async fn feeling(&self, recording: RecordingUid) -> Result<Option<Feeling>> {
        let f: Option<String> = sqlx::query_scalar("SELECT feeling FROM liked WHERE recording_id = ?")
            .bind(recording.to_string())
            .fetch_optional(&self.pool)
            .await?;
        f.map(|s| Feeling::parse(&s).ok_or_else(|| MirrorError::Corrupt(format!("feeling {s:?}")))).transpose()
    }

    /// The server's queue as last fetched.
    pub async fn queue(&self) -> Result<Option<QueueDto>> {
        let body: Option<String> =
            sqlx::query_scalar("SELECT body FROM queue WHERE id = 1").fetch_optional(&self.pool).await?;
        body.map(|b| serde_json::from_str(&b).map_err(|e| MirrorError::Corrupt(format!("queue: {e}")))).transpose()
    }
}

fn album_of(r: &sqlx::sqlite::SqliteRow) -> Result<Album> {
    Ok(Album {
        id: uid(r.try_get::<&str, _>(0)?)?,
        name: r.try_get(1)?,
        artist: r.try_get(2)?,
        artist_id: r.try_get::<Option<&str>, _>(3)?.map(uid).transpose()?,
        year: r.try_get(4)?,
        track_count: r.try_get(5)?,
        duration_ms: u64::try_from(r.try_get::<i64, _>(6)?).unwrap_or(0),
    })
}

fn track_of(r: &sqlx::sqlite::SqliteRow) -> Result<Track> {
    let codec: String = r.try_get(10)?;
    Ok(Track {
        id: uid(r.try_get::<&str, _>(0)?)?,
        recording: uid(r.try_get::<&str, _>(1)?)?,
        album: uid(r.try_get::<&str, _>(2)?)?,
        title: r.try_get(3)?,
        artist: r.try_get(4)?,
        artist_id: r.try_get::<Option<&str>, _>(5)?.map(uid).transpose()?,
        disc: r.try_get(6)?,
        number: r.try_get(7)?,
        year: r.try_get(8)?,
        duration_ms: r.try_get::<Option<i64>, _>(9)?.and_then(|d| u64::try_from(d).ok()),
        codec: Codec::parse(&codec).ok_or_else(|| MirrorError::Corrupt(format!("codec {codec:?}")))?,
        bitrate_kbps: r.try_get(11)?,
    })
}

/// A uuid this crate wrote, read back typed.
fn uid<T>(s: &str) -> Result<Uid<T>> {
    Uid::parse(s).map_err(|_| MirrorError::Corrupt(format!("id {s:?}")))
}

fn i64_of(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// One write transaction on the mirror (see the module docs).
#[derive(Debug)]
pub struct MirrorTx {
    tx: Transaction<'static, Sqlite>,
    /// The snapshot generation rows written now are marked with.
    snap: i64,
}

impl MirrorTx {
    pub async fn upsert_artist(&mut self, a: &ArtistDto) -> Result<()> {
        sqlx::query(
            "INSERT INTO artist (id, name, album_count, snap) VALUES (?, ?, ?, ?)
             ON CONFLICT (id) DO UPDATE SET name = excluded.name, album_count = excluded.album_count, snap = excluded.snap",
        )
        .bind(a.id.to_string())
        .bind(&a.name)
        .bind(a.album_count)
        .bind(self.snap)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn delete_artist(&mut self, id: ArtistUid) -> Result<()> {
        sqlx::query("DELETE FROM artist WHERE id = ?").bind(id.to_string()).execute(&mut *self.tx).await?;
        Ok(())
    }

    /// An album from a list (its tracks, if known, are kept).
    pub async fn upsert_album(&mut self, a: &AlbumDto) -> Result<()> {
        sqlx::query(
            "INSERT INTO album (id, name, artist, artist_id, year, track_count, duration_ms, snap) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (id) DO UPDATE SET name = excluded.name, artist = excluded.artist, artist_id = excluded.artist_id,
                year = excluded.year, track_count = excluded.track_count, duration_ms = excluded.duration_ms,
                snap = excluded.snap",
        )
        .bind(a.id.to_string())
        .bind(&a.name)
        .bind(&a.artist)
        .bind(a.artist_id.map(|u| u.to_string()))
        .bind(a.year)
        .bind(a.track_count)
        .bind(i64_of(a.duration_ms))
        .bind(self.snap)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// An album page: the album, and its track list replaced by the page's.
    pub async fn put_album_page(&mut self, page: &AlbumPage) -> Result<()> {
        self.upsert_album(&page.album).await?;
        let id = page.album.id.to_string();
        sqlx::query("DELETE FROM track WHERE album_id = ?").bind(id).execute(&mut *self.tx).await?;
        for t in &page.tracks {
            self.upsert_track(t).await?;
        }
        Ok(())
    }

    /// A track, if its album is mirrored; returns whether it was written. A track listed before
    /// its album exists here (an album added during a full copy, after the album pass) is
    /// skipped: the change log from the snapshot's cursor brings the album page later.
    pub async fn upsert_track(&mut self, t: &TrackDto) -> Result<bool> {
        let done = sqlx::query(
            "INSERT INTO track (id, album_id, recording_id, title, artist, artist_id, disc, number, year, duration_ms,
                                codec, bitrate_kbps, snap)
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13 WHERE EXISTS (SELECT 1 FROM album WHERE id = ?2)
             ON CONFLICT (id) DO UPDATE SET album_id = excluded.album_id, recording_id = excluded.recording_id,
                title = excluded.title, artist = excluded.artist, artist_id = excluded.artist_id, disc = excluded.disc,
                number = excluded.number, year = excluded.year, duration_ms = excluded.duration_ms,
                codec = excluded.codec, bitrate_kbps = excluded.bitrate_kbps, snap = excluded.snap",
        )
        .bind(t.id.to_string())
        .bind(t.album_id.to_string())
        .bind(t.recording.to_string())
        .bind(&t.title)
        .bind(&t.artist)
        .bind(t.artist_id.map(|u| u.to_string()))
        .bind(t.disc)
        .bind(t.number)
        .bind(t.year)
        .bind(t.duration_ms.map(i64_of))
        .bind(t.codec.as_str())
        .bind(t.bitrate_kbps)
        .bind(self.snap)
        .execute(&mut *self.tx)
        .await?
        .rows_affected();
        Ok(done > 0)
    }

    /// Remove an album and (by cascade) its tracks.
    pub async fn delete_album(&mut self, id: ReleaseUid) -> Result<()> {
        sqlx::query("DELETE FROM album WHERE id = ?").bind(id.to_string()).execute(&mut *self.tx).await?;
        Ok(())
    }

    /// Replace every like with `likes` (likes of tracks chorus doesn't have are skipped).
    pub async fn set_likes(&mut self, likes: &[LikeDto]) -> Result<()> {
        sqlx::query("DELETE FROM liked").execute(&mut *self.tx).await?;
        for l in likes {
            if let Some(rec) = l.recording {
                sqlx::query("INSERT OR REPLACE INTO liked (recording_id, feeling) VALUES (?, ?)")
                    .bind(rec.to_string())
                    .bind(l.feeling.as_str())
                    .execute(&mut *self.tx)
                    .await?;
            }
        }
        Ok(())
    }

    pub async fn set_queue(&mut self, q: &QueueDto) -> Result<()> {
        let body = serde_json::to_string(q).map_err(|e| MirrorError::Corrupt(format!("queue: {e}")))?;
        sqlx::query("INSERT OR REPLACE INTO queue (id, body) VALUES (1, ?)").bind(body).execute(&mut *self.tx).await?;
        Ok(())
    }

    /// The new cursor, committed with this transaction's rows.
    pub async fn set_cursor(&mut self, cursor: i64) -> Result<()> {
        sqlx::query("UPDATE sync_state SET cursor = ? WHERE id = 1").bind(cursor).execute(&mut *self.tx).await?;
        Ok(())
    }

    /// Start a snapshot that will continue the log from `from`: a new generation, so rows the
    /// snapshot doesn't see again can be swept at the end. Rows written from now on carry it.
    pub async fn begin_snapshot(&mut self, from: i64) -> Result<()> {
        self.snap += 1;
        sqlx::query("UPDATE sync_state SET snapshot_from = ?, snap = ? WHERE id = 1")
            .bind(from)
            .bind(self.snap)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    /// Finish the snapshot: drop what it didn't see, set the cursor to where it started.
    pub async fn finish_snapshot(&mut self) -> Result<i64> {
        let from: Option<i64> =
            sqlx::query_scalar("SELECT snapshot_from FROM sync_state WHERE id = 1").fetch_one(&mut *self.tx).await?;
        let from = from.ok_or_else(|| MirrorError::Corrupt("finishing a snapshot that never began".into()))?;
        sqlx::query("DELETE FROM track WHERE snap <> ?").bind(self.snap).execute(&mut *self.tx).await?;
        sqlx::query("DELETE FROM album WHERE snap <> ?").bind(self.snap).execute(&mut *self.tx).await?;
        sqlx::query("DELETE FROM artist WHERE snap <> ?").bind(self.snap).execute(&mut *self.tx).await?;
        sqlx::query("UPDATE sync_state SET cursor = ?, snapshot_from = NULL WHERE id = 1")
            .bind(from)
            .execute(&mut *self.tx)
            .await?;
        Ok(from)
    }

    pub async fn commit(self) -> Result<()> {
        self.tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::queue::{QueueVersion, Repeat};

    use super::*;

    /// Fixed public ids for these tests (`…0005` for "5").
    fn n<T>(i: i64) -> Uid<T> {
        Uid::from_u128(u128::from(i.unsigned_abs()))
    }

    fn num<T>(u: Uid<T>) -> i64 {
        i64::try_from(u.uuid().as_u128()).unwrap_or(-1)
    }

    fn album(id: i64, name: &str) -> AlbumDto {
        AlbumDto {
            id: n(id),
            name: name.into(),
            artist: "Burial".into(),
            artist_id: Some(n(1)),
            year: Some(2007),
            track_count: 1,
            duration_ms: 200_000,
            cover_url: Some("/cover/1?sig=x".into()),
        }
    }

    fn track(id: i64, album: i64, rec: i64) -> TrackDto {
        TrackDto {
            id: n(id),
            recording: n(rec),
            title: format!("t{id}"),
            artist: "Burial".into(),
            artist_id: Some(n(1)),
            album: "Untrue".into(),
            album_id: n(album),
            disc: Some(1),
            number: Some(u32::try_from(id).unwrap()),
            year: Some(2007),
            duration_ms: Some(200_000),
            codec: Codec::Opus,
            bitrate_kbps: Some(160),
            stream_url: Some("/stream/1?sig=x".into()),
        }
    }

    async fn open(dir: &Path) -> Mirror {
        Mirror::open(&dir.join("m/mirror.db"), "https://a", "owner").await.unwrap()
    }

    #[tokio::test]
    async fn pages_replace_tracks_and_snapshots_sweep_what_they_did_not_see() {
        let dir = tempfile::tempdir().unwrap();
        let m = open(dir.path()).await;
        assert_eq!(m.state().await.unwrap(), SyncState { cursor: None, snapshot_from: None });

        let mut tx = m.write().await.unwrap();
        tx.begin_snapshot(10).await.unwrap();
        tx.upsert_artist(&ArtistDto { id: n(1), name: "Burial".into(), album_count: 2 }).await.unwrap();
        tx.put_album_page(&AlbumPage { album: album(5, "Untrue"), tracks: vec![track(1, 5, 7), track(2, 5, 8)] })
            .await
            .unwrap();
        tx.upsert_album(&album(6, "Rival Dealer")).await.unwrap();
        assert!(tx.upsert_track(&track(3, 6, 9)).await.unwrap());
        assert!(!tx.upsert_track(&track(4, 99, 9)).await.unwrap(), "no album 99 here: skipped");
        tx.commit().await.unwrap();
        let mut tx = m.write().await.unwrap();
        assert_eq!(tx.finish_snapshot().await.unwrap(), 10);
        tx.commit().await.unwrap();
        assert_eq!(m.state().await.unwrap(), SyncState { cursor: Some(10), snapshot_from: None });
        assert_eq!(m.counts().await.unwrap(), Counts { artists: 1, albums: 2, tracks: 3, likes: 0 });
        assert_eq!(m.albums_holding(n(8)).await.unwrap(), vec![n(5)]);
        let t = m.track(n(2)).await.unwrap().unwrap();
        assert_eq!((t.recording, t.codec, t.album), (n(8), Codec::Opus, n(5)));

        // A page replaces the track list (track 2 left the album).
        let mut tx = m.write().await.unwrap();
        tx.put_album_page(&AlbumPage { album: album(5, "Untrue"), tracks: vec![track(1, 5, 7)] }).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(m.album_tracks(n(5)).await.unwrap().len(), 1);

        // Tracks come back in disc/number order whatever order they were written in.
        let mut tx = m.write().await.unwrap();
        tx.upsert_track(&track(12, 5, 12)).await.unwrap();
        tx.upsert_track(&track(2, 5, 8)).await.unwrap();
        tx.commit().await.unwrap();
        let ids: Vec<i64> = m.album_tracks(n(5)).await.unwrap().iter().map(|t| num(t.id)).collect();
        assert_eq!(ids, [1, 2, 12]);

        // A second snapshot that sees only album 5 and track 1 sweeps album 6, tracks 2 and 12,
        // and keeps the artist it saw.
        let mut tx = m.write().await.unwrap();
        tx.begin_snapshot(20).await.unwrap();
        tx.upsert_artist(&ArtistDto { id: n(1), name: "Burial".into(), album_count: 1 }).await.unwrap();
        tx.upsert_album(&album(5, "Untrue")).await.unwrap();
        tx.upsert_track(&track(1, 5, 7)).await.unwrap();
        assert_eq!(tx.finish_snapshot().await.unwrap(), 20);
        tx.commit().await.unwrap();
        assert_eq!(m.counts().await.unwrap(), Counts { artists: 1, albums: 1, tracks: 1, likes: 0 });
    }

    #[tokio::test]
    async fn likes_queue_and_foreign_files() {
        let dir = tempfile::tempdir().unwrap();
        let m = open(dir.path()).await;
        let mut tx = m.write().await.unwrap();
        let like = |feeling, recording| LikeDto {
            feeling,
            recording,
            artist: None,
            title: None,
            release: None,
            recording_mbid: None,
            updated_at: chorus_domain::time::UnixMs(0),
        };
        tx.set_likes(&[like(Feeling::Love, Some(n(7))), like(Feeling::Hate, None)]).await.unwrap();
        let q =
            QueueDto { version: QueueVersion(3), entries: vec![], current: None, repeat: Repeat::All, position_ms: 5 };
        tx.set_queue(&q).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(m.feeling(n(7)).await.unwrap(), Some(Feeling::Love));
        assert_eq!(m.feeling(n(8)).await.unwrap(), None);
        assert_eq!(m.queue().await.unwrap(), Some(q));
        drop(m);
        let other = Mirror::open(&dir.path().join("m/mirror.db"), "https://b", "owner").await;
        assert!(matches!(other, Err(MirrorError::Foreign { .. })), "{other:?}");
    }
}
