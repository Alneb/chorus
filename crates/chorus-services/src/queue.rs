//! The play queue (design/CONNECT.md): one versioned queue per user, shared by their devices.

use chorus_domain::entity::User;
use chorus_domain::id::Id;
use chorus_domain::queue::{QueueOp, QueueVersion};
use chorus_store::{PastQueue, QueueRefusal, StoredQueue};
use std::collections::HashSet;

use crate::error::Result;
use crate::recommend::Recommend;
use crate::services::{area, pass, pass_write};

/// Songs added when a queue reaches its last one, and how many are looked at to find new ones.
const MORE: usize = 25;
const LOOKED_AT: usize = 100;

area!(
    /// The shared play queue.
    Queue,
    queue
);

impl Queue<'_> {
    pass! {
        fn queue(user: Id<User>) -> StoredQueue;
        /// The queues the user left by starting another, the last one first.
        fn past_queues(user: Id<User>) -> Vec<PastQueue>;
        /// One of them, without the songs that are gone since.
        fn past_queue(user: Id<User>, id: i64) -> Option<PastQueue>;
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

    /// Whether something is to follow the queue's last song: always one played by itself (owner, 2026-12-24), a
    /// list for those who asked for it.
    pub(crate) async fn is_to_go_on(&self, user: Id<User>, queue: &chorus_domain::queue::Queue) -> Result<bool> {
        Ok(queue.at_the_end() && (queue.is_loose() || self.store.user_settings(user).await?.keep_playing))
    }

    /// Songs like the last one follow it, when it plays and [the queue is to go on](Self::is_to_go_on). Never
    /// one the queue has had. `None`: nothing was added (switched off, not at the end, nothing alike, or
    /// the queue changed meanwhile, whose own edit asks again).
    pub async fn go_on(&self, user: Id<User>) -> Result<Option<StoredQueue>> {
        let queue = self.store.queue(user).await?.queue;
        if !self.is_to_go_on(user, &queue).await? {
            return Ok(None);
        }
        let Some(last) = queue.current_track() else { return Ok(None) };
        let Some(last) = self.store.named(&[last.uuid()]).await?.remove(&last.uuid()) else { return Ok(None) };
        let had: HashSet<_> = queue.entries().into_iter().chain(queue.history()).map(|e| e.track).collect();
        let mix = Recommend { store: self.store }.mix_around(user, last, LOOKED_AT, None).await?;
        let more: Vec<_> = mix.tracks.iter().map(|t| t.uid).filter(|t| !had.contains(t)).take(MORE).collect();
        if more.is_empty() {
            return Ok(None);
        }
        Ok(self.edit(user, queue.version(), queue.follow_with(more)).await?.ok())
    }
}
