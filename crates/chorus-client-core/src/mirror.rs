//! The local SQLite mirror (docs/design/MIRROR.md): what the server's GET routes answered, stored
//! as their DTOs, the sync cursor, and the play-event outbox. One file per server and user.
//!
//! **Documents.** Every mirrored answer is a [`Doc`]: a detail page (an album, an edition, a
//! recording, its copies, an artist profile, a playlist) or a per-user list (playlists, likes,
//! stars, ratings, exclusions, the queue). Its body is the DTO's JSON with every signed URL cut at
//! `?` ([`unsigned`]): signatures expire and name a device generation, the path does not. Lists
//! are rebuilt from documents (the albums list from the album pages), never stored as pages.
//!
//! **References.** Each document records the entities it shows ([`Doc::refs`], typed, one match
//! arm per kind), so a change to one entity refetches every document embedding it.
//!
//! Writes go through [`MirrorTx`], so the sync engine applies a page's documents **and** its
//! cursor in one transaction: a crash leaves the old cursor and the page is simply applied again.
//! Queries are runtime-checked (`sqlx::query`): the workspace's offline query data describes the
//! server's schema, not this one. Every query is exercised by a test.

use std::collections::HashMap;
use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use chorus_domain::id::{TrackUid, Uid};
use chorus_wire::catalog::EditionPage;
use chorus_wire::queue::QueueDto;
use serde::de::DeserializeOwned;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Row, Sqlite, Transaction};
use thiserror::Error;
use tokio::sync::{Mutex, OwnedMutexGuard};

mod doc;
mod genres;
pub(crate) mod moved;
mod offline;
mod pending;
mod search;

pub use doc::{Doc, DocKey, DocKind, unsigned};

static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Merge redirects followed per read (a survivor merged again makes a chain).
const MAX_HOPS: usize = 8;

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

/// What the account may see, then what each kind of document can hold, in the order they are copied.
pub type Shapes = [i64; 7];

/// Where the sync engine is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SyncState {
    /// The last change seq applied; `None` until the first snapshot finished.
    pub cursor: Option<i64>,
    /// A snapshot in progress will continue from here.
    pub snapshot_from: Option<i64>,
    /// The server's mark of `snapshot_from`, or else of `cursor`.
    pub mark: Option<i64>,
    /// What the documents could hold when they were copied (`sync::Place`).
    pub shape: Option<i64>,
    /// The same, for each kind of document (`sync::Place`).
    pub shapes: Option<Shapes>,
    /// When the last sync pass completed (Unix ms).
    pub synced_at: Option<i64>,
    /// When it was last compared with the server, or copied whole (Unix ms).
    pub checked_at: Option<i64>,
}

/// The mirror database.
#[derive(Debug, Clone)]
pub struct Mirror {
    pool: SqlitePool,
    /// Who may write now ([`Mirror::writing`]).
    turn: Arc<Mutex<()>>,
}

/// The right to write, and the database to do it on. Held for one write or one short transaction; asking
/// for another one meanwhile would wait for itself.
#[derive(Debug)]
pub(crate) struct Writing {
    pool: SqlitePool,
    _turn: OwnedMutexGuard<()>,
}

impl std::ops::Deref for Writing {
    type Target = SqlitePool;
    fn deref(&self) -> &SqlitePool {
        &self.pool
    }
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
        let mirror = Self { pool, turn: Arc::default() };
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
        let row = sqlx::query(
            "SELECT cursor, snapshot_from, synced_at, mark, shape, shapes, checked_at FROM sync_state WHERE id = 1",
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(SyncState {
            cursor: row.try_get(0)?,
            snapshot_from: row.try_get(1)?,
            synced_at: row.try_get(2)?,
            mark: row.try_get(3)?,
            shape: row.try_get(4)?,
            shapes: row.try_get::<Option<String>, _>(5)?.and_then(|s| serde_json::from_str(&s).ok()),
            checked_at: row.try_get(6)?,
        })
    }

