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

use chorus_domain::id::{ArtistUid, PlaylistUid, RecordingUid, ReleaseGroupUid, ReleaseUid, TrackUid, Uid};
use chorus_wire::catalog::{ArtistProfile, CopyList, CreditPartDto, EditionPage, RecordingPage, ReleaseGroupPage};
use chorus_wire::likes::LikeDto;
use chorus_wire::per_user::{ExclusionDto, RatingDto, StarDto};
use chorus_wire::playlists::{PlaylistDetail, PlaylistList};
use chorus_wire::queue::QueueDto;
use chorus_wire::settings::UserSettingsDto;
use serde::de::DeserializeOwned;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Row, Sqlite, Transaction};
use thiserror::Error;
use tokio::sync::{Mutex, OwnedMutexGuard};

mod offline;
mod pending;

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

/// Where the sync engine is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncState {
    /// The last change seq applied; `None` until the first snapshot finished.
    pub cursor: Option<i64>,
    /// A snapshot in progress will continue from here.
    pub snapshot_from: Option<i64>,
    /// The server's mark of `snapshot_from`, or else of `cursor`.
    pub mark: Option<i64>,
    /// What the documents could hold when they were copied (`sync::Place`).
    pub shape: Option<i64>,
    /// When the last sync pass completed (Unix ms).
    pub synced_at: Option<i64>,
}

/// Which document: a detail page by its entity's id, or one of the user's lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DocKey {
    Group(ReleaseGroupUid),
    Edition(ReleaseUid),
    Recording(RecordingUid),
    Copies(RecordingUid),
    Artist(ArtistUid),
    Playlist(PlaylistUid),
    Playlists,
    Likes,
    Stars,
    Ratings,
    Exclusions,
    Queue,
    Settings,
    CopyRules,
}

chorus_domain::wire_enum! {
    /// A document's kind (`doc.kind`): the only way to name one when listing or counting [G-066].
    #[derive(PartialOrd, Ord)]
    pub enum DocKind {
        Group = "group",
        Edition = "edition",
        Recording = "recording",
        Copies = "copies",
        Artist = "artist",
        Playlist = "playlist",
        Playlists = "playlists",
        Likes = "likes",
        Stars = "stars",
        Ratings = "ratings",
        Exclusions = "exclusions",
        Queue = "queue",
        Settings = "settings",
        CopyRules = "copy_rules",
    }
}

impl DocKey {
    pub const fn kind(self) -> DocKind {
        match self {
            Self::Group(_) => DocKind::Group,
            Self::Edition(_) => DocKind::Edition,
            Self::Recording(_) => DocKind::Recording,
            Self::Copies(_) => DocKind::Copies,
            Self::Artist(_) => DocKind::Artist,
            Self::Playlist(_) => DocKind::Playlist,
            Self::Playlists => DocKind::Playlists,
            Self::Likes => DocKind::Likes,
            Self::Stars => DocKind::Stars,
            Self::Ratings => DocKind::Ratings,
            Self::Exclusions => DocKind::Exclusions,
            Self::Queue => DocKind::Queue,
            Self::Settings => DocKind::Settings,
            Self::CopyRules => DocKind::CopyRules,
        }
    }

    /// The entity's uuid; `""` for the per-user singletons.
    pub fn id(self) -> String {
        match self {
            Self::Group(u) => u.to_string(),
            Self::Edition(u) => u.to_string(),
            Self::Recording(u) | Self::Copies(u) => u.to_string(),
            Self::Artist(u) => u.to_string(),
            Self::Playlist(u) => u.to_string(),
            Self::Playlists
            | Self::Likes
            | Self::Stars
            | Self::Ratings
            | Self::Exclusions
            | Self::Queue
            | Self::Settings
            | Self::CopyRules => String::new(),
        }
    }

    /// Read back a key this crate wrote.
    pub fn parse(kind: &str, id: &str) -> Result<Self> {
        let kind = DocKind::parse(kind).ok_or_else(|| MirrorError::Corrupt(format!("document kind {kind:?}")))?;
        Self::of(kind, id)
    }

    /// The key of `kind` with this stored id.
    fn of(kind: DocKind, id: &str) -> Result<Self> {
        Ok(match kind {
            DocKind::Group => Self::Group(uid(id)?),
            DocKind::Edition => Self::Edition(uid(id)?),
            DocKind::Recording => Self::Recording(uid(id)?),
            DocKind::Copies => Self::Copies(uid(id)?),
            DocKind::Artist => Self::Artist(uid(id)?),
            DocKind::Playlist => Self::Playlist(uid(id)?),
            DocKind::Playlists => Self::Playlists,
            DocKind::Likes => Self::Likes,
            DocKind::Stars => Self::Stars,
            DocKind::Ratings => Self::Ratings,
            DocKind::Exclusions => Self::Exclusions,
            DocKind::Queue => Self::Queue,
            DocKind::Settings => Self::Settings,
            DocKind::CopyRules => Self::CopyRules,
        })
    }

