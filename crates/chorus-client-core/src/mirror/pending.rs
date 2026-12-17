//! The queue edits the server hasn't confirmed, kept across a restart (G-009): one row of
//! `queue_pending` (migration 0007), written by the player's writer task.

use crate::player::{BoxFuture, PendingQueue, PendingStore};

use super::{Mirror, MirrorError, Result};

impl Mirror {
    /// The queue edits kept for the server (G-009), as the player saved them.
    pub async fn pending_queue(&self) -> Result<Option<PendingQueue>> {
        let body: Option<String> =
            sqlx::query_scalar("SELECT body FROM queue_pending WHERE id = 1").fetch_optional(&self.pool).await?;
        body.map(|b| serde_json::from_str(&b).map_err(|e| MirrorError::Corrupt(format!("queue_pending: {e}"))))
            .transpose()
    }

    /// Keep the pending queue edits; `None` forgets them (nothing is pending).
    pub async fn set_pending_queue(&self, pending: Option<&PendingQueue>) -> Result<()> {
        match pending {
            None => {
                sqlx::query("DELETE FROM queue_pending").execute(&*self.writing().await).await?;
            }
            Some(p) => {
                let body = serde_json::to_string(p).map_err(|e| MirrorError::Corrupt(format!("queue_pending: {e}")))?;
                let now = crate::clock::Clock::wall(&crate::clock::SystemClock::new()).0;
                sqlx::query(
                    "INSERT INTO queue_pending (id, body, saved_at) VALUES (1, ?1, ?2)
                     ON CONFLICT (id) DO UPDATE SET body = ?1, saved_at = ?2",
                )
                .bind(body)
                .bind(now)
                .execute(&*self.writing().await)
                .await?;
            }
        }
        Ok(())
    }
}

impl PendingStore for Mirror {
    fn load(&self) -> BoxFuture<'static, Option<PendingQueue>> {
        let m = self.clone();
        Box::pin(async move {
            m.pending_queue().await.unwrap_or_else(|e| {
                tracing::warn!(error = %e, "mirror: the kept queue edits can't be read");
                None
            })
        })
    }

    fn save(&self, pending: Option<PendingQueue>) -> BoxFuture<'static, ()> {
        let m = self.clone();
        Box::pin(async move {
            if let Err(e) = m.set_pending_queue(pending.as_ref()).await {
                tracing::warn!(error = %e, "mirror: the queue edits couldn't be kept");
            }
        })
    }
}
