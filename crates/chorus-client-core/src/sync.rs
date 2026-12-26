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

use std::collections::BTreeSet;
use std::sync::Arc;

use chorus_domain::id::PlaylistUid;
use chorus_wire::catalog::{EditionPage, RecordingPage, ReleaseGroupPage};
use chorus_wire::likes::LikeDto;
use chorus_wire::playlists::PlaylistList;
use chorus_wire::settings::UserSettingsDto;
use chorus_wire::sync::{
    ChangeDto, MIRROR_SHAPE, MIRROR_SHAPES, MirrorShapes, SHAPES_OF_0_0_14, SyncChange as Change, SyncPage,
};
use thiserror::Error;
use tokio::sync::watch;
use tracing::{debug, info};

use crate::api::{Admission, Api, Failure};
use crate::mirror::{Doc, DocKey, DocKind, Mirror, MirrorError, MirrorTx, Shapes};

mod beside;
mod copy;
mod fetch;
mod sums;

use crate::writes::Mark;
#[cfg(any(test, feature = "test-util"))]
pub use fetch::IN_HASTE;
use fetch::{MAX_LIKES, retrying};
pub use sums::Suspects;

/// Changes per `/api/sync` page. A document that several of them name is read once, so a long page is less work.
const PAGE: u32 = 2_000;
/// Detail pages per bulk snapshot page (the server's cap). A server page costs a fixed number
/// of queries whatever its size, so bigger pages mean fewer round trips (session 012: 500 rows
/// of edition pages are about 1 MB of JSON).
pub const LIST_PAGE: u32 = 500;
/// Documents written in one transaction: what else is written here waits for no more than these.
const AT_ONCE: usize = 100;
/// A mirror this many changes behind is compared with the server instead ([`SyncEngine::level`]): replayed change by
/// change, the same documents are read again and again. A server at work changes tens of thousands of things a day, most
/// of them more than once and many of no interest here (32,000 a day on a real one, 2026-12-25).
const COMPARE_OVER: i64 = 2_000;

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

impl Plan {
    /// These too, as if a change had named them.
    fn also(&mut self, unsure: Vec<DocKey>) {
        for key in unsure {
            self.docs.insert(key);
            if key.is_catalogue() {
                self.shown.insert(key);
            }
            if matches!(key, DocKey::Edition(_)) {
                self.with_group.insert(key);
            }
        }
    }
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

/// Documents fetched for one page, ready to be written.
#[derive(Debug)]
struct Batch {
    put: Vec<Doc>,
    gone: Vec<DocKey>,
    /// Merged-away ids and their survivors.
    moved: Vec<(DocKey, DocKey)>,
    /// The server failed at these: they stay as they are here, and are asked for again.
    failed: Vec<DocKey>,
    /// When they began to be read.
    asked: Mark,
}

impl Batch {
    fn new(asked: Mark) -> Self {
        Self { put: Vec::new(), gone: Vec::new(), moved: Vec::new(), failed: Vec::new(), asked }
    }

    /// How many documents it changes.
    fn len(&self) -> u32 {
        u32::try_from(self.put.len() + self.gone.len() + self.moved.len()).unwrap_or(u32::MAX)
    }

