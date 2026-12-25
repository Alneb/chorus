//! Audio CDs: those the server copies by itself [G-483], and those in a computer's own drive [G-485].

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use chorus_domain::scope::{AdminScope, CurateScope, StreamScope};
use chorus_services::discs::{Copier, LookError, Piece, SaidOfSong, UploadError};
use chorus_wire::discs::{
    DiscContents, DiscCopyBegun, DiscCopyIn, DiscLooked, DiscSongDto, DiscSongHeard, DiscSongState, Discs,
};
use serde::Deserialize;

use crate::extract::{Json, Path, Query};
use crate::library::{store_err, track_dto};
use crate::media::Urls;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// The server's CD drives with the disc being copied, and the discs copied so far.
#[utoipa::path(get, path = "/api/admin/discs", tag = "admin", operation_id = "admin_discs",
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = Discs), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn discs(_: Authed<AdminScope>, State(state): State<Arc<ApiState>>) -> Result<Json<Discs>, ApiError> {
    Ok(Json(state.svc().discs().view(state.ports.discs.as_ref()).await.map_err(service_err)?))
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
    if !state.svc().discs().again(state.ports.discs.as_ref(), id).await.map_err(service_err)? {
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
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn look(
    auth: Authed<StreamScope>,
    State(state): State<Arc<ApiState>>,
    Json(contents): Json<DiscContents>,
) -> Result<Json<DiscLooked>, ApiError> {
    let metadata = state.ports.metadata.as_ref();
    let disc = state.svc().discs().look(metadata, &contents).await.map_err(|e| match e {
        LookError::NoDisc => ApiError::BadRequest("this is no audio CD"),
        LookError::Store(e) => store_err(&e),
    })?;
    let urls = Urls::for_principal(&auth.principal);
    let mut songs = Vec::with_capacity(disc.songs.len());
    for (number, track) in disc.songs {
        let row = state.svc().library().track(track).await.map_err(service_err)?;
        songs.extend(row.map(|row| DiscSongDto { number, track: track_dto(&state, &urls, &row) }));
    }
    Ok(Json(DiscLooked { disc_id: disc.disc_id, tell_url: disc.tell_url, copied: disc.copied, songs }))
}

fn copier(state: &ApiState) -> Result<&Copier, ApiError> {
    state.ports.discs.as_ref().ok_or_else(|| ApiError::Conflict("this server copies no audio CDs".into()))
}

fn upload_err(e: UploadError) -> ApiError {
    match e {
        UploadError::NoDisc => ApiError::BadRequest("this is no audio CD"),
        UploadError::Gone => ApiError::NotFound("copy"),
        UploadError::Piece(why) => ApiError::BadRequest(why),
        UploadError::Refused(why) => ApiError::Conflict(why),
    }
}

/// Copy the disc in a computer's own drive into the library: its app then sends the songs one by one. Begun once
/// more, the same disc begins anew.
#[utoipa::path(post, path = "/api/discs/copies", tag = "library", operation_id = "copy_disc",
    request_body = DiscCopyIn,
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = DiscCopyBegun), (status = 400, body = ErrorBody, description = "not an audio CD"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "it is in the library already, or can't be copied now")))]
pub async fn copy(
    _: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Json(of): Json<DiscCopyIn>,
) -> Result<Json<DiscCopyBegun>, ApiError> {
    let id = copier(&state)?.receive(&of.disc, of.drive.trim()).await.map_err(upload_err)?;
    Ok(Json(DiscCopyBegun { id }))
}

/// Where a piece belongs.
#[derive(Debug, Clone, Copy, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PieceOf {
    /// Its first sector, counted from five sectors before the song.
    from: u32,
    /// How many of its sectors couldn't be read, and are silent.
    #[serde(default)]
    errors: u32,
}

/// A piece of a song of a disc that is being copied: sectors as they are on the disc, from five before the song to
/// five after it, in order and at most 800 at once.
#[utoipa::path(post, path = "/api/discs/copies/{id}/songs/{number}", tag = "library", operation_id = "copy_disc_song",
    params(("id" = i64, Path), ("number" = u32, Path, description = "the song's number on the disc"), PieceOf),
    request_body(content = String, content_type = "application/octet-stream"),
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = DiscSongHeard), (status = 400, body = ErrorBody, description = "not the next piece"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "no such copy is going on: begin again"),
        (status = 409, body = ErrorBody, description = "the album can't be put into the library")))]
pub async fn copy_song(
    _: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Path((id, track)): Path<(i64, u32)>,
    Query(PieceOf { from, errors }): Query<PieceOf>,
    sound: Bytes,
) -> Result<Json<DiscSongHeard>, ApiError> {
    let piece = Piece { track, from, errors, sound: sound.into() };
    let (state, verified, finished) = match copier(&state)?.hear(id, piece).await.map_err(upload_err)? {
        SaidOfSong::More => (DiscSongState::More, false, false),
        SaidOfSong::Again => (DiscSongState::Again, false, false),
        SaidOfSong::Done { verified, finished } => (DiscSongState::Done, verified, finished),
    };
    Ok(Json(DiscSongHeard { state, verified, finished }))
}
