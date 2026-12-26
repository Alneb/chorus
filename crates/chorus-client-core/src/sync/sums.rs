//! The mirror looks itself over (docs/design/MIRROR.md §Looking itself over) [G-478]. A pass fetches what
//! the changes name, and what shows that; a page that changed without either would stay as it was for
//! good. So once a day every document is compared with the server's by the sum of its content, and one
//! that reads otherwise, is missing here or is gone there is fetched again.
//!
//! Comparing ([`SyncEngine::look_over`]) only reads, and may run beside passes: a document changed
//! meanwhile is fetched once more than needed. Mending ([`SyncEngine::mend`]) writes, and takes its turn
//! between them, so it never puts an older page over a newer one.

use std::collections::{BTreeSet, HashMap};

use chorus_domain::change::SumKind;
use tracing::{debug, info};

use super::copy::Own;
use super::fetch::retrying;
use super::{
    Batch, MIRROR_SHAPES, PassReport, Place, Plan, QueueNews, SnapshotKind, SyncEngine, SyncError, both, list,
};
use crate::mirror::{Doc, DocKey, DocKind, Shapes};

/// How long a look at the mirror is good for.
const LOOK_EVERY_MS: i64 = 24 * 60 * 60 * 1000;

/// More of one kind to read again than this, and the whole kind is copied by its bulk route: 500 come in one answer
/// there, 64 when each is asked for by name.
pub(super) const COPY_OVER: usize = 2_000;

/// Documents summed at once here: the text of a few hundred is read in one go.
const SUMMED_AT_ONCE: u32 = 200;

/// What [`SyncEngine::compare`] found of one kind.
#[derive(Debug, Default)]
struct Differing {
    /// Missing here, or reading otherwise.
    read: Vec<DocKey>,
    /// Held here and not listed there: gone, or merged into another, which asking for it tells.
    unlisted: Vec<DocKey>,
}

/// Whether the server and this app know the same fields of the kind at `at`: only then do its sums say anything.
fn same_form(theirs: Option<Shapes>, at: usize) -> bool {
    let ours = list(MIRROR_SHAPES)[at];
    theirs.is_some_and(|s| s[at] == both(ours, ours))
}

/// Each kind of catalogue document: how the server's sums and the mirror name it, and its place in
/// [`crate::mirror::Shapes`].
const KINDS: [(SumKind, DocKind, usize); 5] = [
    (SumKind::ReleaseGroups, DocKind::Group, 1),
    (SumKind::Releases, DocKind::Edition, 2),
    (SumKind::Artists, DocKind::Artist, 3),
    (SumKind::Recordings, DocKind::Recording, 4),
    (SumKind::RecordingCopies, DocKind::Copies, 5),
];

/// The documents that read otherwise than the server's ([`SyncEngine::look_over`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Suspects(BTreeSet<DocKey>);

impl Suspects {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl SyncEngine {
    /// Whether it is time to compare the mirror with the server: a day after the last time, or after it was
    /// copied whole. A mirror whose first copy isn't done has nothing to compare.
    pub async fn look_over_due(&self) -> Result<bool, SyncError> {
        let state = self.mirror.state().await?;
        let since = state.checked_at.map(|at| crate::writes::now().0 - at);
        Ok(state.cursor.is_some()
            && state.snapshot_from.is_none()
            && !since.is_some_and(|since| (0..LOOK_EVERY_MS).contains(&since)))
    }

    /// Compare every catalogue document with the server's. A kind whose form isn't the same on both sides (one
    /// of them is newer) says nothing by its sums and is left out; so is everything with a server that has none.
    pub async fn look_over(&self) -> Result<Suspects, SyncError> {
        let shapes = self.mirror.state().await?.shapes;
        let mut suspects = BTreeSet::new();
        for (kind, held, at) in KINDS {
            if !same_form(shapes, at) {
                debug!(%kind, "sync: another form than the server's; not compared");
                continue;
            }
            match self.compare(kind, held).await {
                Ok(found) => suspects.extend(found.read.into_iter().chain(found.unlisted)),
                // A server from before the sums, or an account without a library.
                Err(SyncError::Api(f)) if f.is_not_found() || f.is_closed() => break,
                Err(e) => return Err(e),
            }
        }
        Ok(Suspects(suspects))
    }

    async fn compare(&self, kind: SumKind, held: DocKind) -> Result<Differing, SyncError> {
        let mut here: HashMap<String, u32> = HashMap::new();
        let mut last = String::new();
        loop {
            let some = self.mirror.sums(held, &last, SUMMED_AT_ONCE).await?;
            let Some((id, _)) = some.last() else { break };
            last.clone_from(id);
            here.extend(some);
        }
        let mut found = Differing::default();
        let mut after = 0;
        loop {
            let page = retrying(|| self.api.sync_sums(kind, after, self.list_page)).await?;
            for there in page.items {
                if here.remove(&there.id) != Some(there.sum) {
                    found.read.push(DocKey::parse(held.as_str(), &there.id)?);
                }
            }
            match page.next {
                Some(next) => after = next,
                None => break,
            }
        }
        for id in here.into_keys() {
            found.unlisted.push(DocKey::parse(held.as_str(), &id)?);
        }
        Ok(found)
    }

