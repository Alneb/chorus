//! One's scrobble accounts (`/api/sinks`, scope `scrobble`) and the admin's view of every
//! account and its outbox (`/api/admin/sinks`); the same store calls as `chorusd sink …`
//! (design/API-ADMIN.md §Sinks).
//!
//! * An account is a protocol at an address, any number per person; routes name one by its
//!   uuid. Connecting the same protocol at the same address again replaces its credential.
//! * A credential is checked with the server before it is saved ([`crate::ports::SinkLinks`]),
//!   sealed under the server key bound to (user, protocol, address), and **never** sent back:
//!   answers carry the account's name at the service and its health only.
//! * Last.fm's web-auth is two calls: `start` gives the approval page and a request token,
//!   `finish` trades the approved token for a session. A token is only accepted from the user who
//!   started it (kept in memory for its 60 minutes, with the address and backfill asked for), so
//!   nobody can link their Last.fm account to someone else's chorus user or the other way round.

use std::sync::Arc;

use crate::extract::Json;
use crate::extract::{Path, Query};
use axum::extract::State;
use axum::http::StatusCode;
use chorus_auth::seal::Sealer;
use chorus_domain::id::{ScrobbleAccountId, ScrobbleAccountUid, UserId};
use chorus_domain::outbox::{BaseUrl, DeliveryState, Sink};
use chorus_domain::scope::{AdminScope, ScrobbleScope};
use chorus_domain::secret::Secret;
use chorus_domain::time::UnixMs;
use chorus_services::model::{NewAccount, SinkSummary};
use chorus_services::sinks::{Past, SinkAccount};
use chorus_wire::sinks::{
    AccountTarget, LastFmAppIn, LastFmFinish, LastFmStarted, LbToken, PastSent, PastWaiting, PastWanted, Retried,
    SinkDto, SinkFailure, SinkList, StateCount,
};
use tracing::{info, warn};

use crate::ports::LinkError;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

fn counts(v: Vec<(DeliveryState, u64)>) -> Vec<StateCount> {
    v.into_iter().map(|(state, count)| StateCount { state, count }).collect()
}

fn sink_dto(s: SinkSummary) -> SinkDto {
    SinkDto {
        id: s.account.uid,
        protocol: s.account.protocol,
        base_url: s.account.base_url,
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

const NOT_FOUND: ApiError = ApiError::NotFound("scrobble account");

/// The account `id` of `user`, as the list shows it; 404 if there is none (someone else's too).
async fn one(state: &ApiState, user: UserId, id: ScrobbleAccountId) -> Result<SinkDto, ApiError> {
    let all = state.svc().sinks().user_sink_summaries(user).await.map_err(service_err)?;
    all.into_iter().find(|s| s.account.id == id).map(sink_dto).ok_or(NOT_FOUND)
}

/// The caller's account named `uid` in a path; 404 for an unknown or someone else's.
async fn mine(state: &ApiState, user: UserId, uid: ScrobbleAccountUid) -> Result<ScrobbleAccountId, ApiError> {
    let found = state.svc().sinks().user_sink_account(user, uid).await.map_err(service_err)?;
    found.map(|a| a.id).ok_or(NOT_FOUND)
}

/// The address the caller asked for, or the protocol's configured default.
fn target_url(state: &ApiState, protocol: Sink, target: &AccountTarget) -> BaseUrl {
    target.url.clone().unwrap_or_else(|| state.ports.links.default_url(protocol))
}

/// Seal and store a checked credential: the switch goes on and held deliveries are due again.
async fn save(
    state: &ApiState,
    user: UserId,
    protocol: Sink,
    base_url: &BaseUrl,
    account_name: &str,
    secret: &Secret<String>,
    backfill_since: Option<UnixMs>,
) -> Result<SinkDto, ApiError> {
    let sealed = Sealer::for_sinks(&state.key).seal_sink(user, protocol, base_url, secret).map_err(|e| {
        warn!(error = %e, "could not seal a sink credential");
        ApiError::Internal
    })?;
    let new = NewAccount { user, protocol, base_url, account_name, sealed: &sealed, backfill_since };
    let (id, _) = state.svc().sinks().put_sink_account(&new).await.map_err(service_err)?;
    // Forwarding picks the new generation up on its next pass.
    info!(user = user.raw(), %protocol, %base_url, backfill = backfill_since.is_some(), "scrobble account connected");
    one(state, user, id).await
}

/// The caller's accounts and their deliveries.
#[utoipa::path(get, operation_id = "sink_list", path = "/api/sinks", tag = "sinks",
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = SinkList), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn list(State(state): State<Arc<ApiState>>, auth: Authed<ScrobbleScope>) -> Result<Json<SinkList>, ApiError> {
    let rows = state.svc().sinks().user_sink_summaries(auth.principal.user().id).await.map_err(service_err)?;
    Ok(Json(SinkList {
        accounts: rows.into_iter().map(sink_dto).collect(),
        lastfm_available: state.ports.links.lastfm_available(),
    }))
}

/// Connect a ListenBrainz-protocol account (listenbrainz.org, or any server at `url`) with a
/// user token, or replace the token of the one already at that address. The token is checked
/// with the server first and never shown again.
#[utoipa::path(put, operation_id = "sink_set_listenbrainz", path = "/api/sinks/listenbrainz/token", tag = "sinks", request_body = LbToken,
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = SinkDto), (status = 400, body = ErrorBody, description = "the server says the token is not valid"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 502, body = ErrorBody, description = "the server could not be asked")))]
pub async fn set_listenbrainz(
    State(state): State<Arc<ApiState>>,
    auth: Authed<ScrobbleScope>,
    Json(body): Json<LbToken>,
) -> Result<Json<SinkDto>, ApiError> {
    let token = Secret::new(body.token.trim().to_owned());
    if token.expose().is_empty() {
        return Err(ApiError::BadRequest("empty token"));
    }
    let url = target_url(&state, Sink::ListenBrainz, &body.target);
    let name = state.ports.links.check_lb_token(&url, &token).await.map_err(link_err)?;
    let me = auth.principal.user().id;
    Ok(Json(save(&state, me, Sink::ListenBrainz, &url, &name, &token, body.target.backfill_since).await?))
}

