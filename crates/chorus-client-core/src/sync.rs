//! The sync engine: keeps the [`Mirror`] current through `GET /api/sync` (docs/design/SYNC.md,
//! docs/design/MIRROR.md).
//!
//! A change is a notification, not a copy: [`plan`] turns each one into documents to refetch,
//! with an exhaustive `match` on [`Change`], so a new kind of synced data can't be added on the
//! server without this client deciding what to do about it. Every document that shows a changed
//! entity is refetched too (the mirror's reference index), and catalogue pages a fetched page
//! names but the mirror lacks are fetched in a further round. A 404 deletes the document; a
//! merged id answers with the survivor (the redirect is followed), which replaces it. A page's
//! documents and its new cursor are written in one mirror transaction.

use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use chorus_wire::catalog::{EditionPage, RecordingPage, ReleaseGroupPage};
use chorus_wire::likes::LikeDto;
use chorus_wire::playlists::{PlaylistList, PlaylistUid};
use chorus_wire::settings::UserSettingsDto;
use chorus_wire::sync::{
    ChangeDto, MIRROR_SHAPE, MIRROR_SHAPES, MirrorShapes, SHAPES_OF_0_0_14, SyncChange as Change, SyncPage,
};
use futures_util::future;
use thiserror::Error;
use tokio::sync::watch;
use tracing::{debug, info};

use crate::api::{Admission, Api, Failure};
use crate::mirror::{Doc, DocKey, DocKind, Mirror, MirrorError, MirrorTx, Shapes};

mod beside;
mod fetch;
mod sums;

use crate::writes::Mark;
use fetch::{MAX_LIKES, retrying};
pub use sums::Suspects;

/// Changes per `/api/sync` page.
const PAGE: u32 = 500;
/// Detail pages per bulk snapshot page (the server's cap). A server page costs a fixed number
/// of queries whatever its size, so bigger pages mean fewer round trips (session 012: 500 rows
/// of edition pages are about 1 MB of JSON).
pub const LIST_PAGE: u32 = 500;
/// Documents written in one transaction: what else is written here waits for no more than these.
const AT_ONCE: usize = 100;
/// A mirror this many changes behind takes a fresh snapshot instead of replaying them: each change
/// refetches its documents one by one, a snapshot copies the whole library in bulk pages. (A busy
/// proxy's per-IP rate limit turns a replay of 60,000 changes into a long series of 429s; but 2,700
/// of an ordinary morning are far less than a library, and the phone is slow while it copies one.)
const RESNAPSHOT_OVER: i64 = 10_000;
/// But not within this long of the last full copy: a server at work (a scan, the loudness job) can
/// make changes faster than a phone copies the library, and copying it again for being behind
/// again would never end. Replaying does.
const RESNAPSHOT_EVERY: Duration = Duration::from_secs(3600);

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

/// The catalogue kinds a snapshot copies, **in the order it copies them**: albums and their
/// editions first, so a UI that reloads after each kind ([`SnapshotProgress::finished`]) can
/// browse the library while artists, recordings and copies are still arriving (the library
/// tree groups albums by their credit until artist profiles land).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotKind {
    Albums,
    Editions,
    Artists,
    Recordings,
    Copies,
}

impl SnapshotKind {
    pub const ALL: [Self; 5] = [Self::Albums, Self::Editions, Self::Artists, Self::Recordings, Self::Copies];

    const fn index(self) -> usize {
        match self {
            Self::Albums => 0,
            Self::Editions => 1,
            Self::Artists => 2,
            Self::Recordings => 3,
            Self::Copies => 4,
        }
    }
}

/// Documents of one kind copied so far, and how many the server said there are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Count {
    pub done: u32,
    /// From the walk's first page; `None` until it arrives (or from a server without totals).
    pub total: Option<u32>,
}

/// How far a running snapshot has got ([`SyncEngine::progress`]; `None` outside a snapshot).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SnapshotProgress {
    counts: [Count; 5],
    /// Kinds fully copied, in [`SnapshotKind::ALL`] order: when this moves the mirror holds a
    /// whole new kind, so a UI reloads what it shows.
    pub finished: u8,
}

impl SnapshotProgress {
    pub fn count(&self, kind: SnapshotKind) -> Count {
        self.counts[kind.index()]
    }

    /// The kind being copied now (`None` once the catalogue is done).
    pub fn current(&self) -> Option<SnapshotKind> {
        SnapshotKind::ALL.get(usize::from(self.finished)).copied()
    }

    /// Set what a page says (tests and UIs that draw a made-up progress).
    pub fn set(&mut self, kind: SnapshotKind, count: Count) {
        self.counts[kind.index()] = count;
    }
}