    /// Wait for one's turn to write: every write takes one, first come, first served. SQLite lets one
    /// writer in at a time, but has no line: who waits asks now and then, and while the library is copied,
    /// write after write, a play event asked for seconds without meeting a gap ("database is locked").
    pub(crate) async fn writing(&self) -> Writing {
        Writing { _turn: self.turn.clone().lock_owned().await, pool: self.pool.clone() }
    }

    /// Start a write transaction. `BEGIN IMMEDIATE` takes the write lock up front: a deferred
    /// one reads `sync_state` first, and its first write then fails with `SQLITE_BUSY_SNAPSHOT`
    /// (517, which `busy_timeout` does not retry) whenever the sync and the outbox overlap.
    pub async fn write(&self) -> Result<MirrorTx> {
        let turn = self.writing().await;
        let mut tx = turn.begin_with("BEGIN IMMEDIATE").await?;
        let snap: i64 = sqlx::query_scalar("SELECT snap FROM sync_state WHERE id = 1").fetch_one(&mut *tx).await?;
        Ok(MirrorTx { tx, snap, _turn: turn })
    }

    /// How many documents of each kind are mirrored, by kind.
    pub async fn counts(&self) -> Result<std::collections::BTreeMap<String, u64>> {
        let rows = sqlx::query("SELECT kind, count(*) FROM doc GROUP BY kind").fetch_all(&self.pool).await?;
        rows.iter()
            .map(|r| Ok((r.try_get::<String, _>(0)?, u64::try_from(r.try_get::<i64, _>(1)?).unwrap_or(0))))
            .collect()
    }

    /// How many documents of one kind are mirrored.
    pub async fn count(&self, kind: DocKind) -> Result<u64> {
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM doc WHERE kind = ?")
            .bind(kind.as_str())
            .fetch_one(&self.pool)
            .await?;
        Ok(u64::try_from(n).unwrap_or(0))
    }

    /// A stored document, decoded as `T` (the DTO its kind holds). A merged-away id answers
    /// with its survivor's document, as the server's 308 does.
    pub async fn get<T: DeserializeOwned>(&self, key: DocKey) -> Result<Option<T>> {
        let (kind, mut id) = (key.kind().as_str(), key.id());
        for _ in 0..MAX_HOPS {
            let body: Option<String> = sqlx::query_scalar("SELECT body FROM doc WHERE kind = ? AND id = ?")
                .bind(kind)
                .bind(&id)
                .fetch_optional(&self.pool)
                .await?;
            if let Some(b) = body {
                return decode(key, &b).map(Some);
            }
            let into: Option<String> = sqlx::query_scalar("SELECT into_id FROM doc_moved WHERE kind = ? AND id = ?")
                .bind(kind)
                .bind(&id)
                .fetch_optional(&self.pool)
                .await?;
            match into {
                Some(i) => id = i,
                None => return Ok(None),
            }
        }
        Ok(None)
    }

    /// The albums that were here and are gone, leading nowhere as far as is known.
    pub async fn gone_groups(&self) -> Result<Vec<DocKey>> {
        let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM doc_moved WHERE kind = ? AND into_id = id")
            .bind(DocKind::Group.as_str())
            .fetch_all(&self.pool)
            .await?;
        ids.iter()
            .map(|id| {
                let id = id.parse().map_err(|_| MirrorError::Corrupt(format!("the gone album {id}")))?;
                Ok(DocKey::Group(id))
            })
            .collect()
    }

    /// The edition that prints `track`.
    pub async fn edition_of(&self, track: TrackUid) -> Result<Option<EditionPage>> {
        // Tracks have no document or index of their own; a search of the text is quick enough for
        // the one song a player names (no index to keep in step with every sync).
        let rows = sqlx::query("SELECT id, body FROM doc WHERE kind = 'edition' AND instr(body, ?) > 0")
            .bind(track.to_string())
            .fetch_all(&self.pool)
            .await?;
        let pages: Vec<EditionPage> = decode_rows(DocKind::Edition, &rows)?;
        Ok(pages.into_iter().find(|p| p.media.iter().flat_map(|m| &m.tracks).any(|t| t.id == track)))
    }