/// Start linking a Last.fm-protocol account (Last.fm, or the server at `url`): open the page it
/// answers, approve chorus there (chorus never sees the password), then call `finish` with
/// `token`.
#[utoipa::path(post, operation_id = "sink_lastfm_start", path = "/api/sinks/lastfm/start", tag = "sinks",
    request_body = AccountTarget, security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = LastFmStarted), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "this server has no Last.fm API account"),
        (status = 502, body = ErrorBody, description = "the server could not be asked")))]
pub async fn lastfm_start(
    State(state): State<Arc<ApiState>>,
    auth: Authed<ScrobbleScope>,
    Json(target): Json<AccountTarget>,
) -> Result<Json<LastFmStarted>, ApiError> {
    let url = target_url(&state, Sink::LastFm, &target);
    let (token, page) = state.ports.links.lastfm_start(&url).await.map_err(link_err)?;
    state.ports.lastfm_started(auth.principal.user().id, &token, url, target.backfill_since);
    Ok(Json(LastFmStarted { url: page, token }))
}

/// Finish linking: once the person approved the token, the session is saved. Before that, 409
/// (call again after approving).
#[utoipa::path(post, operation_id = "sink_lastfm_finish", path = "/api/sinks/lastfm/finish", tag = "sinks", request_body = LastFmFinish,
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = SinkDto), (status = 400, body = ErrorBody, description = "the server refused the token"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "no web-auth started by you with this token (or it expired)"),
        (status = 409, body = ErrorBody, description = "not approved yet"),
        (status = 502, body = ErrorBody, description = "the server could not be asked")))]
pub async fn lastfm_finish(
    State(state): State<Arc<ApiState>>,
    auth: Authed<ScrobbleScope>,
    Json(body): Json<LastFmFinish>,
) -> Result<Json<SinkDto>, ApiError> {
    let me = auth.principal.user().id;
    let Some(pending) = state.ports.lastfm_pending(me, &body.token) else {
        return Err(ApiError::NotFound("Last.fm web-auth"));
    };
    let url = &pending.base_url;
    let Some(session) = state.ports.links.lastfm_session(url, &body.token).await.map_err(link_err)? else {
        return Err(ApiError::Conflict("not approved yet; approve, then call again".into()));
    };
    state.ports.lastfm_done(&body.token);
    Ok(Json(save(&state, me, Sink::LastFm, url, &session.name, &session.key, pending.backfill_since).await?))
}

