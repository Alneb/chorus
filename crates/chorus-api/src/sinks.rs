//! One's ListenBrainz and Last.fm accounts (`/api/sinks`, scope `scrobble`) and the admin's view
//! of every account and its outbox (`/api/admin/sinks`); the same store calls as `chorusd sink …`
//! (design/API-ADMIN.md §Sinks).
//!
//! * A credential is checked with the service before it is saved ([`crate::ports::SinkLinks`]),
//!   sealed under the server key bound to (user, sink), and **never** sent back: answers carry
//!   the account's name at the service and its health only.
//! * Last.fm's web-auth is two calls: `start` gives the approval page and a request token,
//!   `finish` trades the approved token for a session. A token is only accepted from the user who
//!   started it (kept in memory for its 60 minutes), so nobody can link their Last.fm account to
//!   someone else's chorus user or the other way round.

use std::sync::Arc;

use crate::extract::Json;
use axum::extract::State;
use crate::extract::Path;
use axum::http::StatusCode;
use chorus_auth::seal::Sealer;
use chorus_domain::id::UserId;
use chorus_domain::outbox::{DeliveryState, Sink};
use chorus_domain::scope::{AdminScope, ScrobbleScope};
use chorus_domain::secret::Secret;
use chorus_store::SinkSummary;
use chorus_wire::sinks::{
    LastFmFinish, LastFmStarted, LbToken, Retried, SinkDto, SinkFailure, SinkList, StateCount,
};
use tracing::{info, warn};

use crate::store_call::{store_err, write};
use crate::ports::LinkError;
use crate::{ApiError, ApiState, Authed, ErrorBody};

fn counts(v: Vec<(DeliveryState, u64)>) -> Vec<StateCount> {
    v.into_iter().map(|(state, count)| StateCount { state, count }).collect()
}

fn sink_dto(s: SinkSummary) -> SinkDto {
    SinkDto {
        sink: s.sink,
        user: s.user_name,
        account_name: s.account_name,
        enabled: s.enabled,
        state: s.state,
        last_error: s.last_error.map(|e| SinkFailure { class: e.class, text: e.text, at: e.at }),
        last_ok_at: s.last_ok_at,
        listens: counts(s.deliveries),
        jobs: counts(s.jobs),
    }
}

fn link_err(e: LinkError) -> ApiError {
    match e {
        LinkError::Refused(why) => ApiError::Invalid(why),
        LinkError::Unavailable(why) => ApiError::Upstream(why),
        LinkError::NotConfigured(why) => ApiError::Conflict(why.to_owned()),
    }
}

/// `user`'s account at `sink`, as the list shows it; 404 if there is none.
async fn one(state: &ApiState, user: UserId, sink: Sink) -> Result<SinkDto, ApiError> {
    let all = state.store.user_sink_summaries(user).await.map_err(store_err)?;
    all.into_iter().find(|s| s.sink == sink).map(sink_dto).ok_or(ApiError::NotFound("account at this service"))
}

/// Seal and store a checked credential: the switch goes on and held deliveries are due again.
async fn save(
    state: &ApiState,
    user: UserId,
    sink: Sink,
    account: &str,
    secret: &Secret<String>,
) -> Result<SinkDto, ApiError> {
    let sealed = Sealer::for_sinks(&state.key).seal_sink(user, sink, secret).map_err(|e| {
        warn!(error = %e, "could not seal a sink credential");
        ApiError::Internal
    })?;
    write(state, async |tx| tx.put_sink_account(user, sink, account, &sealed).await).await?;
    // Forwarding picks the new generation up on its next pass.
    info!(user = user.raw(), %sink, "sink account connected");
    one(state, user, sink).await
}

/// The caller's accounts and their deliveries.
#[utoipa::path(get, operation_id = "sink_list", path = "/api/sinks", tag = "sinks",
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = SinkList), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn list(State(state): State<Arc<ApiState>>, auth: Authed<ScrobbleScope>) -> Result<Json<SinkList>, ApiError> {
    let rows = state.store.user_sink_summaries(auth.principal.user().id).await.map_err(store_err)?;
    Ok(Json(SinkList {
        accounts: rows.into_iter().map(sink_dto).collect(),
        lastfm_available: state.ports.links.lastfm_available(),
    }))
}

/// Connect (or replace) the caller's ListenBrainz account with a user token. The token is
/// checked with ListenBrainz first and never shown again.
#[utoipa::path(put, operation_id = "sink_set_listenbrainz", path = "/api/sinks/listenbrainz/token", tag = "sinks", request_body = LbToken,
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = SinkDto), (status = 400, body = ErrorBody, description = "ListenBrainz says the token is not valid"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 502, body = ErrorBody, description = "ListenBrainz could not be asked")))]
pub async fn set_listenbrainz(
    State(state): State<Arc<ApiState>>,
    auth: Authed<ScrobbleScope>,
    Json(body): Json<LbToken>,
) -> Result<Json<SinkDto>, ApiError> {
    let token = Secret::new(body.token.trim().to_owned());
    if token.expose().is_empty() {
        return Err(ApiError::BadRequest("empty token"));
    }
    let account = state.ports.links.check_lb_token(&token).await.map_err(link_err)?;
    Ok(Json(save(&state, auth.principal.user().id, Sink::ListenBrainz, &account, &token).await?))
}

/// Start linking the caller's Last.fm account: open `url`, approve chorus there (chorus never
/// sees the Last.fm password), then call `finish` with `token`.
#[utoipa::path(post, operation_id = "sink_lastfm_start", path = "/api/sinks/lastfm/start", tag = "sinks",
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = LastFmStarted), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "this server has no Last.fm API account"),
        (status = 502, body = ErrorBody, description = "Last.fm could not be asked")))]
