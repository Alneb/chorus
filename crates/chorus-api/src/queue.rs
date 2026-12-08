//! The play queue over REST: `GET /api/queue`, `POST /api/queue` (Chorus Connect).
//!
//! One queue per user (the owner's choice), stored and versioned by chorus-store. An edit names
//! the version it was made against (`expect`); if another device edited first, the answer is
//! **409** with the current queue, and the client re-applies its intent on top of it. Edits name
//! queue *entries*, not tracks, so a duplicate track is never removed by mistake.
//!
//! Live playback (who plays, position, remote control) is not here: it travels on the
//! `/api/events` socket (see `sync.rs` and `chorus_services::connect`).

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chorus_domain::queue::{Entry, EntryId, Queue, QueueOp, QueueVersion, Repeat};
use chorus_domain::scope::PlaylistsScope;
use chorus_store::{QueueRefusal, StoredQueue};
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::{ApiError, ApiState, Authed};

#[derive(Debug, Serialize)]
pub struct QueueDto {
    pub version: QueueVersion,
    pub entries: Vec<Entry>,
    pub current: Option<EntryId>,
    pub repeat: Repeat,
    /// Where the last player was in the current entry (saved on pause, handoff, disconnect).
    pub position_ms: u64,
}

impl QueueDto {
    fn new(queue: &Queue, position_ms: u64) -> Self {
        Self {
            version: queue.version(),
            entries: queue.entries().to_vec(),
            current: queue.current(),
            repeat: queue.repeat(),
            position_ms,
        }
    }
}

impl From<StoredQueue> for QueueDto {
    fn from(s: StoredQueue) -> Self {
        Self::new(&s.queue, s.position_ms)
    }
}

#[derive(Debug, Deserialize)]
pub struct Edit {
    /// The version the client last saw.
    pub expect: QueueVersion,
    pub op: QueueOp,
}

fn internal(e: &chorus_store::StoreError) -> ApiError {
    warn!(error = %e, "queue storage failed");
    ApiError::Internal
}

/// `GET /api/queue`
pub async fn get(auth: Authed<PlaylistsScope>, State(state): State<Arc<ApiState>>) -> Result<Json<QueueDto>, ApiError> {
    let stored = state.store.queue(auth.principal.user().id).await.map_err(|e| internal(&e))?;
    Ok(Json(stored.into()))
}

/// `POST /api/queue` with `{"expect": 3, "op": {"op": "append", "tracks": [12, 13]}}`.
/// 200 + the new queue; 409 + the current queue when stale; 422 when the op doesn't fit.
pub async fn edit(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Json(edit): Json<Edit>,
) -> Result<Response, ApiError> {
    let user = auth.principal.user().id;
    let mut tx = state.store.write().await.map_err(|e| internal(&e))?;
    let outcome = tx.edit_queue(user, edit.expect, edit.op).await.map_err(|e| internal(&e))?;
    let resp = match outcome {
        Ok(stored) => {
            tx.commit().await.map_err(|e| internal(&e))?;
            (StatusCode::OK, Json(QueueDto::from(stored))).into_response()
        }
        // Nothing was written; dropping `tx` rolls back the (empty) transaction.
        Err(QueueRefusal::Stale(current)) => {
            let position_ms = state.store.queue(user).await.map_err(|e| internal(&e))?.position_ms;
            let body = serde_json::json!({
                "error": "the queue changed since your version; re-apply on top of this one",
                "queue": QueueDto::new(&current, position_ms),
            });
            (StatusCode::CONFLICT, Json(body)).into_response()
        }
        Err(QueueRefusal::Invalid(e)) => {
            (StatusCode::UNPROCESSABLE_ENTITY, Json(serde_json::json!({ "error": e.to_string() }))).into_response()
        }
        Err(QueueRefusal::UnknownTracks(ids)) => {
            let body = serde_json::json!({ "error": "unknown track ids", "tracks": ids });
            (StatusCode::UNPROCESSABLE_ENTITY, Json(body)).into_response()
        }
    };
    Ok(resp)
}
