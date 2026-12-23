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

use super::fetch::retrying;
use super::{MIRROR_SHAPES, Plan, SyncEngine, SyncError, both, list};
use crate::mirror::{Doc, DocKey, DocKind};

/// How long a look at the mirror is good for.
const LOOK_EVERY_MS: i64 = 24 * 60 * 60 * 1000;

/// Documents summed at once here: the text of a few hundred is read in one go.
const SUMMED_AT_ONCE: u32 = 200;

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
        let ours = list(MIRROR_SHAPES);
        let mut suspects = BTreeSet::new();
        for (kind, held, at) in KINDS {
            if shapes.is_none_or(|s| s[at] != both(ours[at], ours[at])) {
                debug!(%kind, "sync: another form than the server's; not compared");
                continue;
            }
            match self.compare(kind, held).await {
                Ok(found) => suspects.extend(found),
                // A server from before the sums, or an account without a library.
                Err(SyncError::Api(f)) if f.is_not_found() || f.is_closed() => break,
                Err(e) => return Err(e),
            }
        }
        Ok(Suspects(suspects))
    }

    async fn compare(&self, kind: SumKind, held: DocKind) -> Result<Vec<DocKey>, SyncError> {
        let mut here: HashMap<String, u32> = HashMap::new();
        let mut last = String::new();
        loop {
            let some = self.mirror.sums(held, &last, SUMMED_AT_ONCE).await?;
            let Some((id, _)) = some.last() else { break };
            last.clone_from(id);
            here.extend(some);
        }
        let mut suspects = Vec::new();
        let mut after = 0;
        loop {
            let page = retrying(|| self.api.sync_sums(kind, after, self.list_page)).await?;
            for there in page.items {
                if here.remove(&there.id) != Some(there.sum) {
                    suspects.push(DocKey::parse(held.as_str(), &there.id)?);
                }
            }
            match page.next {
                Some(next) => after = next,
                None => break,
            }
        }
        // What the server didn't list: gone, or merged into another, which asking for it tells.
        for id in here.into_keys() {
            suspects.push(DocKey::parse(held.as_str(), &id)?);
        }
        Ok(suspects)
    }

    /// Fetch what a look found again, and the person's own lists with it (they are few, and show songs too).
    /// Not while a pass runs. Answers how many documents were put right.
    pub async fn mend(&self, suspects: Suspects) -> Result<u32, SyncError> {
        let mut batch = self.refetch(&Plan { docs: suspects.0, ..Plan::default() }).await?;
        let mut lists = BTreeSet::new();
        for doc in self.fetch_own().await? {
            // The queue goes to the player and the settings may ask for a new copy: a pass sees to both.
            if matches!(doc, Doc::Queue(_) | Doc::Settings(_)) {
                continue;
            }
            lists.insert(doc.key());
            if self.mirror.differs(&doc).await? {
                batch.put.push(doc);
            }
        }
        // A playlist deleted without a word. One made here and not sent yet is put back by what waits for it.
        if lists.contains(&DocKey::Playlists) {
            for (id, _) in self.mirror.sums(DocKind::Playlist, "", u32::MAX).await? {
                let key = DocKey::parse(DocKind::Playlist.as_str(), &id)?;
                if !lists.contains(&key) {
                    batch.gone.push(key);
                }
            }
        }
        let mended = u32::try_from(batch.put.len() + batch.gone.len() + batch.moved.len()).unwrap_or(u32::MAX);
        let mut tx = self.write_batch(&batch).await?;
        tx.set_checked_at(crate::writes::now().0).await?;
        tx.commit().await?;
        if mended > 0 {
            info!(mended, "sync: the mirror differed from the server and was put right");
        }
        Ok(mended)
    }
}
