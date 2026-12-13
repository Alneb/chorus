//! The queue edits the server hasn't confirmed, kept across a restart (G-009): after every
//! change the actor publishes `(base, intents)`; one writer task saves the latest, so saves
//! never overtake each other. At start the actor restores them before taking commands.

use std::fmt::Debug;
use std::sync::Arc;

use chorus_domain::queue::{Queue, QueueOp};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tracing::warn;

use super::BoxFuture;

/// What is saved: the server queue the intents were made on, and the intents in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingQueue {
    pub base: Queue,
    pub ops: Vec<QueueOp>,
}

/// Where pending queue edits are kept (the mirror, in a client).
pub trait PendingStore: Send + Sync + Debug {
    fn load(&self) -> BoxFuture<'static, Option<PendingQueue>>;
    /// Keep `pending`; `None`: nothing is pending (forget what was kept).
    fn save(&self, pending: Option<PendingQueue>) -> BoxFuture<'static, ()>;
}

/// The writer's input: the latest pending edits (`None`: nothing pending).
pub(super) type Writer = watch::Sender<Option<PendingQueue>>;

/// Start the writer: it saves whatever the actor last published, in order.
pub(super) fn writer(store: Arc<dyn PendingStore>) -> Writer {
    let (tx, mut rx) = watch::channel(None);
    tokio::spawn(async move {
        while rx.changed().await.is_ok() {
            let latest = rx.borrow_and_update().clone();
            store.save(latest).await;
        }
    });
    tx
}

/// Restore what was kept, or `None` (nothing kept, or unreadable: logged).
pub(super) async fn restore(store: &dyn PendingStore) -> Option<PendingQueue> {
    let kept = store.load().await?;
    if let Err(e) = kept.base.clone().validate() {
        warn!(error = %e, "player: the kept queue edits are unreadable: dropped");
        return None;
    }
    Some(kept)
}