/// What one [`SyncEngine::pass`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PassReport {
    /// A snapshot ran (first sync, a reset, or an interrupted one resumed).
    pub snapshot: bool,
    pub pages: u32,
    pub changes: u32,
    /// Documents fetched again because a change named them (or something they show).
    pub refetched: u32,
    /// Something a UI reads from the mirror changed. The queue alone isn't that: it moves with every song, and the
    /// player has it ([`Self::queue`]).
    pub library: bool,
    /// The cursor after the pass.
    pub cursor: i64,
    /// Whether the mirrored queue was replaced: hand it to the player.
    pub queue: QueueNews,
    /// The user's alerts may have changed (a snapshot, or an `alerts` change): ask
    /// `Api::alerts` again. Alerts are online only, never mirrored.
    pub alerts: bool,
}

/// What a pass brought of the mirrored queue; of two, the later one here counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum QueueNews {
    #[default]
    Same,
    /// A snapshot, or a `queue` change.
    Changed,
    /// The server began another history (a backup was restored): its queue counts, though its version may be lower
    /// than the one known here.
    Restored,
}

/// What a page of changes asks for.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Documents to fetch again (a 404 deletes them).
    pub docs: BTreeSet<DocKey>,
    /// Entities whose showing documents must be refetched too (looked up in the mirror).
    pub shown: BTreeSet<DocKey>,
    /// Editions whose album page must be refetched once the edition is known (a new edition
    /// isn't on its album's page yet, and no change names the album).
    pub with_group: BTreeSet<DocKey>,
    /// Changes of data this client doesn't mirror (the cursor still moves past them).
    pub skipped: u32,
    /// Every mirrored copy list must be refetched (the user's copy rules changed, so any
    /// `plays_by_default` may have).
    pub all_copies: bool,
    /// An `alerts` change: the pass reports it ([`PassReport::alerts`]); nothing is mirrored.
    pub alerts: bool,
}

/// Turn a page of changes into work (see [`Plan`]). The op doesn't matter: a refetch shows the
/// current state, and a 404 is a delete.
pub fn plan(changes: &[ChangeDto]) -> Plan {
    let mut p = Plan::default();
    for c in changes {
        match c.change {
            Change::Artist { id, .. } => {
                p.docs.insert(DocKey::Artist(id));
                p.shown.insert(DocKey::Artist(id));
            }
            Change::Release { id, .. } => {
                p.docs.insert(DocKey::Edition(id));
                p.shown.insert(DocKey::Edition(id));
                p.with_group.insert(DocKey::Edition(id));
            }
            Change::Recording { id, .. } | Change::Assets { recording: id } => {
                p.docs.extend([DocKey::Recording(id), DocKey::Copies(id)]);
                p.shown.insert(DocKey::Recording(id));
            }
            Change::Playlist { id, .. } => {
                p.docs.extend([DocKey::Playlist(id), DocKey::Playlists]);
            }
            Change::Like { .. } => {
                p.docs.insert(DocKey::Likes);
            }
            Change::AlbumStar { .. } | Change::ArtistStar { .. } => {
                p.docs.insert(DocKey::Stars);
            }
            Change::Rating { .. } => {
                p.docs.insert(DocKey::Ratings);
            }
            Change::Exclusion { .. } => {
                p.docs.insert(DocKey::Exclusions);
            }
            Change::Queue { .. } => {
                p.docs.insert(DocKey::Queue);
            }
            Change::Settings => {
                p.docs.insert(DocKey::Settings);
            }
            Change::CopyPin { recording } => {
                p.docs.insert(DocKey::Copies(recording));
            }
            Change::CopyRules => {
                p.docs.insert(DocKey::CopyRules);
                p.all_copies = true;
            }
            // Online-only (MIRROR.md): devices come live from Connect; listens and requests
            // (curation) are read from the server when shown.
            Change::Device { .. } | Change::Listen { .. } | Change::Request { .. } => p.skipped += 1,
            Change::Alerts => {
                p.alerts = true;
                p.skipped += 1;
            }
        }
    }
    p
}

/// `docs` without what is `newer` here.
fn but<'a>(docs: &'a [Doc], newer: &HashSet<DocKey>) -> Vec<&'a Doc> {
    docs.iter().filter(|d| !newer.contains(&d.key())).collect()
}

/// Documents fetched for one page, ready to be written.
#[derive(Debug, Default)]
struct Batch {
    put: Vec<Doc>,
    gone: Vec<DocKey>,
    /// Merged-away ids and their survivors.
    moved: Vec<(DocKey, DocKey)>,
    /// When they began to be read.
    asked: Mark,
}

impl Batch {
    /// Whether it holds anything but the queue.
    fn beyond_the_queue(&self) -> bool {
        !self.gone.is_empty() || !self.moved.is_empty() || self.put.iter().any(|d| !matches!(d, Doc::Queue(_)))
    }