    /// A catalogue detail page (shared by every user), as opposed to the user's own data.
    pub fn is_catalogue(self) -> bool {
        match self {
            Self::Group(_) | Self::Edition(_) | Self::Recording(_) | Self::Copies(_) | Self::Artist(_) => true,
            Self::Playlist(_)
            | Self::Playlists
            | Self::Likes
            | Self::Stars
            | Self::Ratings
            | Self::Exclusions
            | Self::Queue
            | Self::Settings
            | Self::CopyRules => false,
        }
    }
}

/// One mirrored answer, typed. Adding a kind is a compile error in every `match` below, in the
/// sync engine's fetch, and in the reads: none can forget it.
#[derive(Debug, Clone, PartialEq)]
pub enum Doc {
    Group(ReleaseGroupPage),
    Edition(EditionPage),
    Recording(RecordingPage),
    Copies(CopyList),
    Artist(ArtistProfile),
    Playlist(PlaylistDetail),
    Playlists(PlaylistList),
    Likes(Vec<LikeDto>),
    Stars(Vec<StarDto>),
    Ratings(Vec<RatingDto>),
    Exclusions(Vec<ExclusionDto>),
    Queue(QueueDto),
    Settings(UserSettingsDto),
    CopyRules(Vec<chorus_wire::per_user::CopyRuleDto>),
}

fn credit_refs(credit: &[CreditPartDto], out: &mut Vec<DocKey>) {
    out.extend(credit.iter().map(|c| DocKey::Artist(c.artist)));
}

impl Doc {
    /// The key it is stored under: its own id (after a merge, the survivor's).
    pub fn key(&self) -> DocKey {
        match self {
            Self::Group(p) => DocKey::Group(p.group.id),
            Self::Edition(p) => DocKey::Edition(p.edition.id),
            Self::Recording(p) => DocKey::Recording(p.id),
            Self::Copies(c) => DocKey::Copies(c.recording),
            Self::Artist(a) => DocKey::Artist(a.id),
            Self::Playlist(p) => DocKey::Playlist(p.playlist.id),
            Self::Playlists(_) => DocKey::Playlists,
            Self::Likes(_) => DocKey::Likes,
            Self::Stars(_) => DocKey::Stars,
            Self::Ratings(_) => DocKey::Ratings,
            Self::Exclusions(_) => DocKey::Exclusions,
            Self::Queue(_) => DocKey::Queue,
            Self::Settings(_) => DocKey::Settings,
            Self::CopyRules(_) => DocKey::CopyRules,
        }
    }

