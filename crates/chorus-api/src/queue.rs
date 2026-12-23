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
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use chorus_domain::queue::{Queue, QueueOp};
use chorus_domain::scope::PlaylistsScope;
use chorus_services::discover::Ahead;
use chorus_services::model::{QueueRefusal, StoredQueue};

use chorus_wire::queue::{Edit, PastQueueDto, PastQueueSongs, QueueConflict, QueueDto, QueueRejected};

use crate::{ApiError, ApiState, ErrorBody, Open};

fn queue_dto(queue: &Queue, position_ms: u64) -> QueueDto {
    QueueDto {
        version: queue.version(),
        entries: queue.entries(),
        current: queue.current(),
        repeat: queue.repeat(),
        position_ms,
        state: Some(Box::new(queue.clone())),
    }
}

fn stored_dto(s: &StoredQueue) -> QueueDto {
    queue_dto(&s.queue, s.position_ms)
}

fn internal(e: &chorus_services::ServiceError) -> ApiError {
    crate::service_call::internal("queue storage failed")(e)
}

/// The user's play queue (shared by all their devices).
#[utoipa::path(get, path = "/api/queue", tag = "connect",
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = QueueDto), (status = 403, body = ErrorBody)))]
pub async fn get(auth: Open<PlaylistsScope>, State(state): State<Arc<ApiState>>) -> Result<Json<QueueDto>, ApiError> {
    let stored = state.svc().queue().queue(auth.principal.user().id).await.map_err(|e| internal(&e))?;
    Ok(Json(stored_dto(&stored)))
}

/// The last 20 queues that others took the place of, the last one first [G-477].
#[utoipa::path(get, path = "/api/queue/past", tag = "connect", operation_id = "past_queues",
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = Vec<PastQueueDto>), (status = 403, body = ErrorBody)))]
pub async fn past(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<PastQueueDto>>, ApiError> {
    let past = state.svc().queue().past_queues(auth.principal.user().id).await.map_err(|e| internal(&e))?;
    let dto = |q: chorus_services::model::PastQueue| {
        Some(PastQueueDto {
            id: q.id,
            left_at: q.left_at,
            current: *q.tracks.get(q.at)?,
            songs: u32::try_from(q.tracks.len()).unwrap_or(u32::MAX),
            source: q.source,
            name: q.name,
        })
    };
    Ok(Json(past.into_iter().filter_map(dto).collect()))
}

/// One of the queues left before, whole: started again from here, it goes on with the song it was at.
#[utoipa::path(get, path = "/api/queue/past/{id}", tag = "connect", operation_id = "past_queue",
    params(("id" = i64, Path, description = "The queue, as listed")),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = PastQueueSongs), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn past_songs(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<i64>,
) -> Result<Json<PastQueueSongs>, ApiError> {
    let queue = state.svc().queue().past_queue(auth.principal.user().id, id).await.map_err(|e| internal(&e))?;
    let queue = queue.ok_or(ApiError::NotFound("queue"))?;
    let start = u32::try_from(queue.at).unwrap_or(0);
    Ok(Json(PastQueueSongs { source: queue.source, tracks: queue.tracks, start }))
}

/// Resolve the streams about to play in the background, so they start at once [G-166]: the
/// playing entry always, the ones after it as guesses (shed while the extractor has no spare worker). YouTube's
/// not for an app that `looks_up` those by itself.
fn prepare_next(state: &Arc<ApiState>, user: chorus_domain::id::UserId, queue: &Queue, looks_up: bool) {
    let next = queue.upcoming(NEXT_RESOLVED);
    let state = state.clone();
    tokio::spawn(async move {
        let (playing, after) = next.split_at(next.len().min(1));
        for (tracks, ahead) in [(playing, Ahead::Playing), (after, Ahead::Guess)] {
            match state.svc().library().streams_of(tracks, user).await {
                Ok(mut streams) => {
                    streams.retain(|s| !(looks_up && s.video().is_some()));
                    state.discover.prepare(streams, ahead);
                }
                Err(e) => tracing::warn!(error = %e, "could not read what plays next"),
            }
        }
    });
}

/// Have the queue go on with similar songs if it is at its last one and the user wants that, in the
/// background; every device hears of it like of any other edit.
pub fn go_on(state: &Arc<ApiState>, user: chorus_domain::id::UserId) {
    let state = state.clone();
    tokio::spawn(async move {
        match state.svc().queue().go_on(user).await {
            Ok(Some(stored)) => {
                state.connect.edited(user, stored_dto(&stored), false);
                prepare_next(&state, user, &stored.queue, false);
            }
            Ok(None) => {}
            Err(e) => tracing::warn!(error = %e, "could not find songs for the queue to go on with"),
        }
    });
}

/// Empty the user's queue, on every device of theirs. An edit of their own at the same moment wins.
pub(crate) async fn empty(state: &ApiState, user: chorus_domain::id::UserId) -> Result<(), ApiError> {
    let queue = state.svc().queue().queue(user).await.map_err(|e| internal(&e))?.queue;
    if queue.entries().is_empty() {
        return Ok(());
    }
    let cleared = state.svc().queue().edit(user, queue.version(), QueueOp::Clear).await.map_err(|e| internal(&e))?;
    if let Ok(stored) = cleared {
        state.connect.edited(user, stored_dto(&stored), false);
    }
    Ok(())
}

/// The playing entry and the one after it (DISCOVERY.md §6): more would ask YouTube for songs that are often
/// skipped or taken out.
const NEXT_RESOLVED: usize = 2;

/// `POST /api/queue` with `{"expect": 3, "op": {"op": "append", "tracks": ["0190…", "0190…"]}}`.
/// 200 + the new queue; 409 + the current queue when stale; 422 when the op doesn't fit.
#[utoipa::path(post, path = "/api/queue", tag = "connect", request_body = Edit,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = QueueDto), (status = 409, body = QueueConflict), (status = 422, body = QueueRejected)))]
pub async fn edit(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Json(edit): Json<Edit>,
) -> Result<Response, ApiError> {
    let user = auth.principal.user().id;
    let outcome = state.svc().queue().edit(user, edit.expect, edit.op).await.map_err(|e| internal(&e))?;
    let resp = match outcome {
        Ok(stored) => {
            prepare_next(&state, user, &stored.queue, crate::discover::looks_up(&headers));
            if stored.queue.at_the_end() {
                go_on(&state, user);
            }
            let queue = stored_dto(&stored);
            state.connect.edited(user, queue.clone(), edit.play);
            (StatusCode::OK, Json(queue)).into_response()
        }
        // Nothing was written (the service commits only an edit that applies).
        Err(QueueRefusal::Stale(current)) => {
            let position_ms = state.svc().queue().queue(user).await.map_err(|e| internal(&e))?.position_ms;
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
