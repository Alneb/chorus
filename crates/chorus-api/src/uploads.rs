//! Music sent from somebody's own computer or phone into their library, in pieces.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use chorus_services::uploads::{Reached, Sent, State as At, UploadError};
use chorus_wire::uploads::{NewUpload, PIECE, UploadDto, UploadState};
use serde::Deserialize;

use crate::extract::{Json, Path, Query};
use crate::service_call::service_err;
use crate::{Adder, ApiError, ApiState, ErrorBody};

fn upload_err(e: UploadError) -> ApiError {
    match e {
        UploadError::Gone => ApiError::NotFound("upload"),
        UploadError::Piece(why) => ApiError::BadRequest(why),
        UploadError::Refused(why) => ApiError::Conflict(why),
        UploadError::Store(e) => service_err(e.into()),
    }
}

const fn dto(r: Reached) -> UploadDto {
    let state = match r.state {
        At::Sending => UploadState::Sending,
        At::Added => UploadState::Added,
        At::Here => UploadState::Here,
    };
    UploadDto { id: r.id, at: r.at, state }
}

/// Begin to send a file into the caller's library; its bytes follow in pieces. Songs first, then what belongs to them.
#[utoipa::path(post, path = "/api/uploads", tag = "library", operation_id = "begin_upload",
    request_body = NewUpload,
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = UploadDto), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "no such upload to put it beside"),
        (status = 409, body = ErrorBody, description = "chorus can't use such a file, or has no room for it now")))]
pub async fn begin(
    Adder(who): Adder,
    State(state): State<Arc<ApiState>>,
    Json(new): Json<NewUpload>,
) -> Result<Json<UploadDto>, ApiError> {
    let sent = Sent { name: new.name, size: new.size, beside: new.beside };
    Ok(Json(dto(state.uploads.begin(who.user().id, &sent).await.map_err(upload_err)?)))
}

/// Where a piece belongs.
#[derive(Debug, Clone, Copy, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PieceFrom {
    /// Its first byte in the file.
    from: u64,
}

/// A piece of an upload: at most a MiB, in order. The last one puts the file into the library, so its answer takes a
/// little longer.
#[utoipa::path(post, path = "/api/uploads/{id}", tag = "library", operation_id = "send_upload",
    params(("id" = i64, Path), PieceFrom),
    request_body(content = String, content_type = "application/octet-stream"),
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = UploadDto), (status = 400, body = ErrorBody, description = "not the next piece"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "no such upload is going on: begin again"),
        (status = 409, body = ErrorBody, description = "it is here whole and can't be put into the library")))]
pub async fn send(
    Adder(who): Adder,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<i64>,
    Query(PieceFrom { from }): Query<PieceFrom>,
    bytes: Bytes,
) -> Result<Json<UploadDto>, ApiError> {
    if bytes.len() > PIECE {
        return Err(ApiError::BadRequest("a piece is at most a MiB"));
    }
    Ok(Json(dto(state.uploads.take(who.user().id, id, from, bytes.into()).await.map_err(upload_err)?)))
}

/// Give an upload up. What is in the library already stays there.
#[utoipa::path(delete, path = "/api/uploads/{id}", tag = "library", operation_id = "give_up_upload",
    params(("id" = i64, Path)),
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 204), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "no such upload is going on")))]
pub async fn give_up(
    Adder(who): Adder,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    state.uploads.give_up(who.user().id, id).map_err(upload_err)?;
    Ok(StatusCode::NO_CONTENT)
}
