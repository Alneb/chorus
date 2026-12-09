//! The sync engine: keeps the [`Mirror`] current through `GET /api/sync` (docs/design/SYNC.md,
//! CLIENT-CORE.md §Sync engine).
//!
//! A change is a notification, not a copy: each one is turned into "refetch this" or "delete
//! that" by [`plan`], an exhaustive `match` on [`Change`], so a new kind of synced data can't be
//! added on the server without this client deciding what to do about it. A page's refetches and
//! its new cursor are written in one mirror transaction.

use std::collections::{BTreeMap, BTreeSet};

use chorus_domain::change::{Change, Op};
use chorus_domain::id::{ArtistId, RecordingId, ReleaseId};
use chorus_wire::library::{AlbumPage, ArtistPage};
use chorus_wire::sync::ChangeDto;
use futures_util::{StreamExt, TryStreamExt, stream};
use thiserror::Error;
use tracing::{debug, info};

use crate::api::{Admission, Api, Failure};
use crate::mirror::{Mirror, MirrorError, MirrorTx};

/// Changes per `/api/sync` page.
const PAGE: u32 = 500;
/// Items per library list page during a snapshot (the server's cap).
pub const LIST_PAGE: u32 = 500;
/// Refetches in flight at once.
const IN_FLIGHT: usize = 8;
/// `GET /api/likes` returns at most this many (the server's cap).
const MAX_LIKES: u32 = 10_000;

#[derive(Debug, Error)]
pub enum SyncError {
    #[error(transparent)]
    Api(#[from] Failure),
    #[error(transparent)]
    Mirror(#[from] MirrorError),
}

impl SyncError {
    /// What the caller should do (CLIENT-CORE.md, the admission table). A local database error
    /// is retried: the disk may be full now and not later.
    pub fn admission(&self) -> Admission {
        match self {
            Self::Api(f) => f.admission(),
            Self::Mirror(_) => Admission::Retry,
        }
    }
}

/// What one [`SyncEngine::pass`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PassReport {
    /// A snapshot ran (first sync, a reset, or an interrupted one resumed).
    pub snapshot: bool,
    pub pages: u32,
    pub changes: u32,
    /// Objects fetched again because a change named them.
    pub refetched: u32,
    /// The cursor after the pass.
    pub cursor: i64,
    /// The mirrored queue was replaced (a snapshot, or a `queue` change): hand it to the player.
    pub queue: bool,
}

/// What a page of changes asks for. Per object the **last** op wins: a refetch shows the
/// current state anyway, and a later delete must not be undone by an earlier upsert.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub artists: BTreeMap<ArtistId, Op>,
    pub releases: BTreeMap<ReleaseId, Op>,
    /// Recordings whose tracks (on whichever mirrored albums hold them) must be refetched.
    pub recordings: BTreeSet<RecordingId>,
    pub likes: bool,
    pub queue: bool,
    /// Changes of data this client doesn't mirror (the cursor still moves past them).
    pub skipped: u32,
}

/// Turn a page of changes into work (see [`Plan`]).
pub fn plan(changes: &[ChangeDto]) -> Plan {
    let mut p = Plan::default();
    for c in changes {
        match c.change {
            Change::Artist { id, op } => {
                p.artists.insert(id, op);
            }
            Change::Release { id, op } => {
                p.releases.insert(id, op);
            }
            Change::Recording { id, .. } => {
                p.recordings.insert(id);
            }
            Change::Assets { recording } => {
                p.recordings.insert(recording);
            }
            Change::Like { .. } => p.likes = true,
            Change::Queue { .. } => p.queue = true,
            // Not mirrored in M3: devices come live from Connect; listens, playlists, stars,
            // ratings, exclusions and requests get screens (and mirror tables) later (A6).
            Change::Device { .. }
            | Change::Listen { .. }
            | Change::Playlist { .. }
            | Change::AlbumStar { .. }
            | Change::ArtistStar { .. }
            | Change::Rating { .. }
            | Change::Exclusion { .. }
            | Change::Request { .. } => p.skipped += 1,
        }
    }
    p
}