    /// The catalogue entities this document shows (by their own document's key). A change to
    /// any of them refetches this document. The user's lists embed no catalogue text worth a
    /// refetch: each has its own change.
    pub fn refs(&self) -> Vec<DocKey> {
        let mut out = Vec::new();
        match self {
            Self::Group(p) => {
                credit_refs(&p.group.credit, &mut out);
                for e in &p.editions {
                    out.push(DocKey::Edition(e.id));
                    credit_refs(&e.credit, &mut out);
                }
            }
            Self::Edition(p) => {
                out.push(DocKey::Group(p.edition.group));
                credit_refs(&p.edition.credit, &mut out);
                for t in p.media.iter().flat_map(|m| &m.tracks) {
                    out.push(DocKey::Recording(t.recording));
                    credit_refs(&t.credit, &mut out);
                }
            }
            Self::Recording(p) => {
                credit_refs(&p.credit, &mut out);
                for a in &p.appearances {
                    out.extend([DocKey::Edition(a.edition), DocKey::Group(a.group)]);
                }
                out.extend(p.roles.iter().map(|r| DocKey::Artist(r.artist)));
            }
            Self::Copies(c) => {
                out.push(DocKey::Recording(c.recording));
                out.extend(c.copies.iter().filter_map(|x| x.found_on_edition).map(DocKey::Edition));
            }
            Self::Artist(a) => {
                out.extend(a.relations.iter().map(|r| DocKey::Artist(r.artist)));
                for g in &a.groups {
                    out.push(DocKey::Group(g.id));
                    credit_refs(&g.credit, &mut out);
                }
            }
            Self::Playlist(p) => {
                for e in &p.entries {
                    out.extend(e.recording.map(DocKey::Recording));
                    if let Some(t) = &e.track {
                        out.push(DocKey::Edition(t.album_id));
                        out.extend(t.artist_id.map(DocKey::Artist));
                    }
                }
            }
            Self::Playlists(_)
            | Self::Likes(_)
            | Self::Stars(_)
            | Self::Ratings(_)
            | Self::Exclusions(_)
            | Self::Queue(_)
            | Self::Settings(_)
            | Self::CopyRules(_) => {}
        }
        let own = self.key();
        out.retain(|k| *k != own);
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The column lists built from documents sort by.
    fn sort(&self) -> Option<&str> {
        match self {
            Self::Group(p) => Some(&p.group.title),
            _ => None,
        }
    }

    fn body(&self) -> Result<String> {
        let v = match self {
            Self::Group(x) => serde_json::to_value(x),
            Self::Edition(x) => serde_json::to_value(x),
            Self::Recording(x) => serde_json::to_value(x),
            Self::Copies(x) => serde_json::to_value(x),
            Self::Artist(x) => serde_json::to_value(x),
            Self::Playlist(x) => serde_json::to_value(x),
            Self::Playlists(x) => serde_json::to_value(x),
            Self::Likes(x) => serde_json::to_value(x),
            Self::Stars(x) => serde_json::to_value(x),
            Self::Ratings(x) => serde_json::to_value(x),
            Self::Exclusions(x) => serde_json::to_value(x),
            Self::Queue(x) => serde_json::to_value(x),
            Self::Settings(x) => serde_json::to_value(x),
            Self::CopyRules(x) => serde_json::to_value(x),
        }
        .map_err(|e| MirrorError::Corrupt(format!("{}: {e}", self.key().kind().as_str())))?;
        Ok(unsigned(v).to_string())
    }
}

/// `v` with every `…_url` string cut at its query: the signature (`?s=…&exp=…&sig=…`) expires,
/// the path stays true. The parity test applies the same function to the server's answers.
pub fn unsigned(v: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match v {
        Value::Object(m) => Value::Object(
            m.into_iter()
                .map(|(k, v)| match v {
                    Value::String(s) if k.ends_with("_url") => {
                        let cut = s.split('?').next().unwrap_or_default().to_owned();
                        (k, Value::String(cut))
                    }
                    v => (k, unsigned(v)),
                })
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.into_iter().map(unsigned).collect()),
        v => v,
    }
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
        let row = sqlx::query("SELECT cursor, snapshot_from, synced_at, mark, shape FROM sync_state WHERE id = 1")
            .fetch_one(&self.pool)
            .await?;
        Ok(SyncState {
            cursor: row.try_get(0)?,
            snapshot_from: row.try_get(1)?,
            synced_at: row.try_get(2)?,
            mark: row.try_get(3)?,
            shape: row.try_get(4)?,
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

    /// Offline search over mirrored albums, recordings and artists (titles, credited names,
    /// aliases; accents and case ignored, every word a prefix), best first. Its ranking is its
    /// own, not the server's (MIRROR.md, question 3): exempt from the parity test.
    pub async fn search(&self, query: &str, limit: u32) -> Result<Vec<DocKey>> {
        let Some(m) = fts_query(query) else { return Ok(Vec::new()) };
        // bm25 weights: the title counts five times the names.
        let rows = sqlx::query(
            "SELECT kind, id FROM doc_search WHERE doc_search MATCH ? ORDER BY bm25(doc_search, 0, 0, 5, 1) LIMIT ?",
        )
        .bind(m)
        .bind(i64::from(limit.clamp(1, 200)))
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(|r| DocKey::parse(&r.try_get::<String, _>(0)?, &r.try_get::<String, _>(1)?)).collect()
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
    /// 100k documents; research/16 finding 7).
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

    /// Remove a document (and, by cascade, its references).
    pub async fn delete(&mut self, key: DocKey) -> Result<()> {
        sqlx::query("DELETE FROM doc WHERE kind = ? AND id = ?")
            .bind(key.kind().as_str())
            .bind(key.id())
            .execute(&mut *self.tx)
            .await?;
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
    pub async fn set_shape(&mut self, shape: Option<i64>) -> Result<()> {
        sqlx::query("UPDATE sync_state SET shape = ? WHERE id = 1").bind(shape).execute(&mut *self.tx).await?;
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

/// A user's words as an FTS5 query: each word quoted (so `-`, `:` or `"` mean nothing) and a
/// prefix; all words must match. `None` when there is no word.
fn fts_query(text: &str) -> Option<String> {
    let words: Vec<String> =
        text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| format!("\"{w}\"*")).collect();
    (!words.is_empty()).then(|| words.join(" "))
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
        assert_eq!(
            m.state().await.unwrap(),
            SyncState { cursor: None, snapshot_from: None, mark: None, shape: None, synced_at: None }
        );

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
        assert_eq!(
            m.state().await.unwrap(),
            SyncState { cursor: Some(10), snapshot_from: None, mark: None, shape: None, synced_at: None }
        );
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

    #[test]
    fn signatures_are_cut_and_keys_round_trip() {
        let v = serde_json::json!({"cover_url": "/cover/x?s=d1&exp=2&sig=y", "a": [{"stream_url": "/stream/t?sig=z"}],
                                   "title": "a?b", "gone_url": null});
        assert_eq!(
            unsigned(v),
            serde_json::json!({"cover_url": "/cover/x", "a": [{"stream_url": "/stream/t"}], "title": "a?b", "gone_url": null})
        );
        for k in [DocKey::Group(n(1)), DocKey::Copies(n(2)), DocKey::Playlist(n(3)), DocKey::Queue, DocKey::Likes] {
            assert_eq!(DocKey::parse(k.kind().as_str(), &k.id()).unwrap(), k);
        }
    }
}
