//! Likes and listen deletes over the native API (docs/design/SCROBBLES.md §Likes, §Deletes).
//!
//! * `GET /api/likes`: the user's likes, newest first, library recordings and tracks heard
//!   elsewhere (with their text) alike.
//! * `PUT /api/likes/{recording}` (`{"feeling": "love" | "hate"}`) and `DELETE` (no feeling):
//!   stored, synced (`Change::Like`) and mirrored to the user's ListenBrainz and Last.fm.
//! * `DELETE /api/listens/{id}`: gone here at once; the answer says which services are asked to
//!   delete it too (ListenBrainz, if it had it) and which keep it (Last.fm has no delete API).

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use chorus_domain::id::{ListenId, RecordingId};
use chorus_domain::like::{Feeling, LikeTarget};
use chorus_domain::outbox::Sink;
use chorus_domain::scope::{PlaylistsScope, ScrobbleScope};
use chorus_domain::time::UnixMs;
use chorus_services::scrobble::ScrobbleError;
use chorus_services::scrobble::likes::LikeResult;
use serde::{Deserialize, Serialize};
use tracing::warn;
use utoipa::{IntoParams, ToSchema};

use crate::{ApiError, ApiState, Authed, ErrorBody};

fn internal(e: &ScrobbleError) -> ApiError {
    warn!(error = %e, "likes/deletes failed");
    ApiError::Internal
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct LikesQuery {
    /// At most this many (default 500, at most 10,000).
    pub limit: Option<u32>,
}

/// One like as clients see it.
#[derive(Debug, Serialize, ToSchema)]
pub struct LikeDto {
    pub feeling: Feeling,
    /// The library recording, when chorus has the track.
    pub recording: Option<RecordingId>,
    /// What the like was made with (always there unless it came as a bare MBID).
    pub artist: Option<String>,
    pub title: Option<String>,
    pub release: Option<String>,
    pub recording_mbid: Option<String>,
    pub updated_at: UnixMs,
}

/// The user's likes, newest first.
#[utoipa::path(get, path = "/api/likes", tag = "likes", params(LikesQuery),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = [LikeDto]), (status = 403, body = ErrorBody)))]
pub async fn list(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<LikesQuery>,
) -> Result<Json<Vec<LikeDto>>, ApiError> {
    let limit = q.limit.unwrap_or(500).min(10_000);
    let rows = state.store.likes(auth.principal.user().id, limit).await.map_err(|e| {
        warn!(error = %e, "reading likes failed");
        ApiError::Internal
    })?;
    Ok(Json(
        rows.into_iter()
            .map(|l| LikeDto {
                feeling: l.feeling,
                recording: l.recording,
                artist: l.artist,
                title: l.title,
                release: l.release,
                recording_mbid: l.recording_mbid.map(|m| m.to_string()),
                updated_at: l.updated_at,
            })
            .collect(),
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LikeIn {
    pub feeling: Feeling,
}

/// What setting a like did.
#[derive(Debug, Serialize, ToSchema)]
pub struct LikeOut {
    pub recording: RecordingId,
    pub before: Option<Feeling>,
    /// The feeling now (`null`: none).
    pub feeling: Option<Feeling>,
    /// False when it was already so: nothing was synced or sent to the services.
    pub changed: bool,
}

fn like_out(recording: RecordingId, r: LikeResult) -> LikeOut {
    LikeOut { recording, before: r.before, feeling: r.after, changed: r.changed }
}

async fn set(
    state: &ApiState,
    auth: &Authed<PlaylistsScope>,
    recording: RecordingId,
    f: Option<Feeling>,
) -> Result<LikeOut, ApiError> {
    match state.scrobbles.set_like(auth.principal.user().id, LikeTarget::Recording(recording), f).await {
        Ok(r) => Ok(like_out(recording, r)),
        Err(ScrobbleError::UnknownRecording(_)) => Err(ApiError::NotFound("recording")),
        Err(e) => Err(internal(&e)),
    }
}

/// Love or hate a library recording.
#[utoipa::path(put, path = "/api/likes/{recording}", tag = "likes", request_body = LikeIn,
    params(("recording" = RecordingId, Path)),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = LikeOut), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn put(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Path(recording): Path<RecordingId>,
    Json(body): Json<LikeIn>,
) -> Result<Json<LikeOut>, ApiError> {
    set(&state, &auth, recording, Some(body.feeling)).await.map(Json)
}

/// Clear the feeling about a library recording.
#[utoipa::path(delete, path = "/api/likes/{recording}", tag = "likes",
    params(("recording" = RecordingId, Path)),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = LikeOut), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn delete(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Path(recording): Path<RecordingId>,
) -> Result<Json<LikeOut>, ApiError> {
    set(&state, &auth, recording, None).await.map(Json)
}

/// What deleting a listen did.
#[derive(Debug, Serialize, ToSchema)]
pub struct ListenDeleted {
    pub id: ListenId,
    /// Services asked to delete it too (in the background, retried like any delivery).
    pub deleting_at: Vec<Sink>,
    /// Services that had it and can't delete it (Last.fm): the listen stays there.
    pub kept_at: Vec<Sink>,
}

/// Delete one of the user's listens.
#[utoipa::path(delete, path = "/api/listens/{id}", tag = "scrobbles",
    params(("id" = ListenId, Path)),
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = ListenDeleted), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn delete_listen(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<ListenId>,
) -> Result<Json<ListenDeleted>, ApiError> {
    match state.scrobbles.delete_listen(auth.principal.user().id, id).await {
        Ok(Some(d)) => Ok(Json(ListenDeleted { id, deleting_at: d.deleting_at, kept_at: d.kept_at })),
        Ok(None) => Err(ApiError::NotFound("listen")),
        Err(e) => Err(internal(&e)),
    }
}