    /// Bring the kinds `which` (in the order of [`Shapes`], the first left out) to what the server has now, reading
    /// only what differs. In place: the library stays whole and usable meanwhile, and broken off it starts over.
    /// `to`: where the log goes on afterwards, read before this began; `None` leaves the cursor. `false`: this
    /// server can't say what differs.
    pub(super) async fn level(
        &self,
        which: [bool; 6],
        now: Place,
        to: Option<Place>,
        report: &mut PassReport,
    ) -> Result<bool, SyncError> {
        let asked = self.mirror.sent().mark();
        // Before the catalogue: "show hidden" switched meanwhile is then found by the log, which starts before it.
        let mut own = if which[5] { self.fetch_own().await? } else { Own::default() };
        let flipped = to.is_none() && self.hidden_flipped(&own.docs).await?;
        if flipped {
            // The library is only compared in part: written here, the switch would no longer be seen as one.
            own.docs.retain(|doc| !matches!(doc, Doc::Settings(_)));
        }
        let mut docs = BTreeSet::new();
        for (((sums, held, at), kind), _) in KINDS.into_iter().zip(SnapshotKind::ALL).zip(which).filter(|(_, on)| *on) {
            let found = match self.compare(sums, held).await {
                Ok(found) => found,
                Err(SyncError::Api(f)) if f.is_not_found() => return Ok(false),
                Err(SyncError::Api(f)) if f.is_closed() => continue,
                Err(e) => return Err(e),
            };
            info!(%sums, differ = found.read.len(), unlisted = found.unlisted.len(), "sync: compared");
            if !same_form(now.shapes, at) || found.read.len() > COPY_OVER {
                self.copy_kind(kind, &self.api, self.list_page).await?;
                report.refetched += u32::try_from(found.read.len()).unwrap_or(u32::MAX);
                report.library |= !found.read.is_empty();
            } else {
                docs.extend(found.read);
            }
            docs.extend(found.unlisted);
        }
        let mut batch = self.refetch(&Plan { docs, ..Plan::default() }).await?;
        // What was asked for first of all this.
        batch.asked = asked;
        self.add_own(own, &mut batch).await?;
        report.refetched += batch.len();
        report.library |= batch.beyond_the_queue();
        if batch.put.iter().any(|d| matches!(d, Doc::Queue(_))) {
            report.queue = report.queue.max(QueueNews::Changed);
        }
        let mut tx = self.write_batch(&batch).await?;
        tx.set_shape(now.shape, now.shapes).await?;
        if flipped {
            tx.doubt(&[DocKey::Settings]).await?;
        }
        if let Some(to) = to {
            tx.set_cursor(to.cursor).await?;
            tx.set_mark(to.mark).await?;
            tx.set_checked_at(crate::writes::now().0).await?;
            // Read before the songs it shows.
            tx.doubt(&[DocKey::Likes]).await?;
            report.alerts = true;
        }
        tx.commit().await?;
        Ok(true)
    }

    /// Of the person's lists just read, those that differ, and what they no longer name.
    async fn add_own(&self, own: Own, batch: &mut Batch) -> Result<(), SyncError> {
        let mut lists: BTreeSet<DocKey> = own.failed.iter().copied().collect();
        // Without the list of them, no playlist is known to be gone.
        let listed = !lists.contains(&DocKey::Playlists);
        batch.failed.extend(own.failed);
        for doc in own.docs {
            lists.insert(doc.key());
            if self.mirror.differs(&doc).await? {
                batch.put.push(doc);
            }
        }
        // A playlist deleted without a word. One made here and not sent yet is put back by what waits for it.
        if listed && lists.contains(&DocKey::Playlists) {
            for (id, _) in self.mirror.sums(DocKind::Playlist, "", u32::MAX).await? {
                let key = DocKey::parse(DocKind::Playlist.as_str(), &id)?;
                if !lists.contains(&key) {
                    batch.gone.push(key);
                }
            }
        }
        Ok(())
    }

    /// Fetch what a look found again, and the person's own lists with it (they are few, and show songs too).
    /// Not while a pass runs. Answers how many documents were put right.
    pub async fn mend(&self, suspects: Suspects) -> Result<u32, SyncError> {
        let _alone = self.mirror.syncing().await;
        let mut batch = self.refetch(&Plan { docs: suspects.0, ..Plan::default() }).await?;
        let mut own = self.fetch_own().await?;
        // The queue goes to the player and the settings may ask for a new copy: a pass sees to both.
        let version = self.mirror.queue().await?.map(|q| q.version);
        let mut for_a_pass = Vec::new();
        for doc in &own.docs {
            match doc {
                Doc::Queue(q) if version != Some(q.version) => for_a_pass.push(doc.key()),
                Doc::Settings(_) if self.mirror.differs(doc).await? => for_a_pass.push(doc.key()),
                _ => {}
            }
        }
        own.docs.retain(|doc| !matches!(doc, Doc::Queue(_) | Doc::Settings(_)));
        self.add_own(own, &mut batch).await?;
        let mended = batch.len();
        let mut tx = self.write_batch(&batch).await?;
        tx.doubt(&for_a_pass).await?;
        tx.set_checked_at(crate::writes::now().0).await?;
        tx.commit().await?;
        if mended > 0 {
            info!(mended, "sync: the mirror differed from the server and was put right");
        }
        Ok(mended)
    }
}
