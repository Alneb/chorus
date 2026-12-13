//! The play queue (design/CONNECT.md): one versioned queue per user, shared by their devices.

use chorus_domain::entity::User;
use chorus_domain::id::Id;
use chorus_domain::queue::{QueueOp, QueueVersion};
use chorus_store::{QueueRefusal, StoredQueue};

use crate::error::Result;
use crate::services::{area, pass, pass_write};

area!(
    /// The shared play queue.
    Queue,
    queue
);

impl Queue<'_> {
    pass! {
        fn queue(user: Id<User>) -> StoredQueue;
    }

    pass_write! {
        /// Remember the player's position.
        fn set_queue_position(user: Id<User>, position_ms: u64) -> ();
    }

    /// Apply `op` if the queue is still at `expect`. Committed only when it applies; a refusal
    /// (stale version, an op that doesn't fit) writes nothing.
    pub async fn edit(
        &self,
        user: Id<User>,
        expect: QueueVersion,
        op: QueueOp,
    ) -> Result<std::result::Result<StoredQueue, QueueRefusal>> {
        let mut tx = self.store.write().await?;
        let outcome = tx.edit_queue(user, expect, op).await?;
        if outcome.is_ok() {
            tx.commit().await?;
        }
        Ok(outcome)
    }
}
