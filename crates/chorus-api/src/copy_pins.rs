//! Copy pins (API-PER-USER.md, the format selector's pin): which copy of a recording plays for
//! the caller, over the default pick (lossless first). Honoured by `/stream/{track}`, Subsonic
//! `stream`, and the caller's copy lists (`pinned`, `plays_by_default`). Scope `playlists`, like
//! the other personal marks; each change syncs as a `copy_pin` change of that recording.

use std::sync::Arc;

use crate::extract::Json;
use axum::extract::State;
use chorus_domain::entity::{Copy, Recording};
use chorus_domain::id::{Id, RecordingUid};
use chorus_domain::scope::PlaylistsScope;
use chorus_store::Resolved;
use chorus_wire::catalog::CopyList;
use chorus_wire::per_user::{CopyPinDto, CopyPinIn};

use crate::catalog::{View, copy_list};
use crate::found::Found;
use crate::store_call::{store_err, write};
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// The caller's copy pins, oldest first.
#[utoipa::path(get, path = "/api/copy-pins", tag = "personal", operation_id = "copy_pins",
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = [CopyPinDto]), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn list(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<CopyPinDto>>, ApiError> {
    let pins = state.store.copy_pins(auth.principal.user().id).await.map_err(store_err)?;
    let recs = state.store.uids_of(&pins.iter().map(|(r, _)| *r).collect::<Vec<_>>()).await.map_err(store_err)?;
    let copies = state.store.uids_of(&pins.iter().map(|(_, c)| *c).collect::<Vec<_>>()).await.map_err(store_err)?;
    Ok(Json(
        pins.iter().filter_map(|(r, c)| Some(CopyPinDto { recording: *recs.get(r)?, copy: *copies.get(c)? })).collect(),
    ))
}

/// Pin which copy of a recording plays for the caller; answers the recording's copy list.
#[utoipa::path(put, path = "/api/copy-pins/{recording}", tag = "personal", operation_id = "set_copy_pin",
    params(("recording" = RecordingUid, Path)), request_body = CopyPinIn,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = CopyList), (status = 400, body = ErrorBody, description = "not one of the recording's copies"),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn set(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Recording>,
    Json(body): Json<CopyPinIn>,
) -> Result<Json<CopyList>, ApiError> {
    let copy: Id<Copy> = match state.store.resolve_uid(body.copy).await.map_err(store_err)? {
        Resolved::Live(c) | Resolved::Moved { id: c, .. } => c,
        Resolved::Unknown => return Err(ApiError::NotFound("copy")),
    };
    pin(&state, &auth, id, Some(copy)).await
}

/// Take the caller's pin off a recording (the default pick plays again); answers its copy list.
#[utoipa::path(delete, path = "/api/copy-pins/{recording}", tag = "personal", operation_id = "clear_copy_pin",
    params(("recording" = RecordingUid, Path)),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = CopyList), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn clear(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Recording>,
) -> Result<Json<CopyList>, ApiError> {
    pin(&state, &auth, id, None).await
}

async fn pin(
    state: &ApiState,
    auth: &Authed<PlaylistsScope>,
    rec: Id<Recording>,
    copy: Option<Id<Copy>>,
) -> Result<Json<CopyList>, ApiError> {
    let user = auth.principal.user().id;
    write(state, async |tx| tx.set_copy_pin(user, rec, copy).await).await?;
    Ok(Json(copy_list(state, &View::of(state, &auth.principal).await?, rec).await?))
}