    /// [`Self::edition_of`] for many songs, in one reading of the editions: a device with a few hundred
    /// songs kept searched the whole library's text that many times. Each edition is read as text and only
    /// those naming a wanted song are decoded.
    pub async fn editions_of(&self, tracks: &[TrackUid]) -> Result<HashMap<TrackUid, Arc<EditionPage>>> {
        let wanted: HashMap<String, TrackUid> = tracks.iter().map(|t| (t.to_string(), *t)).collect();
        let mut found = HashMap::with_capacity(tracks.len());
        if wanted.is_empty() {
            return Ok(found);
        }
        let rows = sqlx::query("SELECT id, body FROM doc WHERE kind = 'edition'").fetch_all(&self.pool).await?;
        for row in &rows {
            let body: &str = row.try_get(1)?;
            let named = |at: usize| body.get(at + ID.len()..at + ID.len() + 36).and_then(|id| wanted.get(id));
            if !body.match_indices(ID).any(|(at, _)| named(at).is_some_and(|t| !found.contains_key(t))) {
                continue;
            }
            let page: Arc<EditionPage> = Arc::new(decode(DocKey::of(DocKind::Edition, row.try_get(0)?)?, body)?);
            for t in page.media.iter().flat_map(|m| &m.tracks).filter(|t| wanted.contains_key(&t.id.to_string())) {
                found.entry(t.id).or_insert_with(|| page.clone());
            }
        }
        Ok(found)
    }

    /// The documents of `kind` after `after` (`""`: the first), at most `limit`, each with the sum of its content
    /// ([`chorus_wire::sync::sum`]).
    pub(crate) async fn sums(&self, kind: DocKind, after: &str, limit: u32) -> Result<Vec<(String, u32)>> {
        let rows = sqlx::query("SELECT id, body FROM doc WHERE kind = ? AND id > ? ORDER BY id LIMIT ?")
            .bind(kind.as_str())
            .bind(after)
            .bind(limit)
            .fetch_all(&self.pool)
            .await?;
        rows.iter()
            .map(|r| {
                let (id, body): (String, &str) = (r.try_get(0)?, r.try_get(1)?);
                // One that can't be read is as wrong as one that reads otherwise: it is fetched again.
                let sum = serde_json::from_str(body).map_or(0, |v| chorus_wire::sync::sum(&v));
                Ok((id, sum))
            })
            .collect()
    }

    /// Whether `doc` reads otherwise than what is kept under its key.
    pub(crate) async fn differs(&self, doc: &Doc) -> Result<bool> {
        let key = doc.key();
        let kept: Option<String> = sqlx::query_scalar("SELECT body FROM doc WHERE kind = ? AND id = ?")
            .bind(key.kind().as_str())
            .bind(key.id())
            .fetch_optional(&self.pool)
            .await?;
        Ok(kept.as_deref() != Some(doc.body()?.as_str()))
    }

    pub async fn has(&self, key: DocKey) -> Result<bool> {
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM doc WHERE kind = ? AND id = ?")
            .bind(key.kind().as_str())
            .bind(key.id())
            .fetch_one(&self.pool)
            .await?;
        Ok(n > 0)
    }

    /// The documents that show `entity` (see [`Doc::refs`]).
    pub async fn referrers(&self, entity: DocKey) -> Result<Vec<DocKey>> {
        let rows = sqlx::query("SELECT kind, id FROM doc_ref WHERE ref_kind = ? AND ref_id = ? ORDER BY kind, id")
            .bind(entity.kind().as_str())
            .bind(entity.id())
            .fetch_all(&self.pool)
            .await?;
        rows.iter().map(|r| DocKey::parse(r.try_get(0)?, r.try_get(1)?)).collect()
    }