    /// What is gone or moved, and the documents of `put` not written before; what is `newer` here stays.
    async fn write_rest(&self, put: &[Doc], newer: &HashSet<DocKey>, tx: &mut MirrorTx) -> Result<(), MirrorError> {
        for k in self.gone.iter().filter(|k| !newer.contains(k)) {
            tx.delete(*k).await?;
        }
        for (from, into) in &self.moved {
            tx.moved(*from, *into).await?;
        }
        tx.put_many(&but(put, newer)).await?;
        Ok(())
    }
}

/// A place in the server's log: the last change applied, what the server marked it with, and what the
/// documents copied up to there can hold.
#[derive(Debug, Clone, Copy)]
struct Place {
    cursor: i64,
    mark: Option<i64>,
    /// The server's [`MIRROR_SHAPE`] and ours, as one number.
    shape: Option<i64>,
    /// The same of [`MIRROR_SHAPES`].
    shapes: Option<Shapes>,
}

/// What of the mirror may lack fields that the server's answers have now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outgrown {
    Nothing,
    /// These kinds, in the order of [`Shapes`] (the first of them is what the account sees).
    Kinds([bool; 6]),
    Everything,
}

const fn list(s: MirrorShapes) -> [u32; 7] {
    [s.sees, s.albums, s.editions, s.artists, s.recordings, s.copies, s.own]
}

/// The server's fingerprint and ours: either may be the one that knows a new field.
fn both(theirs: u32, ours: u32) -> i64 {
    i64::from(theirs) << 31 | i64::from(ours >> 1)
}

impl Place {
    /// Where `page` leaves us.
    fn after(page: &SyncPage) -> Self {
        let shapes = page.shapes.map(|theirs| {
            let (theirs, ours) = (list(theirs), list(MIRROR_SHAPES));
            std::array::from_fn(|i| both(theirs[i], ours[i]))
        });
        let shape = page.shape.map(|theirs| both(theirs, MIRROR_SHAPE));
        Self { cursor: page.cursor, mark: page.mark, shape, shapes }
    }

    /// Which documents copied at `self` may lack fields that those of `now` have.
    fn outgrown(self, now: Self) -> Outgrown {
        // Copied by 0.0.14, which kept one number for all: when it is still that one, we know them all.
        let old = list(SHAPES_OF_0_0_14).map(|s| both(s, s));
        let had = self.shapes.or_else(|| (self.shape.is_some() && self.shape == now.shape).then_some(old));
        match (had, now.shapes) {
            (Some(had), Some(has)) if had == has => Outgrown::Nothing,
            (Some(had), Some(has)) if had[0] == has[0] => {
                Outgrown::Kinds(std::array::from_fn(|i| had[i + 1] != has[i + 1]))
            }
            // A server from before it said so.
            (_, None) if now.shape.is_none() || now.shape == self.shape => Outgrown::Nothing,
            _ => Outgrown::Everything,
        }
    }
}

/// Keeps one mirror in step with one server.
#[derive(Debug, Clone)]
pub struct SyncEngine {
    api: Api,
    mirror: Mirror,
    list_page: u32,
    likes_page: u32,
    progress: Arc<watch::Sender<Option<SnapshotProgress>>>,
    /// When the last full copy ended (see [`RESNAPSHOT_EVERY`]).
    copied: Arc<Mutex<Option<Instant>>>,
}

impl SyncEngine {
    pub fn new(api: Api, mirror: Mirror) -> Self {
        Self {
            api: api.for_keeping(),
            mirror,
            list_page: LIST_PAGE,
            likes_page: MAX_LIKES,
            progress: Arc::new(watch::channel(None).0),
            copied: Arc::default(),
        }
    }

    /// A running snapshot's progress, page by page (`None` outside a snapshot): what a UI shows
    /// instead of an empty library during a first sync.
    pub fn progress(&self) -> watch::Receiver<Option<SnapshotProgress>> {
        self.progress.subscribe()
    }

    /// Smaller pages of the library's lists and of the likes, for tests of edits in the middle of a copy
    /// and of lists longer than one answer.
    #[cfg(any(test, feature = "test-util"))]
    #[must_use]
    pub fn with_pages(mut self, lists: u32, likes: u32) -> Self {
        self.list_page = lists.clamp(1, LIST_PAGE);
        self.likes_page = likes.clamp(1, MAX_LIKES);
        self
    }

    pub fn mirror(&self) -> &Mirror {
        &self.mirror
    }

    /// Whether `batch` changes the user's "show hidden" setting from what the mirror holds.
    async fn hidden_flipped(&self, batch: &Batch) -> Result<bool, SyncError> {
        let Some(new) = batch.put.iter().find_map(|d| match d {
            Doc::Settings(s) => Some(s.show_hidden),
            _ => None,
        }) else {
            return Ok(false);
        };
        // A mirror from before settings existed holds the defaults.
        let old: Option<UserSettingsDto> = self.mirror.get(DocKey::Settings).await?;
        Ok(old.unwrap_or_default().show_hidden != new)
    }

    fn copied_lately(&self) -> bool {
        let copied = *self.copied.lock().unwrap_or_else(PoisonError::into_inner);
        copied.is_some_and(|at| at.elapsed() < RESNAPSHOT_EVERY)
    }

