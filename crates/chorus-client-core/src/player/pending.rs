//! The queue edits the server hasn't confirmed, kept across a restart (G-009): after every
//! change the actor publishes `(base, intents)`; one writer task saves the latest, so saves
//! never overtake each other. At start the actor restores them before taking commands.

use std::fmt::Debug;
use std::sync::Arc;

use chorus_domain::queue::{Queue, QueueOp};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tracing::{info, warn};

use super::{Actor, BoxFuture};
use crate::queue_sync::QueueSync;
use crate::taste::Known;

/// What is saved: the server queue the intents were made on, and the intents in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingQueue {
    pub base: Queue,
    pub ops: Vec<QueueOp>,
    /// What the intents know of the songs they shuffle. Kept apart: it is long and seldom changes.
    #[serde(skip)]
    pub known: Arc<Known>,
}

/// Where pending queue edits are kept (the mirror, in a client).
pub trait PendingStore: Send + Sync + Debug {
    fn load(&self) -> BoxFuture<'static, Option<PendingQueue>>;
    /// Keep `pending`; `None`: nothing is pending (forget what was kept). `known`: its [`PendingQueue::known`] is
    /// another than the last one saved.
    fn save(&self, pending: Option<PendingQueue>, known: bool) -> BoxFuture<'static, ()>;
}

/// The writer's input: the latest pending edits (`None`: nothing pending).
pub(super) type Writer = watch::Sender<Option<PendingQueue>>;

/// Start the writer: it saves whatever the actor last published, in order.
pub(super) fn writer(store: Arc<dyn PendingStore>) -> Writer {
    let (tx, mut rx) = watch::channel(None);
    tokio::spawn(async move {
        let mut saved: Option<Arc<Known>> = None;
        while rx.changed().await.is_ok() {
            let latest: Option<PendingQueue> = rx.borrow_and_update().clone();
            let known = latest.as_ref().map(|p| p.known.clone());
            let other = !matches!((&known, &saved), (Some(k), Some(s)) if Arc::ptr_eq(k, s));
            saved = known;
            store.save(latest, other).await;
        }
    });
    tx
}

/// Restore what was kept, or `None` (nothing kept, or unreadable: logged).
async fn restore(store: &dyn PendingStore) -> Option<PendingQueue> {
    let kept = store.load().await?;
    if let Err(e) = kept.base.clone().validate() {
        warn!(error = %e, "player: the kept queue edits are unreadable: dropped");
        return None;
    }
    Some(kept)
}

impl Actor {
    /// Edits kept from before a restart become pending again (and are sent).
    pub(super) async fn restore_kept(&mut self) {
        let Some((store, _)) = &self.kept else { return };
        let Some(kept) = restore(store.as_ref()).await else { return };
        let (qs, dropped) = QueueSync::restore(kept.base, kept.ops, kept.known);
        if let Some((op, e)) = dropped.first() {
            warn!(?op, error = %e, dropped = dropped.len(), "player: kept queue edits no longer fit");
        }
        info!(pending = qs.pending(), "player: queue edits kept from the last run");
        self.qs = qs;
        self.kept_revision = self.qs.revision();
        self.queue = Arc::new(self.qs.local().clone());
        self.pump();
        self.publish();
    }

    /// Hand the pending edits to the writer when they changed since the last time.
    pub(super) fn keep_pending(&mut self) {
        let Some((_, writer)) = &self.kept else { return };
        if self.qs.revision() == self.kept_revision {
            return;
        }
        self.kept_revision = self.qs.revision();
        let (base, ops, known) = self.qs.kept();
        let known = known.clone();
        let pending = (!ops.is_empty()).then(|| PendingQueue { base: base.clone(), ops, known });
        writer.send_replace(pending);
    }
}
