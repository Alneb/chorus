//! `GET /api/data`: all of one's own to take away, for anybody with an account, guests too.

use std::sync::Arc;

use axum::extract::State;
use axum::response::Response;
use chorus_domain::scope::{Scope, ScrobbleScope};

use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// One's listening history, playlists and loves in one ZIP, made while it is sent (no `Range`, no length). A device's
/// key needs `playlists` besides `scrobble`: it holds both.
#[utoipa::path(get, operation_id = "own_data", path = "/api/data", tag = "imports",
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, description = "the archive", content_type = "application/zip"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn own_data(auth: Authed<ScrobbleScope>, State(state): State<Arc<ApiState>>) -> Result<Response, ApiError> {
    if !auth.principal.allows(Scope::Playlists) {
        return Err(ApiError::Forbidden(Scope::Playlists));
    }
    Ok(state.svc().own_data(auth.principal.user().id).await.map_err(service_err)?.answer())
}