    /// Where the pass reads the log from; the first one, and one after an interrupted copy, copies everything.
    async fn begin(&self, report: &mut PassReport) -> Result<Place, SyncError> {
        let state = self.mirror.state().await?;
        match (state.cursor, state.snapshot_from) {
            // A snapshot was interrupted: resume it (same generation, same starting cursor).
            (_, Some(_)) => {
                report.snapshot = true;
                // What began it is not known any more; it may have been a restored server.
                report.queue = QueueNews::Restored;
                report.alerts = true;
                self.snapshot(None).await
            }
            (Some(cursor), None) => Ok(Place { cursor, mark: state.mark, shape: state.shape, shapes: state.shapes }),
            // First sync: SYNC.md's recipe. Read `latest`, snapshot, continue from it.
            (None, None) => {
                let latest = Place::after(&retrying(|| self.api.sync(i64::MAX, 1)).await?);
                report.snapshot = true;
                report.queue = QueueNews::Changed;
                report.alerts = true;
                self.snapshot(Some(latest)).await
            }
        }
    }

    /// Bring the mirror up to date: snapshot if needed, then pull pages until none is left.
    pub async fn pass(&self) -> Result<PassReport, SyncError> {
        let mut report = PassReport::default();
        let mut at = self.begin(&mut report).await?;
        let mut server = None;
        loop {
            let mut page = retrying(|| self.api.sync_from(at.cursor, at.mark, PAGE)).await?;
            server = page.server.take().or(server);
            report.pages += 1;
            let behind = page.latest.saturating_sub(at.cursor);
            let far_behind = page.more && behind > RESNAPSHOT_OVER && !self.copied_lately();
            let outgrown = at.outgrown(Place::after(&page));
            if let Outgrown::Kinds(which) = outgrown
                && !page.reset
                && !far_behind
            {
                // Where they are, and the log goes on from where it was: what changes during the copy is in it.
                let copied = self.copy_again(which, Place::after(&page)).await?;
                report.refetched += copied;
                report.library |= copied > 0;
            }
            let outgrown = outgrown == Outgrown::Everything;
            if page.reset || far_behind || outgrown {
                let from = if page.reset {
                    info!(cursor = page.cursor, "sync: the server reset our cursor; taking a new snapshot");
                    report.queue = QueueNews::Restored;
                    Place::after(&page)
                } else if outgrown {
                    info!("sync: an upgrade added to what is mirrored; taking a fresh snapshot");
                    Place { cursor: page.latest, mark: None, ..Place::after(&page) }
                } else {
                    info!(
                        from = page.latest,
                        behind, "sync: too far behind to replay change by change; taking a fresh snapshot"
                    );
                    Place { cursor: page.latest, mark: None, ..Place::after(&page) }
                };
                report.snapshot = true;
                report.queue = report.queue.max(QueueNews::Changed);
                report.alerts = true;
                at = self.snapshot(Some(from)).await?;
                continue;
            }
            report.changes += u32::try_from(page.changes.len()).unwrap_or(u32::MAX);
            let plan = plan(&self.held(&page.changes).await?);
            report.alerts |= plan.alerts;
            let batch = self.refetch(&plan).await?;
            report.refetched +=
                u32::try_from(batch.put.len() + batch.gone.len() + batch.moved.len()).unwrap_or(u32::MAX);
            report.library |= batch.beyond_the_queue();
            if batch.put.iter().any(|d| matches!(d, Doc::Queue(_))) {
                report.queue = report.queue.max(QueueNews::Changed);
            }
            let flipped = self.hidden_flipped(&batch).await?;
            if flipped {
                // Hidden rows appear or vanish everywhere: no change names them all (SETTINGS.md). The new
                // setting comes with the snapshot: written before it, an app stopped in between never took one.
                info!("sync: \"show hidden\" changed; taking a new snapshot");
                (report.snapshot, report.queue) = (true, report.queue.max(QueueNews::Changed));
                self.note_moved(&batch).await?;
                at = self.snapshot(Some(Place::after(&page))).await?;
                continue;
            }
            self.apply(&batch, Place::after(&page)).await?;
            debug!(from = at.cursor, to = page.cursor, changes = page.changes.len(), "sync: page applied");
            at = Place::after(&page);
            if !page.more {
                break;
            }
        }
        report.cursor = at.cursor;
        let mut tx = self.mirror.write().await?;
        tx.set_synced_at(crate::writes::now().0).await?;
        tx.set_server_id(server.as_deref()).await?;
        tx.commit().await?;
        self.keep_genres(&report).await?;
        self.keep_history().await?;
        self.tell_kept().await?;
        Ok(report)
    }

