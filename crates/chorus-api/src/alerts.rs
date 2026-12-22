//! `GET /api/alerts`: what needs the user now [G-033]. The server decides what is an alert;
//! each client shows them its own way (owner, 2026-12-11). A `Change::Alerts` in the sync
//! stream says when to fetch again.

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::outbox::Sink;
use chorus_domain::scope::LibraryScope;
use chorus_wire::alerts::{AlertDto, Alerts};

use crate::extract::Json;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// The caller's alerts: each switched-on scrobble account whose service refused its credential, or
/// takes no loves without Last.fm Pro; for an administrator, a refused Last.fm API account;
/// and, for every user (owner, 2026-12-11), the extractor's problems: broken, a failed canary,
/// a rollback, a hold.
#[utoipa::path(get, operation_id = "alerts", path = "/api/alerts", tag = "personal",
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Alerts), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn list(State(state): State<Arc<ApiState>>, auth: Authed<LibraryScope>) -> Result<Json<Alerts>, ApiError> {
    let user = auth.principal.user().id;
    let accounts = state.svc().sinks().needing_credentials(user).await.map_err(service_err)?;
    let mut alerts: Vec<AlertDto> = accounts
        .into_iter()
        .map(|s| AlertDto::SinkNeedsCredentials {
            account: s.account.uid,
            protocol: s.account.protocol,
            base_url: s.account.base_url,
            account_name: s.account_name,
            since: s.last_error.map(|e| e.at),
        })
        .collect();
    let loveless = state.svc().sinks().refusing_loves(user).await.map_err(service_err)?;
    alerts.extend(loveless.into_iter().map(|s| AlertDto::LovesNeedPro {
        account: s.account.uid,
        protocol: s.account.protocol,
        account_name: s.account_name,
        since: s.loves_refused_at,
    }));
    if auth.principal.user().is_admin
        && let Some((detail, since)) = state.ports.links.lastfm_refusal()
    {
        alerts.push(AlertDto::ApiAccountRefused { protocol: Sink::LastFm, detail, since });
    }
    // Everyone's business, not only the operators' (owner, 2026-12-11) [G-161].
    alerts.extend(crate::discover::extractor_alerts(&state.discover).await);
    Ok(Json(Alerts { alerts }))
}