/// Fetched objects, ready to be written.
#[derive(Debug, Default)]
struct Fetched {
    artists: Vec<ArtistPage>,
    gone_artists: Vec<ArtistId>,
    albums: Vec<AlbumPage>,
    gone_albums: Vec<ReleaseId>,
    likes: Option<Vec<chorus_wire::likes::LikeDto>>,
    queue: Option<chorus_wire::queue::QueueDto>,
}

impl Fetched {
    fn count(&self) -> u32 {
        let n = self.artists.len()
            + self.albums.len()
            + usize::from(self.likes.is_some())
            + usize::from(self.queue.is_some());
        u32::try_from(n).unwrap_or(u32::MAX)
    }

    async fn write(&self, tx: &mut MirrorTx) -> Result<(), MirrorError> {
        for a in &self.artists {
            tx.upsert_artist(&a.artist).await?;
            for al in &a.albums {
                tx.upsert_album(al).await?;
            }
        }
        for id in &self.gone_artists {
            tx.delete_artist(*id).await?;
        }
        for page in &self.albums {
            tx.put_album_page(page).await?;
        }
        for id in &self.gone_albums {
            tx.delete_album(*id).await?;
        }
        if let Some(l) = &self.likes {
            tx.set_likes(l).await?;
        }
        if let Some(q) = &self.queue {
            tx.set_queue(q).await?;
        }
        Ok(())
    }
}

/// A refetch's answer: the object, or "gone" when the server says 404.
async fn fetch_or_gone<T>(f: impl Future<Output = Result<T, Failure>>) -> Result<Option<T>, Failure> {
    match f.await {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.is_not_found() => Ok(None),
        Err(e) => Err(e),
    }
}

/// Keeps one mirror in step with one server.
#[derive(Debug, Clone)]
pub struct SyncEngine {
    api: Api,
    mirror: Mirror,
    list_page: u32,
}

impl SyncEngine {
    pub fn new(api: Api, mirror: Mirror) -> Self {
        Self { api, mirror, list_page: LIST_PAGE }
    }

    /// Smaller snapshot pages (tests that interleave server edits with a full copy; very slow
    /// links). Clamped to 1..=[`LIST_PAGE`].
    #[must_use]
    pub fn with_list_page(mut self, n: u32) -> Self {
        self.list_page = n.clamp(1, LIST_PAGE);
        self
    }

    pub fn mirror(&self) -> &Mirror {
        &self.mirror
    }

    /// Bring the mirror up to date: snapshot if needed, then pull pages until none is left.
    pub async fn pass(&self) -> Result<PassReport, SyncError> {
        let mut report = PassReport::default();
        let state = self.mirror.state().await?;
        let mut cursor = match (state.cursor, state.snapshot_from) {
            // A snapshot was interrupted: resume it (same generation, same starting cursor).
            (_, Some(_)) => {
                report.snapshot = true;
                report.queue = true;
                self.snapshot(None).await?
            }
            (Some(c), None) => c,
            // First sync: SYNC.md's recipe. Read `latest`, snapshot, continue from it.
            (None, None) => {
                let latest = self.api.sync(i64::MAX, 1).await?.cursor;
                report.snapshot = true;
                report.queue = true;
                self.snapshot(Some(latest)).await?
            }
        };
        loop {
            let page = self.api.sync(cursor, PAGE).await?;
            report.pages += 1;
            if page.reset {
                info!(cursor = page.cursor, "sync: the server reset our cursor; taking a new snapshot");
                report.snapshot = true;
                report.queue = true;
                cursor = self.snapshot(Some(page.cursor)).await?;
                continue;
            }
            report.changes += u32::try_from(page.changes.len()).unwrap_or(u32::MAX);
            let fetched = self.fetch(&plan(&page.changes)).await?;
            report.refetched += fetched.count();
            report.queue |= fetched.queue.is_some();
            let mut tx = self.mirror.write().await?;
            fetched.write(&mut tx).await?;
            tx.set_cursor(page.cursor).await?;
            tx.commit().await?;
            debug!(from = cursor, to = page.cursor, changes = page.changes.len(), "sync: page applied");
            cursor = page.cursor;
            if !page.more {
                break;
            }
        }
        report.cursor = cursor;
        Ok(report)
    }