    /// A page of the stored documents of `kind`, by its sort column then id. Albums are the library's
    /// list, as the server answers it: only the owned ones.
    pub async fn list<T: DeserializeOwned>(&self, kind: DocKind, offset: u32, limit: u32) -> Result<Vec<T>> {
        let rows = sqlx::query(
            "SELECT id, body FROM doc WHERE kind = ? AND (kind <> 'group' OR ifnull(body ->> '$.group.owned', 1))
                 ORDER BY sort COLLATE NOCASE, id LIMIT ? OFFSET ?",
        )
        .bind(kind.as_str())
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;
        decode_rows(kind, &rows)
    }

    /// Every stored document of `kind`, by its sort column then id, in one ordered read of
    /// `doc_by_sort` (paging with OFFSET walked the index again for every page: quadratic at
    /// 100k documents).
    pub async fn list_all<T: DeserializeOwned>(&self, kind: DocKind) -> Result<Vec<T>> {
        let rows = sqlx::query("SELECT id, body FROM doc WHERE kind = ? ORDER BY sort COLLATE NOCASE, id")
            .bind(kind.as_str())
            .fetch_all(&self.pool)
            .await?;
        decode_rows(kind, &rows)
    }

    /// The server's queue as last fetched.
    pub async fn queue(&self) -> Result<Option<QueueDto>> {
        self.get(DocKey::Queue).await
    }
}

/// How an id starts in a stored document's text.
const ID: &str = "\"id\":\"";

/// Rows of `id, body`, all of `kind`.
fn decode_rows<T: DeserializeOwned>(kind: DocKind, rows: &[sqlx::sqlite::SqliteRow]) -> Result<Vec<T>> {
    rows.iter().map(|r| decode(DocKey::of(kind, r.try_get(0)?)?, r.try_get(1)?)).collect()
}

fn decode<T: DeserializeOwned>(key: DocKey, body: &str) -> Result<T> {
    serde_json::from_str(body).map_err(|e| MirrorError::Corrupt(format!("{} {}: {e}", key.kind().as_str(), key.id())))
}

/// A uuid this crate wrote, read back typed.
fn uid<T>(s: &str) -> Result<Uid<T>> {
    Uid::parse(s).map_err(|_| MirrorError::Corrupt(format!("id {s:?}")))
}

/// One write transaction on the mirror (see the module docs).
#[derive(Debug)]
pub struct MirrorTx {
    tx: Transaction<'static, Sqlite>,
    /// The snapshot generation documents written now are marked with.
    snap: i64,
    /// Last, so the transaction ends before the next writer's turn.
    _turn: Writing,
}

impl MirrorTx {
    /// The transaction's connection (the write outbox shares it).
    pub(crate) fn conn(&mut self) -> &mut sqlx::SqliteConnection {
        &mut self.tx
    }

    /// Store a document and its references (replacing both).
    pub async fn put(&mut self, doc: &Doc) -> Result<()> {
        self.put_many(std::slice::from_ref(doc)).await
    }

    /// [`Self::put`] for many documents in three statements, whatever their number (a first sync
    /// writes thousands; three statements per document were most of its client time, session
    /// 012). A document given twice is stored as its last occurrence.
    pub async fn put_many(&mut self, docs: &[Doc]) -> Result<()> {
        let json = |v: &serde_json::Value| serde_json::to_string(v).map_err(|e| MirrorError::Corrupt(e.to_string()));
        let mut last = std::collections::HashMap::new();
        for (i, d) in docs.iter().enumerate() {
            last.insert(d.key(), i);
        }
        let (mut rows, mut keys, mut refs) = (Vec::new(), Vec::new(), Vec::new());
        for (i, doc) in docs.iter().enumerate() {
            let key = doc.key();
            if last.get(&key) != Some(&i) {
                continue;
            }
            let (kind, id) = (key.kind().as_str(), key.id());
            rows.push(serde_json::json!([kind, id, doc.body()?, doc.sort()]));
            refs.extend(doc.refs().into_iter().map(|r| serde_json::json!([kind, id, r.kind().as_str(), r.id()])));
            keys.push(serde_json::json!([kind, id]));
        }
        if rows.is_empty() {
            return Ok(());
        }
        // `WHERE true`: SQLite's parser needs it between a SELECT and an upsert's ON CONFLICT.
        sqlx::query(
            "INSERT INTO doc (kind, id, body, sort, snap)
             SELECT value ->> 0, value ->> 1, value ->> 2, value ->> 3, ? FROM json_each(?) WHERE true
             ON CONFLICT (kind, id) DO UPDATE SET body = excluded.body, sort = excluded.sort, snap = excluded.snap",
        )
        .bind(self.snap)
        .bind(json(&rows.into())?)
        .execute(&mut *self.tx)
        .await?;
        sqlx::query("DELETE FROM doc_ref WHERE (kind, id) IN (SELECT value ->> 0, value ->> 1 FROM json_each(?))")
            .bind(json(&keys.into())?)
            .execute(&mut *self.tx)
            .await?;
        if !refs.is_empty() {
            sqlx::query(
                "INSERT INTO doc_ref (kind, id, ref_kind, ref_id)
                 SELECT value ->> 0, value ->> 1, value ->> 2, value ->> 3 FROM json_each(?)",
            )
            .bind(json(&refs.into())?)
            .execute(&mut *self.tx)
            .await?;
        }
        Ok(())
    }

