//! The queue all of a user's devices share (CONNECT.md), the queues left before, and what was played from them.

use chorus_domain::queue::{QueueOp, QueueVersion};
use chorus_wire::plays::{PlayEventIn, PlayEventsIn, PlayEventsOut};
use chorus_wire::queue::{Edit, PastQueueDto, PastQueueSongs, QueueConflict, QueueDto};
use reqwest::{Method, StatusCode};
use thiserror::Error;

use super::{Api, Failure, decode};

/// A queue edit that didn't land.
#[derive(Debug, Error)]
pub enum QueueEditError {
    /// Someone edited first: this is the server's queue now.
    #[error("the queue changed on the server (now version {})", .0.version.0)]
    Conflict(QueueDto),
    #[error(transparent)]
    Failed(#[from] Failure),
}

impl Api {
    pub async fn queue(&self) -> Result<QueueDto, Failure> {
        self.get("api/queue").await
    }

    /// Edit the server's queue. A stale `expect` is a [`QueueEditError::Conflict`] carrying the
    /// server's queue, to re-apply the intent on (CONNECT.md).
    pub async fn edit_queue(&self, expect: QueueVersion, op: &QueueOp) -> Result<QueueDto, QueueEditError> {
        self.send_edit(&Edit { expect, op: op.clone(), play: false }).await
    }

    /// [`Self::edit_queue`], which may also have the device that plays play what was picked.
    pub async fn send_edit(&self, edit: &Edit) -> Result<QueueDto, QueueEditError> {
        let req = self.asking(Method::POST, self.at("api/queue")?).json(edit);
        let (status, headers, bytes) = self.request(req).await?;
        if status == StatusCode::CONFLICT {
            let c: QueueConflict = decode("api/queue (409)", &bytes)?;
            return Err(QueueEditError::Conflict(c.queue));
        }
        if !status.is_success() {
            return Err(Failure::refused(status, &headers, &bytes).into());
        }
        Ok(decode("api/queue", &bytes)?)
    }

    /// The queues left before, the last one first.
    pub async fn past_queues(&self) -> Result<Vec<PastQueueDto>, Failure> {
        self.get("api/queue/past").await
    }

    /// One of them, to be started again.
    pub async fn past_queue(&self, id: i64) -> Result<PastQueueSongs, Failure> {
        self.get(&format!("api/queue/past/{id}")).await
    }

    /// `POST /api/plays`: raw play events; the server counts the listens.
    pub async fn post_plays(&self, events: &[PlayEventIn]) -> Result<PlayEventsOut, Failure> {
        let body = PlayEventsIn { sent_at: Some(crate::writes::now()), events: events.to_vec() };
        self.send(Method::POST, "api/plays", Some(&body)).await
    }
}