    /// Fetch what a plan asks for, at most [`IN_FLIGHT`] requests at a time.
    async fn fetch(&self, plan: &Plan) -> Result<Fetched, SyncError> {
        let mut out = Fetched::default();
        let mut albums: BTreeSet<ReleaseId> = BTreeSet::new();
        for (&id, &op) in &plan.releases {
            match op {
                Op::Upsert => {
                    albums.insert(id);
                }
                Op::Delete => out.gone_albums.push(id),
            }
        }
        for &rec in &plan.recordings {
            albums.extend(self.mirror.albums_holding(rec).await?);
        }
        albums.retain(|a| !out.gone_albums.contains(a));
        let (artists, gone): (Vec<_>, Vec<_>) = plan.artists.iter().partition(|(_, op)| **op == Op::Upsert);
        out.gone_artists = gone.into_iter().map(|(id, _)| *id).collect();

        // Owned clones (an `Arc` each) in the futures: borrowing closures make the pass's future
        // not provably `Send` for every lifetime, so it couldn't be spawned.
        let api = &self.api;
        let ids: Vec<ArtistId> = artists.into_iter().map(|(id, _)| *id).collect();
        let artist_pages: Vec<(ArtistId, Option<ArtistPage>)> = stream::iter(ids)
            .map(|id| {
                let api = api.clone();
                async move { fetch_or_gone(api.artist(id)).await.map(|p| (id, p)) }
            })
            .buffer_unordered(IN_FLIGHT)
            .try_collect()
            .await?;
        for (id, page) in artist_pages {
            match page {
                Some(p) => out.artists.push(p),
                None => out.gone_artists.push(id),
            }
        }
        let (pages, gone) = self.album_pages(albums.into_iter()).await?;
        out.albums = pages;
        out.gone_albums.extend(gone);
        if plan.likes {
            out.likes = Some(api.likes(MAX_LIKES).await?);
        }
        if plan.queue {
            out.queue = Some(api.queue().await?);
        }
        Ok(out)
    }

    /// Album pages, and the albums that turned out to be gone.
    async fn album_pages(
        &self,
        ids: impl Iterator<Item = ReleaseId>,
    ) -> Result<(Vec<AlbumPage>, Vec<ReleaseId>), Failure> {
        let api = &self.api;
        let ids: Vec<ReleaseId> = ids.collect();
        let got: Vec<(ReleaseId, Option<AlbumPage>)> = stream::iter(ids)
            .map(|id| {
                let api = api.clone();
                async move { fetch_or_gone(api.album(id)).await.map(|p| (id, p)) }
            })
            .buffer_unordered(IN_FLIGHT)
            .try_collect()
            .await?;
        let mut pages = Vec::new();
        let mut gone = Vec::new();
        for (id, p) in got {
            match p {
                Some(p) => pages.push(p),
                None => gone.push(id),
            }
        }
        Ok((pages, gone))
    }