/// Forward again; also clears "needs new credentials" (after fixing it at the service) and
/// releases held deliveries.
#[utoipa::path(post, operation_id = "sink_enable", path = "/api/sinks/{account}/enable", tag = "sinks",
    params(("account" = ScrobbleAccountUid, Path)), security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = SinkDto), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "no such account of yours")))]
pub async fn enable(
    State(state): State<Arc<ApiState>>,
    auth: Authed<ScrobbleScope>,
    Path(account): Path<ScrobbleAccountUid>,
) -> Result<Json<SinkDto>, ApiError> {
    switched(&state, &auth, account, true).await
}

/// Stop forwarding to this account: queued listens wait, nothing is lost.
#[utoipa::path(post, operation_id = "sink_disable", path = "/api/sinks/{account}/disable", tag = "sinks",
    params(("account" = ScrobbleAccountUid, Path)), security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = SinkDto), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "no such account of yours")))]
pub async fn disable(
    State(state): State<Arc<ApiState>>,
    auth: Authed<ScrobbleScope>,
    Path(account): Path<ScrobbleAccountUid>,
) -> Result<Json<SinkDto>, ApiError> {
    switched(&state, &auth, account, false).await
}

async fn switched(
    state: &ApiState,
    auth: &Authed<ScrobbleScope>,
    account: ScrobbleAccountUid,
    on: bool,
) -> Result<Json<SinkDto>, ApiError> {
    let me = auth.principal.user().id;
    let id = mine(state, me, account).await?;
    let sinks = state.svc().sinks();
    if on { sinks.enable_sink_account(id).await } else { sinks.disable_sink_account(id).await }.map_err(service_err)?;
    Ok(Json(one(state, me, id).await?))
}

/// Forget the account: its credential and its queue are deleted.
#[utoipa::path(delete, operation_id = "sink_remove", path = "/api/sinks/{account}", tag = "sinks",
    params(("account" = ScrobbleAccountUid, Path)), security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 204), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "no such account of yours")))]
pub async fn remove(
    State(state): State<Arc<ApiState>>,
    auth: Authed<ScrobbleScope>,
    Path(account): Path<ScrobbleAccountUid>,
) -> Result<StatusCode, ApiError> {
    let me = auth.principal.user().id;
    let id = mine(&state, me, account).await?;
    state.svc().sinks().remove_sink_account(id).await.map_err(service_err)?;
    info!(user = me.raw(), account = %account, "scrobble account removed");
    Ok(StatusCode::NO_CONTENT)
}

/// Try every waiting delivery now instead of at its next retry time.
#[utoipa::path(post, operation_id = "sink_retry", path = "/api/sinks/{account}/retry", tag = "sinks",
    params(("account" = ScrobbleAccountUid, Path)), security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = Retried), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "no such account of yours")))]
pub async fn retry(
    State(state): State<Arc<ApiState>>,
    auth: Authed<ScrobbleScope>,
    Path(account): Path<ScrobbleAccountUid>,
) -> Result<Json<Retried>, ApiError> {
    let me = auth.principal.user().id;
    let id = mine(&state, me, account).await?;
    let due = state.svc().sinks().retry_sink_now(id).await.map_err(service_err)?;
    Ok(Json(Retried { due }))
}

/// The caller's account named `uid`, when it takes the past: not Last.fm's, which refuses listens older than two weeks.
async fn takes_past(state: &ApiState, user: UserId, uid: ScrobbleAccountUid) -> Result<SinkAccount, ApiError> {
    let to = state.svc().sinks().user_sink_account(user, uid).await.map_err(service_err)?.ok_or(NOT_FOUND)?;
    if to.protocol == Sink::ListenBrainz {
        Ok(to)
    } else {
        Err(ApiError::Invalid("Last.fm takes no listens older than two weeks".into()))
    }
}

/// Whether the account has no listens at its service. One that can't be asked counts as full: nothing is sent back
/// to where it came from on a guess.
async fn is_empty(state: &ApiState, to: &SinkAccount) -> bool {
    state.ports.links.lb_listens(&to.base_url, &to.account_name).await == Some(0)
}