pub async fn lastfm_start(
    State(state): State<Arc<ApiState>>,
    auth: Authed<ScrobbleScope>,
) -> Result<Json<LastFmStarted>, ApiError> {
    let (token, url) = state.ports.links.lastfm_start().await.map_err(link_err)?;
    state.ports.lastfm_started(auth.principal.user().id, &token);
    Ok(Json(LastFmStarted { url, token }))
}

/// Finish linking: once the person approved the token at Last.fm, the session is saved. Before
/// that, 409 (call again after approving).
#[utoipa::path(post, operation_id = "sink_lastfm_finish", path = "/api/sinks/lastfm/finish", tag = "sinks", request_body = LastFmFinish,
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = SinkDto), (status = 400, body = ErrorBody, description = "Last.fm refused the token"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "no web-auth started by you with this token (or it expired)"),
        (status = 409, body = ErrorBody, description = "not approved yet"),
        (status = 502, body = ErrorBody, description = "Last.fm could not be asked")))]
pub async fn lastfm_finish(
    State(state): State<Arc<ApiState>>,
    auth: Authed<ScrobbleScope>,
    Json(body): Json<LastFmFinish>,
) -> Result<Json<SinkDto>, ApiError> {
    let me = auth.principal.user().id;
    if !state.ports.lastfm_is_pending(me, &body.token) {
        return Err(ApiError::NotFound("Last.fm web-auth"));
    }
    let Some(session) = state.ports.links.lastfm_session(&body.token).await.map_err(link_err)? else {
        return Err(ApiError::Conflict("not approved at Last.fm yet; approve, then call again".into()));
    };
    state.ports.lastfm_done(&body.token);
    Ok(Json(save(&state, me, Sink::LastFm, &session.name, &session.key).await?))
}

/// Forward again; also clears "needs new credentials" (after fixing it at the service) and
/// releases held deliveries.
#[utoipa::path(post, operation_id = "sink_enable", path = "/api/sinks/{sink}/enable", tag = "sinks",
    params(("sink" = Sink, Path)), security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = SinkDto), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "no account at this service")))]
pub async fn enable(
    State(state): State<Arc<ApiState>>,
    auth: Authed<ScrobbleScope>,
    Path(sink): Path<Sink>,
) -> Result<Json<SinkDto>, ApiError> {
    let me = auth.principal.user().id;
    let found = write(&state, async |tx| tx.enable_sink_account(me, sink).await).await?;
    if !found {
        return Err(ApiError::NotFound("account at this service"));
    }
    Ok(Json(one(&state, me, sink).await?))
}

/// Stop forwarding to this service: queued listens wait, nothing is lost.
#[utoipa::path(post, operation_id = "sink_disable", path = "/api/sinks/{sink}/disable", tag = "sinks",
    params(("sink" = Sink, Path)), security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = SinkDto), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "no account at this service")))]
pub async fn disable(
    State(state): State<Arc<ApiState>>,
    auth: Authed<ScrobbleScope>,
    Path(sink): Path<Sink>,
) -> Result<Json<SinkDto>, ApiError> {
    let me = auth.principal.user().id;
    // `set_sink` would create the switch row: only for an account that exists.
    one(&state, me, sink).await?;
    write(&state, async |tx| tx.set_sink(me, sink, false).await).await?;
    Ok(Json(one(&state, me, sink).await?))
}

/// Forget the account (its credential is deleted) and stop forwarding. Queued listens wait for a
/// new account.
#[utoipa::path(delete, operation_id = "sink_remove", path = "/api/sinks/{sink}", tag = "sinks",
    params(("sink" = Sink, Path)), security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 204), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "no account at this service")))]
pub async fn remove(
    State(state): State<Arc<ApiState>>,
    auth: Authed<ScrobbleScope>,
    Path(sink): Path<Sink>,
) -> Result<StatusCode, ApiError> {
    let me = auth.principal.user().id;
    // Only a row with an account: the switch alone (no account) isn't "an account".
    one(&state, me, sink).await?;
    write(&state, async |tx| tx.remove_sink_account(me, sink).await).await?;
    info!(user = me.raw(), %sink, "sink account removed");
    Ok(StatusCode::NO_CONTENT)
}

/// Try every waiting delivery now instead of at its next retry time.
#[utoipa::path(post, operation_id = "sink_retry", path = "/api/sinks/{sink}/retry", tag = "sinks",
    params(("sink" = Sink, Path)), security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = Retried), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "no account at this service")))]
pub async fn retry(
    State(state): State<Arc<ApiState>>,
    auth: Authed<ScrobbleScope>,
    Path(sink): Path<Sink>,
) -> Result<Json<Retried>, ApiError> {
    let me = auth.principal.user().id;
    one(&state, me, sink).await?;
    let due = write(&state, async |tx| tx.retry_sink_now(me, sink).await).await?;
    Ok(Json(Retried { due }))
}

/// Every user's accounts and their outbox (read-only; each user manages their own).
#[utoipa::path(get, operation_id = "admin_sinks", path = "/api/admin/sinks", tag = "admin",
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = Vec<SinkDto>), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn all(State(state): State<Arc<ApiState>>, _: Authed<AdminScope>) -> Result<Json<Vec<SinkDto>>, ApiError> {
    let rows = state.store.sink_summaries().await.map_err(store_err)?;
    Ok(Json(rows.into_iter().map(sink_dto).collect()))
}