    /// Keep where merged ids went: a snapshot holds only what is there, and says nothing of them.
    async fn note_moved(&self, batch: &Batch) -> Result<(), SyncError> {
        let mut tx = self.mirror.write().await?;
        for (from, into) in &batch.moved {
            tx.moved(*from, *into).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Write what a page of changes brought, then its cursor.
    async fn apply(&self, batch: &Batch, to: Place) -> Result<(), MirrorError> {
        let mut tx = self.write_batch(batch).await?;
        tx.set_cursor(to.cursor).await?;
        tx.set_mark(to.mark).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Write `batch`; what goes with it is said in the transaction this leaves open.
    async fn write_batch(&self, batch: &Batch) -> Result<MirrorTx, MirrorError> {
        // A long batch goes in by parts, so what else is written here waits little; each part is right by
        // itself, and after a break the same page comes again, since the cursor is written last.
        let (first, last) = batch.put.split_at(batch.put.len().saturating_sub(AT_ONCE));
        for some in first.chunks(AT_ONCE) {
            let mut tx = self.mirror.write().await?;
            let newer = self.mirror.sent().seen_since(batch.asked);
            tx.put_many(&but(some, &newer)).await?;
            self.on_top(batch.asked, &mut tx).await?;
            tx.commit().await?;
        }
        let mut tx = self.mirror.write().await?;
        batch.write_rest(last, &self.mirror.sent().seen_since(batch.asked), &mut tx).await?;
        self.on_top(batch.asked, &mut tx).await?;
        Ok(tx)
    }

    /// The user's writes stay visible on top of what the server sent: the unsent ones, and those it took only after
    /// it was `asked`. For the transaction that writes its answer.
    async fn on_top(&self, asked: Mark, tx: &mut MirrorTx) -> Result<(), MirrorError> {
        crate::writes::reapply(tx, &self.mirror.sent().since(asked)).await
    }

    /// `changes` without those of things that are none of this account's and aren't held here either.
    async fn held(&self, changes: &[ChangeDto]) -> Result<Vec<ChangeDto>, MirrorError> {
        let mut some = Vec::with_capacity(changes.len());
        for c in changes {
            let key = match c.change {
                Change::Artist { id, .. } => Some(DocKey::Artist(id)),
                Change::Release { id, .. } => Some(DocKey::Edition(id)),
                Change::Recording { id, .. } | Change::Assets { recording: id } => Some(DocKey::Recording(id)),
                _ => None,
            };
            match key {
                Some(key) if c.away && !self.mirror.has(key).await? => {}
                _ => some.push(c.clone()),
            }
        }
        Ok(some)
    }

    /// Fetch what a plan asks for, plus every document showing a changed entity, plus (in
    /// further rounds) catalogue pages the fetched ones name but the mirror lacks.
    async fn refetch(&self, plan: &Plan) -> Result<Batch, SyncError> {
        let mut want = plan.docs.clone();
        for &e in &plan.shown {
            want.extend(self.mirror.referrers(e).await?);
        }
        if plan.all_copies {
            let held: Vec<chorus_wire::catalog::CopyList> = self.mirror.list_all(DocKind::Copies).await?;
            want.extend(held.iter().map(|c| DocKey::Copies(c.recording)));
        }
        let mut done: BTreeSet<DocKey> = BTreeSet::new();
        let mut batch = Batch { asked: self.mirror.sent().mark(), ..Batch::default() };
        // Each round fetches only what is missing and was not asked for yet, so it ends.
        while !want.is_empty() {
            let keys: Vec<DocKey> = want.iter().copied().filter(|k| !done.contains(k)).collect();
            done.extend(keys.iter().copied());
            let mut next = BTreeSet::new();
            for (key, got) in self.fetch_all(keys).await? {
                if plan.with_group.contains(&key) {
                    next.extend(self.beside_edition(key, got.as_ref()).await?);
                }
                let Some(doc) = got else {
                    batch.gone.push(key);
                    continue;
                };
                // A merged-away id: the redirect answered with the survivor.
                if doc.key() != key {
                    batch.moved.push((key, doc.key()));
                }
                for r in doc.refs() {
                    if r.is_catalogue() && !done.contains(&r) && !self.mirror.has(r).await? {
                        next.insert(r);
                        if let DocKey::Recording(id) = r {
                            next.insert(DocKey::Copies(id));
                        }
                    }
                }
                if let Doc::Group(p) = &doc {
                    // Who it is by lists it: the page of an artist held from before a new album doesn't yet.
                    let listed = self.mirror.referrers(doc.key()).await?;
                    let by = p.group.credit.iter().map(|c| DocKey::Artist(c.artist));
                    next.extend(by.filter(|a| !listed.contains(a)));
                }
                batch.put.push(doc);
            }
            next.retain(|k| !done.contains(k));
            want = next;
        }
        if !done.contains(&DocKey::Likes) && self.changes_a_liked(&batch).await? {
            batch.put.extend(self.fetch_all(vec![DocKey::Likes]).await?.into_iter().filter_map(|(_, doc)| doc));
        }
        Ok(batch)
    }

    /// What else shows a changed edition (`None`: it is gone) without naming it: its album, and the page of every
    /// artist the album is by, which carries its summary (default edition, cover).
    async fn beside_edition(&self, key: DocKey, now: Option<&Doc>) -> Result<BTreeSet<DocKey>, SyncError> {
        let mut beside = BTreeSet::new();
        let before: Option<EditionPage> = self.mirror.get(key).await?;
        let now = match now {
            Some(Doc::Edition(p)) => Some(p.edition.group),
            _ => None,
        };
        if before.is_none() && now.is_none() {
            // Hidden from this person, before and now. The album it was on may lead elsewhere by now, and nothing
            // else would say so.
            beside.extend(self.mirror.gone_groups().await?);
        }
        for group in before.map(|p| p.edition.group).into_iter().chain(now).map(DocKey::Group) {
            beside.insert(group);
            beside.extend(self.mirror.referrers(group).await?.into_iter().filter(|k| matches!(k, DocKey::Artist(_))));
        }
        Ok(beside)
    }

    /// Whether a song in `batch` that the person marked reads otherwise than before: the list of marks
    /// carries each song whole (title, artist, album and its year), and no change names that list.
    async fn changes_a_liked(&self, batch: &Batch) -> Result<bool, SyncError> {
        let mut changed = BTreeSet::new();
        let mut redated = BTreeSet::new();
        for doc in &batch.put {
            match doc {
                Doc::Recording(now) => {
                    let before: Option<RecordingPage> = self.mirror.get(doc.key()).await?;
                    if before.is_some_and(|b| b != *now) {
                        changed.insert(now.id);
                    }
                }
                Doc::Edition(now) => {
                    let before: Option<EditionPage> = self.mirror.get(doc.key()).await?;
                    if before.is_some_and(|b| b.edition.date != now.edition.date) {
                        redated.insert(now.edition.id);
                    }
                }
                // An edition without a date shows its album's year.
                Doc::Group(now) => {
                    let before: Option<ReleaseGroupPage> = self.mirror.get(doc.key()).await?;
                    if before.is_some_and(|b| b.group.first_year != now.group.first_year) {
                        redated.extend(now.editions.iter().map(|e| e.id));
                    }
                }
                _ => {}
            }
        }
        for id in redated {
            let page: Option<EditionPage> = self.mirror.get(DocKey::Edition(id)).await?;
            changed.extend(page.iter().flat_map(|p| &p.media).flat_map(|m| &m.tracks).map(|t| t.recording));
        }
        if changed.is_empty() {
            return Ok(false);
        }
        let likes: Vec<LikeDto> = self.mirror.get(DocKey::Likes).await?.unwrap_or_default();
        Ok(likes.iter().filter_map(|l| l.recording).any(|r| changed.contains(&r)))
    }

    /// Read these documents again from the server, the person's unsent writes on top: what the mirror
    /// showed for a refused write is taken back.
    pub(crate) async fn read_again(&self, keys: Vec<DocKey>) -> Result<(), SyncError> {
        let asked = self.mirror.sent().mark();
        let got = self.fetch_all(keys.clone()).await?;
        let mut tx = self.mirror.write().await?;
        self.mirror.sent().saw(&keys);
        for (key, doc) in got {
            match doc {
                Some(d) => tx.put(&d).await?,
                None => tx.delete(key).await?,
            }
        }
        self.on_top(asked, &mut tx).await?;
        tx.commit().await?;
        Ok(())
    }

    /// The lists of playlists and folders again, with what they name that isn't here, and `one` of them.
    pub(crate) async fn read_playlists_again(&self, one: Option<PlaylistUid>) -> Result<(), SyncError> {
        self.read_again([DocKey::Playlists].into_iter().chain(one.map(DocKey::Playlist)).collect()).await?;
        let listed: Option<PlaylistList> = self.mirror.get(DocKey::Playlists).await?;
        let mut new = Vec::new();
        for p in listed.iter().flat_map(|l| &l.playlists) {
            let key = DocKey::Playlist(p.id);
            if !self.mirror.has(key).await? {
                new.push(key);
            }
        }
        if new.is_empty() { Ok(()) } else { self.read_again(new).await }
    }

    async fn fetch_all(&self, keys: Vec<DocKey>) -> Result<Vec<fetch::Got>, Failure> {
        fetch::all(&self.api, keys, self.likes_page).await
    }

    /// Mirror everything from scratch. `start` is the cursor the log continues from afterwards
    /// (`None`: resume the snapshot already in progress). Returns that cursor.
    ///
    /// Keyset walks over the bulk snapshot routes (each page in its own transaction): a row
    /// deleted on the server mid-copy can't make a page skip another, as offsets would. Rows
    /// created or changed mid-copy are in the change log after `start`, which the caller pulls
    /// next. Resumable: a resumed snapshot walks again in the same generation (idempotent
    /// upserts), and the sweep at the end only removes documents it didn't see.
    async fn snapshot(&self, start: Option<Place>) -> Result<Place, SyncError> {
        self.progress.send_replace(Some(SnapshotProgress::default()));
        let done = self.copy_everything(start).await;
        self.progress.send_replace(None);
        if done.is_ok() {
            *self.copied.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        }
        done
    }

    /// [`Self::snapshot`]'s work, while its progress is published.
    async fn copy_everything(&self, start: Option<Place>) -> Result<Place, SyncError> {
        if let Some(from) = start {
            info!(from = from.cursor, "sync: snapshot starts");
            let mut tx = self.mirror.write().await?;
            tx.begin_snapshot(from.cursor).await?;
            tx.set_mark(from.mark).await?;
            tx.set_shape(from.shape, from.shapes).await?;
            tx.commit().await?;
        } else {
            info!("sync: resuming an interrupted snapshot");
        }
        let n = self.list_page;
        let api = &self.api;
        for kind in SnapshotKind::ALL {
            let started = std::time::Instant::now();
            self.copy_kind(kind, api, n).await?;
            self.progress.send_modify(|p| {
                if let Some(p) = p {
                    p.finished += 1;
                }
            });
            info!(?kind, ms = started.elapsed().as_millis(), "sync: snapshot kind copied");
        }

        let asked = self.mirror.sent().mark();
        let own = self.fetch_own().await?;
        let mut tx = self.mirror.write().await?;
        tx.put_many(&own).await?;
        // In the same step: what the person did and the server doesn't know yet never leaves the screen.
        let from = tx.finish_snapshot().await?;
        tx.set_checked_at(crate::writes::now().0).await?;
        self.on_top(asked, &mut tx).await?;
        tx.commit().await?;
        let counts = self.mirror.counts().await?;
        info!(from, ?counts, "sync: snapshot done");
        let state = self.mirror.state().await?;
        Ok(Place { cursor: from, mark: state.mark, shape: state.shape, shapes: state.shapes })
    }

    /// Copy some kinds once more in place, after an upgrade that gave them a field. Nothing is swept, so the
    /// library stays whole and usable meanwhile, and nobody is shown a progress; broken off, it starts over.
    async fn copy_again(&self, which: [bool; 6], now: Place) -> Result<u32, SyncError> {
        info!(?which, "sync: an upgrade added to what is mirrored; copying these kinds again");
        let mut copied = 0_u32;
        for (kind, _) in SnapshotKind::ALL.into_iter().zip(which).filter(|(_, on)| *on) {
            self.copy_kind(kind, &self.api, self.list_page).await?;
            copied += 1;
        }
        let asked = self.mirror.sent().mark();
        let own = if which[5] { self.fetch_own().await? } else { Vec::new() };
        copied += u32::from(which[5]);
        let mut tx = self.mirror.write().await?;
        tx.put_many(&own).await?;
        self.on_top(asked, &mut tx).await?;
        tx.set_shape(now.shape, now.shapes).await?;
        tx.commit().await?;
        Ok(copied)
    }

    /// The person's own data. It is small: whole lists, and each playlist's page.
    async fn fetch_own(&self) -> Result<Vec<Doc>, Failure> {
        let playlists = self.fetch_all(vec![DocKey::Playlists]).await?.pop().and_then(|(_, doc)| doc);
        let mut keys = vec![
            DocKey::Likes,
            DocKey::Stars,
            DocKey::Ratings,
            DocKey::Exclusions,
            DocKey::Queue,
            DocKey::Settings,
            DocKey::CopyRules,
        ];
        if let Some(Doc::Playlists(l)) = &playlists {
            keys.extend(l.playlists.iter().map(|p| DocKey::Playlist(p.id)));
        }
        let got = self.fetch_all(keys).await?;
        Ok(playlists.into_iter().chain(got.into_iter().filter_map(|(_, doc)| doc)).collect())
    }

    /// Copy one snapshot kind through its bulk route; one closed to this account holds nothing.
    async fn copy_kind(&self, kind: SnapshotKind, api: &Api, n: u32) -> Result<(), SyncError> {
        match self.copy_open_kind(kind, api, n).await {
            Err(SyncError::Api(f)) if f.is_closed() => Ok(()),
            done => done,
        }
    }

    async fn copy_open_kind(&self, kind: SnapshotKind, api: &Api, n: u32) -> Result<(), SyncError> {
        match kind {
            SnapshotKind::Albums => {
                self.walk(kind, |a| async move {
                    Ok(retrying(|| api.snapshot_release_groups(a, n)).await?.docs(Doc::Group))
                })
                .await
            }
            SnapshotKind::Editions => {
                self.walk(
                    kind,
                    |a| async move { Ok(retrying(|| api.snapshot_releases(a, n)).await?.docs(Doc::Edition)) },
                )
                .await
            }
            SnapshotKind::Artists => {
                self.walk(kind, |a| async move { Ok(retrying(|| api.snapshot_artists(a, n)).await?.docs(Doc::Artist)) })
                    .await
            }
            SnapshotKind::Recordings => {
                self.walk(kind, |a| async move {
                    Ok(retrying(|| api.snapshot_recordings(a, n)).await?.docs(Doc::Recording))
                })
                .await
            }
            SnapshotKind::Copies => {
                self.walk(kind, |a| async move {
                    Ok(retrying(|| api.snapshot_recording_copies(a, n)).await?.docs(Doc::Copies))
                })
                .await
            }
        }
    }

    /// Walk one bulk snapshot route to its end, a transaction per page. The next page is
    /// fetched while the current one is written, so the server's work and the mirror's overlap.
    async fn walk<F, Fut>(&self, kind: SnapshotKind, page: F) -> Result<(), SyncError>
    where
        F: Fn(i64) -> Fut,
        Fut: Future<Output = Result<Paged, SyncError>>,
    {
        let mut current = page(0).await?;
        if let Some(total) = current.total {
            self.progress.send_modify(|p| {
                if let Some(p) = p {
                    p.counts[kind.index()].total = Some(total);
                }
            });
        }
        loop {
            let (written, fetched) = match current.next {
                Some(after) => {
                    let (w, f) = future::join(self.write_page(kind, &current), page(after)).await;
                    (w, Some(f))
                }
                None => (self.write_page(kind, &current).await, None),
            };
            written?;
            match fetched {
                Some(next) => current = next?,
                None => return Ok(()),
            }
        }
    }

    /// One snapshot page into the mirror, [`AT_ONCE`] documents in a transaction; the progress counts it.
    async fn write_page(&self, kind: SnapshotKind, page: &Paged) -> Result<(), SyncError> {
        for some in page.items.chunks(AT_ONCE) {
            let mut tx = self.mirror.write().await?;
            tx.put_many(some).await?;
            tx.commit().await?;
        }
        let n = u32::try_from(page.items.len()).unwrap_or(u32::MAX);
        self.progress.send_modify(|p| {
            if let Some(p) = p {
                p.counts[kind.index()].done += n;
            }
        });
        Ok(())
    }
}

/// One bulk snapshot page, as documents.
#[derive(Debug)]
struct Paged {
    items: Vec<Doc>,
    next: Option<i64>,
    total: Option<u32>,
}

/// `SnapshotPage<T>` → documents.
trait IntoDocs<T> {
    fn docs(self, f: fn(T) -> Doc) -> Paged;
}

impl<T> IntoDocs<T> for chorus_wire::sync::SnapshotPage<T> {
    fn docs(self, f: fn(T) -> Doc) -> Paged {
        Paged { items: self.items.into_iter().map(f).collect(), next: self.next, total: self.total }
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::change::Op;
    use chorus_domain::id::Uid;

    use super::*;

    fn entry(seq: i64, change: Change) -> ChangeDto {
        ChangeDto { seq, at: 0, change, away: false }
    }

    #[test]
    fn every_mirrored_change_names_its_documents_and_the_rest_are_skipped() {
        let (r, a, rec, pl) = (Uid::from_u128(5), Uid::from_u128(2), Uid::from_u128(9), Uid::from_u128(4));
        let changes = [
            entry(1, Change::Release { id: r, op: Op::Upsert }),
            entry(2, Change::Release { id: r, op: Op::Delete }),
            entry(3, Change::Artist { id: a, op: Op::Delete }),
            entry(5, Change::Assets { recording: rec }),
            entry(6, Change::Recording { id: rec, op: Op::Upsert }),
            entry(7, Change::Like { recording: rec, op: Op::Delete }),
            entry(8, Change::Queue { version: 4 }),
            entry(9, Change::Device { id: chorus_domain::id::Uid::from_u128(0x7e57_000d), op: Op::Upsert }),
            entry(10, Change::Listen { id: chorus_domain::id::Uid::from_u128(0x7e57_0003), op: Op::Upsert }),
            entry(11, Change::Playlist { id: pl, op: Op::Upsert }),
            entry(12, Change::ArtistStar { artist: a, op: Op::Upsert }),
        ];
        let p = plan(&changes);
        assert_eq!(
            p.docs,
            BTreeSet::from([
                DocKey::Edition(r),
                DocKey::Artist(a),
                DocKey::Recording(rec),
                DocKey::Copies(rec),
                DocKey::Likes,
                DocKey::Queue,
                DocKey::Playlist(pl),
                DocKey::Playlists,
                DocKey::Stars,
            ])
        );
        assert_eq!(p.shown, BTreeSet::from([DocKey::Edition(r), DocKey::Artist(a), DocKey::Recording(rec)]));
        assert_eq!(p.with_group, BTreeSet::from([DocKey::Edition(r)]));
        assert_eq!(p.skipped, 2);
    }
}
