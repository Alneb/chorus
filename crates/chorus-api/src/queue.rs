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

use crate::extract::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chorus_domain::queue::Queue;
use chorus_domain::scope::PlaylistsScope;
use chorus_store::{QueueRefusal, StoredQueue};
use tracing::warn;

use chorus_wire::queue::{Edit, QueueConflict, QueueDto, QueueRejected};

use crate::{ApiError, ApiState, Authed, ErrorBody};

fn queue_dto(queue: &Queue, position_ms: u64) -> QueueDto {
    QueueDto {
        version: queue.version(),
        entries: queue.entries().to_vec(),
        current: queue.current(),
        repeat: queue.repeat(),
        position_ms,
    }
}

fn stored_dto(s: &StoredQueue) -> QueueDto {
    queue_dto(&s.queue, s.position_ms)
}

fn internal(e: &chorus_store::StoreError) -> ApiError {
    warn!(error = %e, "queue storage failed");
    ApiError::Internal
}

/// The user's play queue (shared by all their devices).
#[utoipa::path(get, path = "/api/queue", tag = "connect",
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = QueueDto), (status = 403, body = ErrorBody)))]
pub async fn get(auth: Authed<PlaylistsScope>, State(state): State<Arc<ApiState>>) -> Result<Json<QueueDto>, ApiError> {
    let stored = state.store.queue(auth.principal.user().id).await.map_err(|e| internal(&e))?;
    Ok(Json(stored_dto(&stored)))
}

/// `POST /api/queue` with `{"expect": 3, "op": {"op": "append", "tracks": ["0190…", "0190…"]}}`.
/// 200 + the new queue; 409 + the current queue when stale; 422 when the op doesn't fit.
#[utoipa::path(post, path = "/api/queue", tag = "connect", request_body = Edit,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = QueueDto), (status = 409, body = QueueConflict), (status = 422, body = QueueRejected)))]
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
            (StatusCode::OK, Json(stored_dto(&stored))).into_response()
        }
        // Nothing was written; dropping `tx` rolls back the (empty) transaction.
        Err(QueueRefusal::Stale(current)) => {
            let position_ms = state.store.queue(user).await.map_err(|e| internal(&e))?.position_ms;
            let body = QueueConflict {
                error: "the queue changed since your version; re-apply on top of this one".to_owned(),
                queue: queue_dto(&current, position_ms),
            };
            (StatusCode::CONFLICT, Json(body)).into_response()
        }
        Err(QueueRefusal::Invalid(e)) => {
            let body = QueueRejected { error: e.to_string(), tracks: Vec::new() };
            (StatusCode::UNPROCESSABLE_ENTITY, Json(body)).into_response()
        }
        Err(QueueRefusal::UnknownTracks(ids)) => {
            let body = QueueRejected { error: "unknown track ids".to_owned(), tracks: ids };
            (StatusCode::UNPROCESSABLE_ENTITY, Json(body)).into_response()
        }
    };
    Ok(resp)
}