    /// Remove a document (and, by cascade, its references), and where it once led: a merge that was undone
    /// leaves nothing to follow.
    pub async fn delete(&mut self, key: DocKey) -> Result<()> {
        for sql in ["DELETE FROM doc WHERE kind = ? AND id = ?", "DELETE FROM doc_moved WHERE kind = ? AND id = ?"] {
            sqlx::query(sql).bind(key.kind().as_str()).bind(key.id()).execute(&mut *self.tx).await?;
        }
        // An album that is gone may come to lead to another: one that leads to itself is asked for again
        // ([`Mirror::gone_groups`]), and reads as nothing.
        if key.kind() == DocKind::Group {
            sqlx::query("INSERT INTO doc_moved (kind, id, into_id) VALUES (?1, ?2, ?2)")
                .bind(key.kind().as_str())
                .bind(key.id())
                .execute(&mut *self.tx)
                .await?;
        }
        Ok(())
    }

    /// `from` was merged into `into`: drop its document, and let reads of it follow.
    pub async fn moved(&mut self, from: DocKey, into: DocKey) -> Result<()> {
        if from.kind() != into.kind() {
            return Err(MirrorError::Corrupt(format!(
                "{} moved into a {}",
                from.kind().as_str(),
                into.kind().as_str()
            )));
        }
        self.delete(from).await?;
        sqlx::query("INSERT OR REPLACE INTO doc_moved (kind, id, into_id) VALUES (?, ?, ?)")
            .bind(from.kind().as_str())
            .bind(from.id())
            .bind(into.id())
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    /// A stored document, read inside this transaction (optimistic writes edit what they read).
    pub async fn get<T: DeserializeOwned>(&mut self, key: DocKey) -> Result<Option<T>> {
        let body: Option<String> = sqlx::query_scalar("SELECT body FROM doc WHERE kind = ? AND id = ?")
            .bind(key.kind().as_str())
            .bind(key.id())
            .fetch_optional(&mut *self.tx)
            .await?;
        body.map(|b| decode(key, &b)).transpose()
    }

    /// The name of the person this mirror is of.
    pub async fn user(&mut self) -> Result<String> {
        Ok(sqlx::query_scalar("SELECT user_name FROM sync_state WHERE id = 1").fetch_one(&mut *self.tx).await?)
    }

    /// A sync pass completed at `at` (Unix ms).
    pub async fn set_synced_at(&mut self, at: i64) -> Result<()> {
        sqlx::query("UPDATE sync_state SET synced_at = ? WHERE id = 1").bind(at).execute(&mut *self.tx).await?;
        Ok(())
    }

    /// The documents were compared with the server's at `at` (Unix ms).
    pub async fn set_checked_at(&mut self, at: i64) -> Result<()> {
        sqlx::query("UPDATE sync_state SET checked_at = ? WHERE id = 1").bind(at).execute(&mut *self.tx).await?;
        Ok(())
    }

    /// The id the server goes by; one that says none leaves what is known.
    pub async fn set_server_id(&mut self, id: Option<&str>) -> Result<()> {
        sqlx::query("UPDATE sync_state SET server_id = coalesce(?, server_id) WHERE id = 1")
            .bind(id)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    /// The new cursor, committed with this transaction's documents. Its mark is still to be said.
    pub async fn set_cursor(&mut self, cursor: i64) -> Result<()> {
        sqlx::query("UPDATE sync_state SET cursor = ?, mark = NULL WHERE id = 1")
            .bind(cursor)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    /// The server's mark of the cursor, or of the snapshot's start, set just before.
    pub async fn set_mark(&mut self, mark: Option<i64>) -> Result<()> {
        sqlx::query("UPDATE sync_state SET mark = ? WHERE id = 1").bind(mark).execute(&mut *self.tx).await?;
        Ok(())
    }

    /// What the documents of the snapshot that starts can hold.
    pub async fn set_shape(&mut self, shape: Option<i64>, shapes: Option<Shapes>) -> Result<()> {
        sqlx::query("UPDATE sync_state SET shape = ?, shapes = ? WHERE id = 1")
            .bind(shape)
            .bind(shapes.map(|s| format!("{s:?}")))
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    /// Start a snapshot that will continue the log from `from`: a new generation, so documents
    /// the snapshot doesn't see again can be swept at the end. Documents written from now on
    /// carry it.
    pub async fn begin_snapshot(&mut self, from: i64) -> Result<()> {
        self.snap += 1;
        sqlx::query("UPDATE sync_state SET snapshot_from = ?, mark = NULL, snap = ? WHERE id = 1")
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
        sqlx::query("DELETE FROM doc WHERE snap <> ?").bind(self.snap).execute(&mut *self.tx).await?;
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
    use chorus_wire::catalog::{ArtistProfile, CopyList};

    use super::*;

    fn n<T>(i: u128) -> Uid<T> {
        Uid::from_u128(i)
    }

    fn artist(id: u128, name: &str, related: &[u128]) -> Doc {
        let v = serde_json::json!({
            "id": n::<()>(id).to_string(), "name": name, "sort_name": null, "kind": null,
            "disambiguation": null, "mbid": null, "aliases": [],
            "relations": related.iter().map(|r| serde_json::json!({
                "kind": "member_of", "outgoing": true, "artist": n::<()>(*r).to_string(), "name": "x",
                "begin": null, "end": null, "source": "user"})).collect::<Vec<_>>(),
            "groups": []
        });
        Doc::Artist(serde_json::from_value::<ArtistProfile>(v).unwrap())
    }

    /// A merge was undone, and what came back then went: its page doesn't lead to the artist it was once merged into.
    #[tokio::test]
    async fn what_is_gone_leads_nowhere() {
        let dir = tempfile::tempdir().unwrap();
        let m = open(dir.path()).await;
        let (old, kept) = (DocKey::Artist(n(1)), DocKey::Artist(n(2)));
        let mut tx = m.write().await.unwrap();
        tx.put(&artist(2, "Four Tet", &[])).await.unwrap();
        tx.moved(old, kept).await.unwrap();
        tx.commit().await.unwrap();
        assert!(m.get::<ArtistProfile>(old).await.unwrap().is_some(), "merged: it leads on");
        let mut tx = m.write().await.unwrap();
        tx.delete(old).await.unwrap();
        tx.commit().await.unwrap();
        assert!(m.get::<ArtistProfile>(old).await.unwrap().is_none());
    }

    /// "A play event could not be stored" in 0.0.8 too (owner, 2026-12-17): while the library is copied one
    /// write follows the other, and SQLite's waiting is asking now and then, so a play could miss every gap.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_play_is_stored_right_after_the_write_that_runs() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let dir = tempfile::tempdir().unwrap();
        let m = open(dir.path()).await;
        let done = std::sync::Arc::new(AtomicU32::new(0));
        let copying = tokio::spawn({
            let (m, done) = (m.clone(), done.clone());
            async move {
                for _ in 0..60 {
                    let mut tx = m.write().await.unwrap();
                    tx.set_synced_at(1).await.unwrap();
                    tokio::time::sleep(Duration::from_millis(40)).await;
                    tx.commit().await.unwrap();
                    done.fetch_add(1, Ordering::SeqCst);
                }
            }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let before = done.load(Ordering::SeqCst);
        let play = crate::outbox::PlayEventRecord {
            play: chorus_domain::listen::PlayId::from_uuid(uuid::Uuid::new_v4()).unwrap(),
            track: Uid::from_u128(1),
            seq: chorus_domain::listen::EventSeq(0),
            at: chorus_domain::time::UnixMs(1),
            kind: chorus_domain::listen::PlayEventKind::Started { at: chorus_domain::time::Position(0) },
        };
        crate::outbox::Outbox::new(m.clone()).push(&play).await.unwrap();
        let passed = done.load(Ordering::SeqCst) - before;
        copying.abort();
        assert!(passed <= 2, "{passed} writes of the copy went first");
    }

    async fn open(dir: &Path) -> Mirror {
        Mirror::open(&dir.join("m/mirror.db"), "https://a", "owner").await.unwrap()
    }

    #[tokio::test]
    async fn documents_refs_and_the_snapshot_sweep() {
        let dir = tempfile::tempdir().unwrap();
        let m = open(dir.path()).await;
        assert_eq!(m.state().await.unwrap(), SyncState::default());

        let mut tx = m.write().await.unwrap();
        tx.begin_snapshot(10).await.unwrap();
        tx.put(&artist(1, "Burial", &[2])).await.unwrap();
        tx.put(&artist(2, "Four Tet", &[])).await.unwrap();
        let copies = CopyList { recording: n(7), copies: vec![] };
        tx.put(&Doc::Copies(copies.clone())).await.unwrap();
        tx.commit().await.unwrap();
        let mut tx = m.write().await.unwrap();
        assert_eq!(tx.finish_snapshot().await.unwrap(), 10);
        tx.commit().await.unwrap();
        assert_eq!(m.state().await.unwrap(), SyncState { cursor: Some(10), ..SyncState::default() });
        assert_eq!(m.count(DocKind::Artist).await.unwrap(), 2);
        assert_eq!(m.referrers(DocKey::Artist(n(2))).await.unwrap(), vec![DocKey::Artist(n(1))]);
        assert_eq!(m.referrers(DocKey::Recording(n(7))).await.unwrap(), vec![DocKey::Copies(n(7))]);
        assert_eq!(m.get::<CopyList>(DocKey::Copies(n(7))).await.unwrap(), Some(copies));

        // Re-putting replaces the references; deleting drops them.
        let mut tx = m.write().await.unwrap();
        tx.put(&artist(1, "Burial", &[])).await.unwrap();
        tx.delete(DocKey::Copies(n(7))).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(m.referrers(DocKey::Artist(n(2))).await.unwrap(), Vec::<DocKey>::new());
        assert_eq!(m.referrers(DocKey::Recording(n(7))).await.unwrap(), Vec::<DocKey>::new());

        // A batch: one statement per table; a document given twice is stored as its last one.
        let mut tx = m.write().await.unwrap();
        tx.put_many(&[artist(1, "Burial", &[2]), artist(2, "Four Tet", &[1]), artist(1, "Burial", &[])]).await.unwrap();
        tx.put_many(&[]).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(m.referrers(DocKey::Artist(n(1))).await.unwrap(), vec![DocKey::Artist(n(2))]);
        assert_eq!(
            m.referrers(DocKey::Artist(n(2))).await.unwrap(),
            Vec::<DocKey>::new(),
            "the last copy of artist 1 wins"
        );
        assert_eq!(m.count(DocKind::Artist).await.unwrap(), 2);

        // A second snapshot that sees only artist 1 sweeps artist 2.
        let mut tx = m.write().await.unwrap();
        tx.begin_snapshot(20).await.unwrap();
        tx.put(&artist(1, "Burial", &[])).await.unwrap();
        assert_eq!(tx.finish_snapshot().await.unwrap(), 20);
        tx.commit().await.unwrap();
        assert_eq!(m.count(DocKind::Artist).await.unwrap(), 1);
        assert!(!m.has(DocKey::Artist(n(2))).await.unwrap());
    }

    /// The index follows a document written over an old one, and one swept away. (How fast: the
    /// migration 0009 says why it matters.)
    #[tokio::test]
    async fn search_follows_a_changed_document() {
        let dir = tempfile::tempdir().unwrap();
        let m = open(dir.path()).await;
        let write = async |docs: &[Doc]| {
            let mut tx = m.write().await.unwrap();
            tx.put_many(docs).await.unwrap();
            tx.commit().await.unwrap();
        };
        write(&[artist(1, "Burial", &[]), artist(2, "Four Tet", &[])]).await;
        write(&[artist(1, "Kode9", &[]), artist(2, "Four Tet", &[])]).await;
        assert_eq!(m.search("burial", 10).await.unwrap(), vec![]);
        assert_eq!(m.search("kode9", 10).await.unwrap(), vec![DocKey::Artist(n(1))]);
        assert_eq!(m.search("four", 10).await.unwrap(), vec![DocKey::Artist(n(2))]);
        let mut tx = m.write().await.unwrap();
        tx.delete(DocKey::Artist(n(1))).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(m.search("kode9", 10).await.unwrap(), vec![]);
        assert_eq!(m.search("four", 10).await.unwrap(), vec![DocKey::Artist(n(2))]);
    }

    #[tokio::test]
    async fn a_mistyped_word_finds_what_it_was_meant_for() {
        let dir = tempfile::tempdir().unwrap();
        let m = open(dir.path()).await;
        let mut tx = m.write().await.unwrap();
        tx.put_many(&[artist(1, "Radiohead", &[]), artist(2, "Beyoncé", &[]), artist(3, "Four Tet", &[])])
            .await
            .unwrap();
        tx.commit().await.unwrap();
        for (typed, id) in [("radiohaed", 1), ("raidohed", 1), ("beyonse", 2), ("BEYONÇE", 2), ("fuor tet", 3)] {
            assert_eq!(m.search(typed, 10).await.unwrap(), vec![DocKey::Artist(n(id))], "{typed}");
        }
        // A short word has to be right, and so does every other word.
        for typed in ["tat", "radiohaed tet", "zebra", "\"radioxxxx:"] {
            assert_eq!(m.search(typed, 10).await.unwrap(), vec![], "{typed}");
        }
    }

    #[tokio::test]
    async fn pending_queue_edits_are_kept_and_forgotten() {
        use chorus_domain::queue::{Queue, QueueOp};
        let dir = tempfile::tempdir().unwrap();
        let m = open(dir.path()).await;
        assert_eq!(m.pending_queue().await.unwrap(), None);
        let kept =
            crate::player::PendingQueue { base: Queue::default(), ops: vec![QueueOp::Append { tracks: vec![n(4)] }] };
        m.set_pending_queue(Some(&kept)).await.unwrap();
        m.set_pending_queue(Some(&kept)).await.unwrap();
        assert_eq!(m.pending_queue().await.unwrap(), Some(kept));
        m.set_pending_queue(None).await.unwrap();
        assert_eq!(m.pending_queue().await.unwrap(), None);
    }

    #[tokio::test]
    async fn the_queue_round_trips_and_foreign_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let m = open(dir.path()).await;
        let q = QueueDto {
            version: QueueVersion(3),
            entries: vec![],
            current: None,
            repeat: Repeat::All,
            position_ms: 5,
            state: None,
        };
        let mut tx = m.write().await.unwrap();
        tx.put(&Doc::Queue(q.clone())).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(m.queue().await.unwrap(), Some(q));
        drop(m);
        let other = Mirror::open(&dir.path().join("m/mirror.db"), "https://b", "owner").await;
        assert!(matches!(other, Err(MirrorError::Foreign { .. })), "{other:?}");
    }
}
