//! Audio CDs: those the server copies by itself [G-483], and those in a computer's own drive [G-485].

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::scope::{AdminScope, StreamScope};
use chorus_services::discs;
use chorus_wire::discs::{DiscContents, DiscLooked, DiscSongDto, Discs};

use crate::extract::{Json, Path};
use crate::library::track_dto;
use crate::media::Urls;
use crate::metadata::metadata_err;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// The server's CD drives with the disc being copied, and the discs copied so far.
#[utoipa::path(get, path = "/api/admin/discs", tag = "admin", operation_id = "admin_discs",
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = Discs), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn discs(_: Authed<AdminScope>, State(state): State<Arc<ApiState>>) -> Result<Json<Discs>, ApiError> {
    Ok(Json(discs::view(&state.store, state.ports.discs.as_ref()).await.map_err(service_err)?))
}

/// Copy a disc once more, into the same files: at once when it is in a drive, else when it is next put in.
#[utoipa::path(post, path = "/api/admin/discs/{id}/again", tag = "admin", operation_id = "admin_copy_disc_again",
    params(("id" = i64, Path)),
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = Discs), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "no such disc, or it is being copied now")))]
pub async fn copy_disc_again(
    auth: Authed<AdminScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<i64>,
) -> Result<Json<Discs>, ApiError> {
    if !discs::again(&state.store, state.ports.discs.as_ref(), id).await.map_err(service_err)? {
        return Err(ApiError::NotFound("disc"));
    }
    discs(auth, State(state)).await
}

/// Which album the disc in a computer's own drive is. Its songs become tracks, so that they queue and count as plays
/// like any song; only that computer can play them, and they stay out of the library's lists.
#[utoipa::path(post, path = "/api/discs/look", tag = "library", operation_id = "look_at_disc",
    request_body = DiscContents,
    security(("device_key" = ["stream"]), ("session" = [])),
    responses((status = 200, body = DiscLooked), (status = 400, body = ErrorBody, description = "not an audio CD"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 502, body = ErrorBody, description = "MusicBrainz doesn't answer now")))]
pub async fn look(
    auth: Authed<StreamScope>,
    State(state): State<Arc<ApiState>>,
    Json(contents): Json<DiscContents>,
) -> Result<Json<DiscLooked>, ApiError> {
    let metadata = state.ports.metadata.as_ref();
    let disc = discs::look(&state.store, metadata, &contents).await.map_err(|e| match e {
        discs::LookError::NoDisc => ApiError::BadRequest("this is no audio CD"),
        discs::LookError::Metadata(e) => metadata_err(e),
    })?;
    let urls = Urls::for_principal(&auth.principal);
    let mut songs = Vec::with_capacity(disc.songs.len());
    for (number, track) in disc.songs {
        let row = state.svc().library().track(track).await.map_err(service_err)?;
        songs.extend(row.map(|row| DiscSongDto { number, track: track_dto(&state, &urls, &row) }));
    }
    Ok(Json(DiscLooked { disc_id: disc.disc_id, tell_url: disc.tell_url, songs }))
}
