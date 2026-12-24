//! The audio CDs the server copies by itself [G-483].

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::scope::AdminScope;
use chorus_services::discs;
use chorus_wire::discs::Discs;

use crate::extract::{Json, Path};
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