    /// Mirror everything from scratch. `start` is the cursor the log continues from afterwards
    /// (`None`: resume the snapshot already in progress). Returns that cursor.
    ///
    /// Three keyset walks (artists, albums, tracks, each in id order, a page per transaction):
    /// a row deleted on the server mid-copy can't make a page skip another, as offsets would.
    /// Rows created or changed mid-copy are in the change log after `start`, which the caller
    /// pulls next. Resumable: a resumed snapshot walks again in the same generation
    /// (idempotent upserts), and the sweep at the end only removes rows it didn't see.
    async fn snapshot(&self, start: Option<i64>) -> Result<i64, SyncError> {
        if let Some(from) = start {
            info!(from, "sync: snapshot starts");
            let mut tx = self.mirror.write().await?;
            tx.begin_snapshot(from).await?;
            tx.commit().await?;
        } else {
            info!("sync: resuming an interrupted snapshot");
        }
        let n = self.list_page;
        let mut after = Some(0);
        while let Some(a) = after {
            let page = self.api.artists_after(a, n).await?;
            let mut tx = self.mirror.write().await?;
            for x in &page.items {
                tx.upsert_artist(x).await?;
            }
            tx.commit().await?;
            after = page.next;
        }
        let mut after = Some(0);
        while let Some(a) = after {
            let page = self.api.albums_after(a, n).await?;
            let mut tx = self.mirror.write().await?;
            for x in &page.items {
                tx.upsert_album(x).await?;
            }
            tx.commit().await?;
            after = page.next;
        }
        let (mut after, mut orphans) = (Some(0), 0_u32);
        while let Some(a) = after {
            let page = self.api.tracks_after(a, n).await?;
            let mut tx = self.mirror.write().await?;
            for x in &page.items {
                if !tx.upsert_track(x).await? {
                    orphans += 1;
                }
            }
            tx.commit().await?;
            after = page.next;
        }
        if orphans > 0 {
            debug!(orphans, "sync: tracks of albums created mid-copy wait for the change log");
        }
        let mut tx = self.mirror.write().await?;
        let from = tx.finish_snapshot().await?;
        tx.commit().await?;
        // Likes and the queue are small: fetch them whole, they're not in the library lists.
        let likes = self.api.likes(MAX_LIKES).await?;
        let queue = self.api.queue().await?;
        let mut tx = self.mirror.write().await?;
        tx.set_likes(&likes).await?;
        tx.set_queue(&queue).await?;
        tx.commit().await?;
        let counts = self.mirror.counts().await?;
        info!(from, artists = counts.artists, albums = counts.albums, tracks = counts.tracks, "sync: snapshot done");
        Ok(from)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Id;

    use super::*;

    fn entry(seq: i64, change: Change) -> ChangeDto {
        ChangeDto { seq, at: 0, change }
    }

    #[test]
    fn the_last_op_per_object_wins_and_unmirrored_changes_are_skipped() {
        let user = Id::from_raw(1);
        let changes = [
            entry(1, Change::Release { id: Id::from_raw(5), op: Op::Upsert }),
            entry(2, Change::Release { id: Id::from_raw(5), op: Op::Delete }),
            entry(3, Change::Artist { id: Id::from_raw(2), op: Op::Delete }),
            entry(4, Change::Artist { id: Id::from_raw(2), op: Op::Upsert }),
            entry(5, Change::Assets { recording: Id::from_raw(9) }),
            entry(6, Change::Recording { id: Id::from_raw(9), op: Op::Upsert }),
            entry(7, Change::Like { user, recording: Id::from_raw(9), op: Op::Delete }),
            entry(8, Change::Queue { user, version: 4 }),
            entry(9, Change::Device { user, id: Id::from_raw(3), op: Op::Upsert }),
            entry(10, Change::Listen { user, id: Id::from_raw(3), op: Op::Upsert }),
        ];
        let p = plan(&changes);
        assert_eq!(p.releases, BTreeMap::from([(Id::from_raw(5), Op::Delete)]));
        assert_eq!(p.artists, BTreeMap::from([(Id::from_raw(2), Op::Upsert)]));
        assert_eq!(p.recordings, BTreeSet::from([Id::from_raw(9)]));
        assert!(p.likes && p.queue);
        assert_eq!(p.skipped, 2);
    }
}
