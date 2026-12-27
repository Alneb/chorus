//! `/api/reports`: what went wrong, told by an app by itself or written by a person, for whoever runs the server.

use std::fmt::Write as _;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use chorus_domain::scope::{AdminScope, LibraryScope};
use chorus_domain::time::UnixMs;
use chorus_services::reports::Told;
use chorus_wire::connect::ClientMsg;
use chorus_wire::reports::{NewReport, ReportDto, ReportKind};
use tracing::warn;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::extract::Json;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody, Principal};

/// The server's own warnings of so long before go along: most of what an app sees begins here.
const BEFORE_MS: i64 = 10 * 60 * 1000;

pub fn routes() -> OpenApiRouter<Arc<ApiState>> {
    OpenApiRouter::new().routes(routes!(add)).routes(routes!(list)).routes(routes!(finish))
}

/// Tell that something went wrong. The same trouble told again is counted.
#[utoipa::path(post, path = "/api/reports", tag = "personal", operation_id = "report", request_body = NewReport,
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 204, description = "kept"), (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody), (status = 422, body = ErrorBody, description = "nothing was said")))]
pub async fn add(
    State(state): State<Arc<ApiState>>,
    auth: Authed<LibraryScope>,
    Json(new): Json<NewReport>,
) -> Result<StatusCode, ApiError> {
    let server = lately(&state);
    let told = Told {
        by_person: new.kind == ReportKind::Person,
        app: &new.app,
        what: &new.what,
        detail: &new.detail,
        server: &server,
    };
    state.svc().reports().add(Some(auth.principal.user().id), told).await.map_err(service_err)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Everything that was reported and is still kept, the last first.
#[utoipa::path(get, path = "/api/admin/reports", tag = "admin", operation_id = "admin_reports",
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = Vec<ReportDto>), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn list(_: Authed<AdminScope>, State(state): State<Arc<ApiState>>) -> Result<Json<Vec<ReportDto>>, ApiError> {
    let all = state.svc().reports().reports().await.map_err(service_err)?;
    let shown = all.into_iter().map(|r| ReportDto {
        id: r.id,
        kind: if r.kind == "person" { ReportKind::Person } else { ReportKind::Auto },
        user: r.user_name,
        app: r.app,
        what: r.what,
        detail: r.detail,
        server: r.server,
        times: u32::try_from(r.times).unwrap_or(u32::MAX),
        first_at: UnixMs(r.first_at),
        last_at: UnixMs(r.last_at),
        done_at: r.done_at.map(UnixMs),
    });
    Ok(Json(shown.collect()))
}

/// One was dealt with; the same trouble later is a new one.
#[utoipa::path(post, path = "/api/admin/reports/{report}/done", tag = "admin", operation_id = "admin_finish_report",
    params(("report" = i64, Path, description = "the report")),
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 204, description = "done"), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody)))]
pub async fn finish(
    _: Authed<AdminScope>,
    State(state): State<Arc<ApiState>>,
    Path(report): Path<i64>,
) -> Result<StatusCode, ApiError> {
    state.svc().reports().finish(report).await.map_err(service_err)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The server's warnings and errors of the last minutes, the oldest first.
fn lately(state: &ApiState) -> String {
    let since = crate::now_ms() - BEFORE_MS;
    let lines = state.ports.log.lines();
    let mut out = String::new();
    for l in lines.iter().rev().filter(|l| l.at.0 >= since) {
        let _ = writeln!(out, "{} {} {} {}", l.at.iso8601(), l.target, l.message, l.fields);
    }
    out
}

/// What a player says over the event socket when it has trouble, if this is that.
pub(crate) fn trouble(msg: &ClientMsg) -> Option<String> {
    match msg {
        ClientMsg::Trouble { what } => Some(what.clone()),
        ClientMsg::CouldNotPlay { why, .. } => Some(format!("Playback didn't move to this device: {why}")),
        _ => None,
    }
}

/// Keep a player's trouble, beside what the socket does.
pub(crate) async fn keep(state: &ApiState, who: &Principal, what: &str) {
    let app = match who {
        Principal::Device(d) => &d.name,
        Principal::Session(_) | Principal::Proxy(_) => "Browser",
    };
    let server = lately(state);
    let told = Told { by_person: false, app, what, detail: "", server: &server };
    if let Err(e) = state.svc().reports().add(Some(who.user().id), told).await {
        warn!(error = %e, "a player's trouble wasn't kept");
    }
}
