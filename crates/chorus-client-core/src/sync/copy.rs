//! Copying everything: the first sync, one after the server's log can't be followed any more, and one that was
//! interrupted.

use futures_util::future;
use tracing::info;

use super::fetch::retrying;
use super::sums::COPY_OVER;
use super::{AT_ONCE, Place, Plan, SnapshotKind, SnapshotProgress, SyncEngine, SyncError};
use crate::api::{Api, Failure};
use crate::mirror::{Doc, DocKey};
use crate::writes::Mark;

/// The person's own data, as the server has it.
#[derive(Debug, Default)]
pub(super) struct Own {
    pub docs: Vec<Doc>,
    /// What the server failed at.
    pub failed: Vec<DocKey>,
}

impl SyncEngine {
    /// Mirror everything from scratch. `start` is the cursor the log continues from afterwards
    /// (`None`: resume the snapshot already in progress). Returns that cursor.
    ///
    /// Keyset walks over the bulk snapshot routes (each page in its own transaction): a row
    /// deleted on the server mid-copy can't make a page skip another, as offsets would. Rows
    /// created or changed mid-copy are in the change log after `start`, which the caller pulls
    /// next. Resumable: a resumed snapshot walks again in the same generation (idempotent
    /// upserts), and the sweep at the end only removes documents it didn't see.
    pub(super) async fn snapshot(&self, start: Option<Place>) -> Result<Place, SyncError> {
        self.progress.send_replace(Some(SnapshotProgress::default()));
        let done = self.copy_everything(start).await;
        self.progress.send_replace(None);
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
        // The person's own first: it is small, and what they marked and made shows while the library still comes. "Show
        // hidden" switched after this is a change the log tells of, which starts before it: so a copy resumed keeps
        // the setting it began with.
        if !self.mirror.has_own_copied().await? {
            self.copy_own().await?;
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

        self.ask_for_the_rest().await?;
        self.follow_unlisted().await?;
        let mut tx = self.mirror.write().await?;
        let from = tx.finish_snapshot().await?;
        tx.set_checked_at(crate::writes::now().0).await?;
        tx.doubt(&[DocKey::Likes]).await?;
        tx.commit().await?;
        let counts = self.mirror.counts().await?;
        info!(from, ?counts, "sync: snapshot done");
        let state = self.mirror.state().await?;
        Ok(Place { cursor: from, mark: state.mark, shape: state.shape, shapes: state.shapes })
    }

    /// What is here and not in the copy may have been merged into something else, which only the log said, and nobody
    /// reads that part of it any more: asked for by its old id, the server leads on. Forgotten instead, a song kept
    /// under that id would be lost. A whole library that went (the person has another now) is only forgotten.
    async fn ask_for_the_rest(&self) -> Result<(), SyncError> {
        let docs = self.mirror.not_copied(COPY_OVER + 1).await?;
        if docs.is_empty() || docs.len() > COPY_OVER {
            return Ok(());
        }
        let batch = self.refetch(&Plan { docs, ..Plan::default() }).await?;
        self.write_batch(&batch).await?.commit().await?;
        Ok(())
    }

    /// What was here and isn't listed any more may have been merged into another: only asking for it tells, and what is
    /// known by the old id (a page that is open, music kept here) must lead on. Not for a whole other library.
    async fn follow_unlisted(&self) -> Result<(), SyncError> {
        let left = self.mirror.unlisted().await?;
        if left.is_empty() || left.len() > COPY_OVER {
            return Ok(());
        }
        info!(unlisted = left.len(), "sync: asking where they went");
        let found = self.fetch_all(left).await?;
        let mut tx = self.mirror.write().await?;
        for (key, doc) in found.got {
            if let Some(into) = doc.map(|d| d.key()).filter(|into| *into != key) {
                tx.moved(key, into).await?;
            }
        }
        tx.doubt(&found.failed).await?;
        tx.commit().await?;
        Ok(())
    }

    /// The person's own data of this moment, instead of all of it that is here.
    async fn copy_own(&self) -> Result<(), SyncError> {
        let asked = self.mirror.sent().mark();
        let own = self.fetch_own().await?;
        let mut tx = self.mirror.write().await?;
        tx.settle_own(&own.docs, &asked).await?;
        tx.doubt(&own.failed).await?;
        tx.commit().await?;
        Ok(())
    }

    /// The person's own data. It is small: whole lists, and each playlist's page.
    pub(super) async fn fetch_own(&self) -> Result<Own, Failure> {
        let lists = self.fetch_all(vec![DocKey::Playlists]).await?;
        let mut keys = vec![
            DocKey::Likes,
            DocKey::Stars,
            DocKey::Ratings,
            DocKey::Exclusions,
            DocKey::Queue,
            DocKey::Settings,
            DocKey::CopyRules,
        ];
        for (_, doc) in &lists.got {
            if let Some(Doc::Playlists(l)) = doc {
                keys.extend(l.playlists.iter().map(|p| DocKey::Playlist(p.id)));
            }
        }
        let rest = self.fetch_all(keys).await?;
        let docs = lists.got.into_iter().chain(rest.got).filter_map(|(_, doc)| doc).collect();
        Ok(Own { docs, failed: lists.failed.into_iter().chain(rest.failed).collect() })
    }

    /// Copy one snapshot kind through its bulk route; one closed to this account holds nothing.
    pub(super) async fn copy_kind(&self, kind: SnapshotKind, api: &Api, n: u32) -> Result<(), SyncError> {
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
        let asked = self.mirror.sent().mark();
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
                    let (w, f) = future::join(self.write_page(kind, &current, &asked), page(after)).await;
                    (w, Some(f))
                }
                None => (self.write_page(kind, &current, &asked).await, None),
            };
            written?;
            match fetched {
                Some(next) => current = next?,
                None => return Ok(()),
            }
        }
    }

    /// One snapshot page into the mirror, [`AT_ONCE`] documents in a transaction; the progress counts it.
    async fn write_page(&self, kind: SnapshotKind, page: &Paged, asked: &Mark) -> Result<(), SyncError> {
        for some in page.items.chunks(AT_ONCE) {
            let mut tx = self.mirror.write().await?;
            tx.settle(some, &[], &[], asked).await?;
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
