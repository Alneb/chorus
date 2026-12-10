//! Copy pins (API-PER-USER.md, the format selector's pin): which copy of a recording plays for
//! the caller, over the default pick (lossless first) and their copy rules. A pin holds on every
//! edition, or on one edition (`edition`), where it beats the every-edition pin. Honoured by `/stream/{track}`, Subsonic
//! `stream`, and the caller's copy lists (`pinned`, `plays_by_default`). Scope `playlists`, like
//! the other personal marks; each change syncs as a `copy_pin` change of that recording.

use std::sync::Arc;

use crate::extract::{Json, Query};
use axum::extract::State;
use chorus_domain::entity::{Copy, Recording, Release};
use chorus_domain::id::{Id, RecordingUid, ReleaseUid, Uid};

use chorus_domain::scope::PlaylistsScope;
use chorus_store::{HasUid, Resolved};
use chorus_wire::catalog::CopyList;
use chorus_wire::per_user::{CopyPinDto, CopyPinIn};
use serde::Deserialize;
use utoipa::IntoParams;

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
    let recs = state.store.uids_of(&pins.iter().map(|p| p.recording).collect::<Vec<_>>()).await.map_err(store_err)?;
    let eds =
        state.store.uids_of(&pins.iter().filter_map(|p| p.edition).collect::<Vec<_>>()).await.map_err(store_err)?;
    let copies = state.store.uids_of(&pins.iter().map(|p| p.copy).collect::<Vec<_>>()).await.map_err(store_err)?;
    Ok(Json(
        pins.iter()
            .filter_map(|p| {
                Some(CopyPinDto {
                    recording: *recs.get(&p.recording)?,
                    edition: match p.edition {
                        Some(e) => Some(*eds.get(&e)?),
                        None => None,
                    },
                    copy: *copies.get(&p.copy)?,
                })
            })
            .collect(),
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
    let copy: Id<Copy> = live(&state, body.copy, "copy").await?;
    let edition = match body.edition {
        Some(e) => Some(live(&state, e, "edition").await?),
        None => None,
    };
    pin(&state, &auth, id, edition, Some(copy)).await
}

/// Which pin `DELETE /api/copy-pins/{recording}` takes off.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PinWhere {
    /// The edition's pin; without it, the every-edition pin.
    edition: Option<ReleaseUid>,
}

/// Take the caller's pin off a recording (the default pick plays again); answers its copy list.
#[utoipa::path(delete, path = "/api/copy-pins/{recording}", tag = "personal", operation_id = "clear_copy_pin",
    params(("recording" = RecordingUid, Path), PinWhere),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = CopyList), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn clear(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Recording>,
    Query(q): Query<PinWhere>,
) -> Result<Json<CopyList>, ApiError> {
    let edition = match q.edition {
        Some(e) => Some(live(&state, e, "edition").await?),
        None => None,
    };
    pin(&state, &auth, id, edition, None).await
}

/// The live row a uid names (following merges).
async fn live<T: HasUid>(state: &ApiState, uid: Uid<T>, what: &'static str) -> Result<Id<T>, ApiError> {
    match state.store.resolve_uid(uid).await.map_err(store_err)? {
        Resolved::Live(id) | Resolved::Moved { id, .. } => Ok(id),
        Resolved::Unknown => Err(ApiError::NotFound(what)),
    }
}

async fn pin(
    state: &ApiState,
    auth: &Authed<PlaylistsScope>,
    rec: Id<Recording>,
    edition: Option<Id<Release>>,
    copy: Option<Id<Copy>>,
) -> Result<Json<CopyList>, ApiError> {
    let user = auth.principal.user().id;
    write(state, async |tx| tx.set_copy_pin(user, rec, edition, copy).await).await?;
    Ok(Json(copy_list(state, &View::of(state, &auth.principal).await?, rec).await?))
}