    /// Whether it holds anything but the queue.
    fn beyond_the_queue(&self) -> bool {
        !self.gone.is_empty() || !self.moved.is_empty() || self.put.iter().any(|d| !matches!(d, Doc::Queue(_)))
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
}

impl SyncEngine {
    pub fn new(api: Api, mirror: Mirror) -> Self {
        Self {
            api: api.for_keeping(),
            mirror,
            list_page: LIST_PAGE,
            likes_page: MAX_LIKES,
            progress: Arc::new(watch::channel(None).0),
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

    /// Whether `docs` change the user's "show hidden" setting from what the mirror holds.
    async fn hidden_flipped(&self, docs: &[Doc]) -> Result<bool, SyncError> {
        let Some(new) = docs.iter().find_map(|d| match d {
            Doc::Settings(s) => Some(s.show_hidden),
            _ => None,
        }) else {
            return Ok(false);
        };
        // A mirror from before settings existed holds the defaults.
        let old: Option<UserSettingsDto> = self.mirror.get(DocKey::Settings).await?;
        Ok(old.unwrap_or_default().show_hidden != new)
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
        let _alone = self.mirror.syncing().await;
        let mut report = PassReport::default();
        let mut at = self.begin(&mut report).await?;
        let mut server = None;
        // Once a pass: a server that changes faster than it is compared is replayed after that.
        let mut compared = false;
        loop {
            let mut page = retrying(|| self.api.sync_from(at.cursor, at.mark, PAGE)).await?;
            server = page.server.take().or(server);
            report.pages += 1;
            let now = Place::after(&page);
            let newest = Place { cursor: page.latest, mark: None, ..now };
            let outgrown = at.outgrown(now);
            if page.reset || outgrown == Outgrown::Everything {
                let from = if page.reset {
                    info!(cursor = page.cursor, "sync: the server reset our cursor; taking a new snapshot");
                    report.queue = QueueNews::Restored;
                    now
                } else {
                    info!("sync: an upgrade added to what is mirrored; taking a fresh snapshot");
                    newest
                };
                at = self.anew(from, &mut report).await?;
                continue;
            }
            if let Outgrown::Kinds(which) = outgrown {
                info!(?which, "sync: an upgrade added to what is mirrored; comparing these kinds");
                // The log goes on from where it was: what changes meanwhile is in it.
                if !self.level(which, now, None, &mut report).await? {
                    at = self.anew(newest, &mut report).await?;
                    continue;
                }
            }
            let behind = page.latest.saturating_sub(at.cursor);
            if page.more && behind > COMPARE_OVER && !compared {
                compared = true;
                info!(behind, "sync: many changes behind; comparing instead of replaying them");
                at = if self.level([true; 6], now, Some(newest), &mut report).await? {
                    newest
                } else {
                    self.anew(newest, &mut report).await?
                };
                continue;
            }
            report.changes += u32::try_from(page.changes.len()).unwrap_or(u32::MAX);
            let mut plan = plan(&self.held(&page.changes).await?);
            plan.also(self.mirror.unsure().await?);
            report.alerts |= plan.alerts;
            let batch = self.refetch(&plan).await?;
            report.refetched += batch.len();
            report.library |= batch.beyond_the_queue();
            if batch.put.iter().any(|d| matches!(d, Doc::Queue(_))) {
                report.queue = report.queue.max(QueueNews::Changed);
            }
            let flipped = self.hidden_flipped(&batch.put).await?;
            if flipped {
                // Hidden rows appear or vanish everywhere: no change names them all (SETTINGS.md). The new
                // setting comes with the snapshot: written before it, an app stopped in between never took one.
                info!("sync: \"show hidden\" changed; taking a new snapshot");
                self.note_moved(&batch).await?;
                at = self.anew(now, &mut report).await?;
                continue;
            }
            self.apply(&batch, now).await?;
            debug!(from = at.cursor, to = page.cursor, changes = page.changes.len(), "sync: page applied");
            at = now;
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

    /// A fresh snapshot in the middle of a pass; where the log goes on.
    async fn anew(&self, from: Place, report: &mut PassReport) -> Result<Place, SyncError> {
        report.snapshot = true;
        report.queue = report.queue.max(QueueNews::Changed);
        report.alerts = true;
        self.snapshot(Some(from)).await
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
            tx.settle(some, &[], &[], &batch.asked).await?;
            tx.commit().await?;
        }
        let mut tx = self.mirror.write().await?;
        tx.settle(last, &batch.gone, &batch.moved, &batch.asked).await?;
        tx.doubt(&batch.failed).await?;
        Ok(tx)
    }

    /// These are to be read from the server with every pass, until it answered.
    pub(crate) async fn doubt(&self, keys: &[DocKey]) -> Result<(), MirrorError> {
        let mut tx = self.mirror.write().await?;
        tx.doubt(keys).await?;
        tx.commit().await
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
        let mut batch = Batch::new(self.mirror.sent().mark());
        // Each round fetches only what is missing and was not asked for yet, so it ends.
        while !want.is_empty() {
            let keys: Vec<DocKey> = want.iter().copied().filter(|k| !done.contains(k)).collect();
            done.extend(keys.iter().copied());
            let mut next = BTreeSet::new();
            let found = self.fetch_all(keys).await?;
            batch.failed.extend(found.failed);
            for (key, got) in found.got {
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
            let likes = self.fetch_all(vec![DocKey::Likes]).await?;
            batch.failed.extend(likes.failed);
            batch.put.extend(likes.got.into_iter().filter_map(|(_, doc)| doc));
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
        // Two of these may be under way at once, and beside a pass: the one asked for first may come last.
        let mut batch = Batch::new(self.mirror.sent().mark());
        let found = self.fetch_all(keys).await?;
        batch.failed = found.failed;
        for (key, doc) in found.got {
            match doc {
                Some(doc) => batch.put.push(doc),
                None => batch.gone.push(key),
            }
        }
        Ok(self.write_batch(&batch).await?.commit().await?)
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

    async fn fetch_all(&self, keys: Vec<DocKey>) -> Result<fetch::Found, Failure> {
        fetch::all(&self.api, keys, self.likes_page).await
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
