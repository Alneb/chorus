//! `GET /api/services`: which outside services work.

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::scope::LibraryScope;
use chorus_services::scrobble::now;
use chorus_wire::uptime::Services;

use crate::extract::Json;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// Which outside services work, now and over the last day. The numbers and the last error are for administrators.
#[utoipa::path(get, path = "/api/services", tag = "personal", operation_id = "services",
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Services), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn services(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Services>, ApiError> {
    let admin = auth.principal.user().is_admin;
    let services = state.svc().uptime().services(now(), admin).await.map_err(service_err)?;
    let youtube_cookies = if admin { state.discover.youtube_cookies().map(|c| c.accepted) } else { None };
    Ok(Json(Services { services, youtube_cookies }))
}
