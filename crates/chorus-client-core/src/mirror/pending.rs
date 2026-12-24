//! The queue edits the server hasn't confirmed, kept across a restart (G-009): one row of
//! `queue_pending` (migration 0007), written by the player's writer task.

use crate::player::{BoxFuture, PendingQueue, PendingStore};
use crate::taste::Known;

use super::{Mirror, MirrorError, Result};

impl Mirror {
    /// The queue edits kept for the server (G-009), as the player saved them.
    pub async fn pending_queue(&self) -> Result<Option<PendingQueue>> {
        let body: Option<String> =
            sqlx::query_scalar("SELECT body FROM queue_pending WHERE id = 1").fetch_optional(&self.pool).await?;
        let Some(body) = body else { return Ok(None) };
        let corrupt = |e: serde_json::Error| MirrorError::Corrupt(format!("queue_pending: {e}"));
        let mut kept: PendingQueue = serde_json::from_str(&body).map_err(corrupt)?;
        let known: Option<String> =
            sqlx::query_scalar("SELECT body FROM queue_known WHERE id = 1").fetch_optional(&self.pool).await?;
        if let Some(known) = known {
            kept.known = serde_json::from_str::<Known>(&known).map_err(corrupt)?.into();
        }
        Ok(Some(kept))
    }

    /// Keep the pending queue edits; `None` forgets them (nothing is pending). `known`: what they know of the songs
    /// is another than was kept last, too.
    pub async fn set_pending_queue(&self, pending: Option<&PendingQueue>, known: bool) -> Result<()> {
        if let Some(p) = pending.filter(|_| known) {
            let body =
                serde_json::to_string(&*p.known).map_err(|e| MirrorError::Corrupt(format!("queue_known: {e}")))?;
            sqlx::query("INSERT OR REPLACE INTO queue_known (id, body) VALUES (1, ?)")
                .bind(body)
                .execute(&*self.writing().await)
                .await?;
        }
        match pending {
            None => {
                sqlx::query("DELETE FROM queue_pending").execute(&*self.writing().await).await?;
                sqlx::query("DELETE FROM queue_known").execute(&*self.writing().await).await?;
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

    fn save(&self, pending: Option<PendingQueue>, known: bool) -> BoxFuture<'static, ()> {
        let m = self.clone();
        Box::pin(async move {
            if let Err(e) = m.set_pending_queue(pending.as_ref(), known).await {
                tracing::warn!(error = %e, "mirror: the queue edits couldn't be kept");
            }
        })
    }
}