/// What [`send_past`] would send, to ask the person with.
#[utoipa::path(get, operation_id = "sink_past", path = "/api/sinks/{account}/past", tag = "sinks",
    params(("account" = ScrobbleAccountUid, Path)), security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = PastWaiting), (status = 400, body = ErrorBody), (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody, description = "no such account of yours")))]
pub async fn past(
    State(state): State<Arc<ApiState>>,
    auth: Authed<ScrobbleScope>,
    Path(account): Path<ScrobbleAccountUid>,
) -> Result<Json<PastWaiting>, ApiError> {
    let to = takes_past(&state, auth.principal.user().id, account).await?;
    let left = state.svc().sinks().past_left(&to).await.map_err(service_err)?;
    let offers = left.from_there > 0 && is_empty(&state, &to).await;
    Ok(Json(PastWaiting { listens: left.others, from_there: if offers { left.from_there } else { 0 } }))
}

/// Send the caller's history to this account, a thousand listens at a time; what is played now still goes first. What
/// was imported from the account's own service stays out, except when the account is empty and it is asked for. Not to
/// Last.fm, which refuses listens older than two weeks.
#[utoipa::path(post, operation_id = "sink_send_past", path = "/api/sinks/{account}/past", tag = "sinks",
    params(("account" = ScrobbleAccountUid, Path), PastWanted), security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = PastSent), (status = 400, body = ErrorBody), (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody, description = "no such account of yours"),
        (status = 409, body = ErrorBody, description = "`from_there`, and the account isn't empty")))]
pub async fn send_past(
    State(state): State<Arc<ApiState>>,
    auth: Authed<ScrobbleScope>,
    Path(account): Path<ScrobbleAccountUid>,
    Query(wanted): Query<PastWanted>,
) -> Result<Json<PastSent>, ApiError> {
    let me = auth.principal.user().id;
    let to = takes_past(&state, me, account).await?;
    let past = if wanted.from_there { Past::All } else { Past::NotFromThere };
    if past == Past::All && !is_empty(&state, &to).await {
        return Err(ApiError::Conflict("that account has listens already, those that came from it among them".into()));
    }
    let queued = state.svc().sinks().queue_past(&to, past).await.map_err(service_err)?;
    info!(user = me.raw(), account = %account, queued, ?past, "the history goes to a scrobble account");
    // A thousand each 20 seconds.
    Ok(Json(PastSent { queued, minutes: queued.div_ceil(3_000) }))
}

/// Give this server its Last.fm API account: checked with Last.fm, sealed, used at once.
#[utoipa::path(put, operation_id = "set_lastfm_app", path = "/api/admin/lastfm", tag = "admin", request_body = LastFmAppIn,
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 204), (status = 400, body = ErrorBody), (status = 401, body = ErrorBody),
              (status = 403, body = ErrorBody), (status = 502, body = ErrorBody)))]
pub async fn set_lastfm_app(
    State(state): State<Arc<ApiState>>,
    _: Authed<AdminScope>,
    Json(body): Json<LastFmAppIn>,
) -> Result<StatusCode, ApiError> {
    let (key, secret) = (body.api_key.trim(), body.shared_secret.trim());
    if key.is_empty() || secret.is_empty() || key.contains('\n') {
        return Err(ApiError::Invalid("Last.fm gives both an API key and a shared secret".into()));
    }
    let (key, secret) = (Secret::new(key.to_owned()), Secret::new(secret.to_owned()));
    state.ports.links.set_lastfm_app(key, secret).await.map_err(link_err)?;
    info!("this server's Last.fm API account was set");
    Ok(StatusCode::NO_CONTENT)
}

/// Every user's accounts and their outbox (read-only; each user manages their own).
#[utoipa::path(get, operation_id = "admin_sinks", path = "/api/admin/sinks", tag = "admin",
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = Vec<SinkDto>), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn all(State(state): State<Arc<ApiState>>, _: Authed<AdminScope>) -> Result<Json<Vec<SinkDto>>, ApiError> {
    let rows = state.svc().sinks().sink_summaries().await.map_err(service_err)?;
    Ok(Json(rows.into_iter().map(sink_dto).collect()))
}
