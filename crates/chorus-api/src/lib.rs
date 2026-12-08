//! chorus-api: the native API adapter: JSON REST + a WebSocket (change-log pushes, Chorus
//! Connect), described with OpenAPI (see [`openapi`]) so the TypeScript and Kotlin clients are
//! generated. DTOs are separate from store rows.
//!
//! **Authorisation is a type.** Every `/api` handler takes an [`Authed<S>`] extractor, where `S`
//! is a chorus-domain scope type (`LibraryScope`, `AdminScope`…). A handler without one has no
//! caller identity at all, and the extractor refuses requests whose principal lacks `S::SCOPE`. A
//! principal is a browser session (cookie) or a device (`Authorization: Bearer chk_…`).
//!
//! **Login routes** (`/auth/*`): `GET /auth/oidc/login` → the IdP → `GET /auth/oidc/callback`
//! → a session cookie → redirect to `/`. `POST /auth/logout` deletes the session.

pub mod gate;
pub mod library;
pub mod openapi;
pub mod queue;
pub mod sync;

use std::marker::PhantomData;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::Router;
use axum::extract::{ConnectInfo, FromRequestParts, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use chorus_auth::oidc::{Oidc, resolve_user};
use chorus_auth::{SESSION_TTL_MS, ServerKey, hash_api_key, new_session_token};
use chorus_domain::path::LibRoot;
use chorus_domain::scope::{RequiredScope, Scope, presets};
use chorus_services::transcode::Transcoder;
use chorus_store::{DeviceRow, Store, UserRow};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};
use utoipa::{IntoParams, OpenApi, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::gate::Gate;

/// The session cookie's name. `__Host-` (when secure) pins it to this host, path `/`, HTTPS only.
const COOKIE_SECURE: &str = "__Host-chorus_session";
const COOKIE_PLAIN: &str = "chorus_session";

/// What the API needs.
#[derive(Debug)]
pub struct ApiState {
    pub store: Store,
    /// Ranked search (chorus-services `search`).
    pub search: chorus_services::search::Search,
    /// The library root (streams and covers are files under it).
    pub root: LibRoot,
    pub transcoder: Transcoder,
    /// Signs stream and cover URLs.
    pub key: ServerKey,
    /// The reverse-proxy gate (see [`gate`]).
    pub gate: Gate,
    /// `None` when no IdP is configured (OIDC routes then answer 404 with a reason).
    pub oidc: Option<Oidc>,
    /// Chorus Connect's live state (presence, the active player).
    pub connect: chorus_services::connect::Hub,
    /// Secure cookies (`__Host-`, `Secure`). Off only for plain-HTTP development on loopback.
    pub secure_cookies: bool,
}

impl ApiState {
    const fn cookie_name(&self) -> &'static str {
        if self.secure_cookies { COOKIE_SECURE } else { COOKIE_PLAIN }
    }
}

/// Every documented route, each registered with its OpenAPI path item in one call (see
/// [`openapi`]). Add routes here, never with a bare `.route`.
fn documented() -> OpenApiRouter<Arc<ApiState>> {
    OpenApiRouter::with_openapi(openapi::ApiDoc::openapi())
        .routes(routes!(oidc_login))
        .routes(routes!(oidc_callback))
        .routes(routes!(logout))
        .routes(routes!(me))
        .routes(routes!(library::artists))
        .routes(routes!(library::artist))
        .routes(routes!(library::albums))
        .routes(routes!(library::album))
        .routes(routes!(library::track))
        .routes(routes!(library::search))
        .routes(routes!(queue::get, queue::edit))
        .routes(routes!(sync::changes))
        .routes(routes!(sync::events))
        .routes(routes!(library::stream))
        .routes(routes!(library::cover))
}

/// The OpenAPI document (what `GET /api/openapi.json` serves).
pub fn openapi_spec() -> utoipa::openapi::OpenApi {
    documented().into_openapi()
}

pub fn router(state: Arc<ApiState>) -> Router {
    let (router, spec) = documented().split_for_parts();
    // Rendered once; the document is static for the process's life.
    let json = spec.to_pretty_json().unwrap_or_else(|e| {
        warn!(error = %e, "could not render the OpenAPI document");
        "{}".to_owned()
    });
    let spec_route = get(move || {
        let json = json.clone();
        async move { ([(header::CONTENT_TYPE, "application/json")], json) }
    });
    router.route("/api/openapi.json", spec_route).with_state(state)
}

/// Who is calling.
#[derive(Debug, Clone)]
pub enum Principal {
    /// A browser session (first-party scopes; `admin` too for admins).
    Session(UserRow),
    /// A registered device with its own scopes.
    Device(DeviceRow),
    /// A user the trusted reverse proxy (Authelia) authenticated: first-party scopes, like a session.
    Proxy(UserRow),
}

impl Principal {
    pub fn user(&self) -> &UserRow {
        match self {
            Self::Session(u) | Self::Proxy(u) => u,
            Self::Device(d) => &d.user,
        }
    }

    pub fn allows(&self, scope: Scope) -> bool {
        match self {
            Self::Session(u) | Self::Proxy(u) => {
                presets::FIRST_PARTY.contains(&scope) || (scope == Scope::Admin && u.is_admin)
            }
            Self::Device(d) => d.allows(scope),
        }
    }
}

/// A request authenticated *and* authorised for scope `S`.
#[derive(Debug)]
pub struct Authed<S: RequiredScope> {
    pub principal: Principal,
    /// The TCP peer, kept so long-lived connections (the WebSocket) can re-authenticate later.
    pub(crate) peer: Option<IpAddr>,
    scope: PhantomData<fn() -> S>,
}

/// Every error body: what went wrong and, where it can, how to fix it.
#[derive(Debug, Serialize, ToSchema)]
pub struct ErrorBody {
    pub error: String,
}

/// Why a request was refused. Bodies say how to fix it; they never echo credentials.
#[derive(Debug)]
pub enum ApiError {
    Unauthenticated,
    Forbidden(Scope),
    NotFound(&'static str),
    BadRequest(&'static str),
    Internal,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, msg) = match self {
            Self::Unauthenticated => (
                StatusCode::UNAUTHORIZED,
                "log in (session cookie) or send `Authorization: Bearer <device API key>`".to_owned(),
            ),
            Self::Forbidden(s) => (StatusCode::FORBIDDEN, format!("this credential lacks the `{s}` scope")),
            Self::NotFound(what) => (StatusCode::NOT_FOUND, format!("{what} not found")),
            Self::BadRequest(why) => (StatusCode::BAD_REQUEST, why.to_owned()),
            Self::Internal => (StatusCode::INTERNAL_SERVER_ERROR, "internal error; see the server log".to_owned()),
        };
        (status, axum::Json(ErrorBody { error: msg })).into_response()
    }
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// The value of a named cookie, from the `Cookie` headers.
fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
}

/// Identify the caller: a bearer device key, then a session cookie, then (gate on) the trusted
/// proxy's `Remote-User`. Explicit credentials win over the proxy's assertion.
pub(crate) async fn principal(
    state: &ApiState,
    headers: &HeaderMap,
    peer: Option<IpAddr>,
) -> Result<Principal, ApiError> {
    let internal = |e: &dyn std::fmt::Display| {
        warn!(error = %e, "authentication lookup failed");
        ApiError::Internal
    };
    if let Some(bearer) =
        headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "))
    {
        let device = state.store.device_by_key_hash(&hash_api_key(bearer.trim())).await.map_err(|e| internal(&e))?;
        let device = device.ok_or(ApiError::Unauthenticated)?;
        state.store.note_device_seen(&device).await;
        return Ok(Principal::Device(device));
    }
    let Some(token) = cookie(headers, state.cookie_name()) else { return proxy_principal(state, headers, peer).await };
    let hash = hash_api_key(token);
    let now = now_ms();
    let session = state.store.session(&hash, now).await.map_err(|e| internal(&e))?.ok_or(ApiError::Unauthenticated)?;
    // Slide the expiry at most once a minute, so reads don't all become writes.
    if now - session.last_used_ms > 60_000 {
        let mut tx = state.store.write().await.map_err(|e| internal(&e))?;
        tx.touch_session(&hash, now + SESSION_TTL_MS).await.map_err(|e| internal(&e))?;
        tx.commit().await.map_err(|e| internal(&e))?;
    }
    Ok(Principal::Session(session.user))
}

/// The gate's identity, mapped to an existing user (the proxy can't create accounts). Admin
/// follows `Remote-Groups` when an admin group is configured.
async fn proxy_principal(state: &ApiState, headers: &HeaderMap, peer: Option<IpAddr>) -> Result<Principal, ApiError> {
    let Some(id) = state.gate.identity(peer, headers) else { return Err(ApiError::Unauthenticated) };
    let user = state.store.user_by_name(&id.user).await.map_err(|e| {
        warn!(error = %e, "proxy user lookup failed");
        ApiError::Internal
    })?;
    let Some(mut user) = user else {
        warn!(user = %id.user, "the proxy authenticated a user chorus doesn't know; create it with `chorusd user add`");
        return Err(ApiError::Unauthenticated);
    };
    if let Some(g) = state.gate.admin_group() {
        user.is_admin = id.groups.iter().any(|x| x == g);
    }
    Ok(Principal::Proxy(user))
}

impl<S: RequiredScope> FromRequestParts<Arc<ApiState>> for Authed<S> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &Arc<ApiState>) -> Result<Self, Self::Rejection> {
        let peer = parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip());
        let p = principal(state, &parts.headers, peer).await?;
        if !p.allows(S::SCOPE) {
            return Err(ApiError::Forbidden(S::SCOPE));
        }
        Ok(Self { principal: p, peer, scope: PhantomData })
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Me {
    user: String,
    admin: bool,
    via: Via,
    /// The device's name, for a device key.
    device: Option<String>,
}

/// How the caller authenticated.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    Session,
    Device,
    /// The trusted reverse proxy (Authelia) vouched for the user.
    Proxy,
}

/// Who am I. Any first-party principal has `library`; scrobbler-only devices get 403 here.
#[utoipa::path(get, path = "/api/me", tag = "auth",
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Me), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
async fn me(auth: Authed<chorus_domain::scope::LibraryScope>) -> axum::Json<Me> {
    let p = &auth.principal;
    axum::Json(Me {
        user: p.user().name.clone(),
        admin: p.user().is_admin,
        via: match p {
            Principal::Session(_) => Via::Session,
            Principal::Device(_) => Via::Device,
            Principal::Proxy(_) => Via::Proxy,
        },
        device: match p {
            Principal::Session(_) | Principal::Proxy(_) => None,
            Principal::Device(d) => Some(d.name.clone()),
        },
    })
}

fn no_oidc() -> Response {
    (StatusCode::NOT_FOUND, "OIDC login is not configured on this server (chorusd serve --oidc-issuer …)")
        .into_response()
}

/// Start a browser login at the identity provider.
#[utoipa::path(get, path = "/auth/oidc/login", tag = "auth", security(()),
    responses((status = 303, description = "to the identity provider"), (status = 404, description = "no IdP configured")))]
async fn oidc_login(State(state): State<Arc<ApiState>>) -> Response {
    match &state.oidc {
        Some(o) => Redirect::to(&o.begin()).into_response(),
        None => no_oidc(),
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct Callback {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

/// Where the identity provider sends the browser back; sets the session cookie.
#[utoipa::path(get, path = "/auth/oidc/callback", tag = "auth", security(()), params(Callback),
    responses((status = 303, description = "logged in: session cookie set, redirect to `/`"),
        (status = 400, description = "missing code or state"), (status = 401, description = "the IdP refused"),
        (status = 403, description = "this identity may not use chorus")))]
async fn oidc_callback(State(state): State<Arc<ApiState>>, Query(cb): Query<Callback>) -> Response {
    let Some(oidc) = &state.oidc else { return no_oidc() };
    if let Some(e) = cb.error {
        let why = cb.error_description.unwrap_or_default();
        return (StatusCode::UNAUTHORIZED, format!("the identity provider refused the login: {e} {why}"))
            .into_response();
    }
    let (Some(code), Some(st)) = (cb.code, cb.state) else {
        return (StatusCode::BAD_REQUEST, "missing code or state; start again at /auth/oidc/login").into_response();
    };
    let user = match oidc.finish(&code, &st).await {
        Ok(identity) => match resolve_user(&state.store, &oidc.policy, &identity).await {
            Ok(u) => u,
            Err(e) => return (StatusCode::FORBIDDEN, e.to_string()).into_response(),
        },
        Err(e) => {
            warn!(error = %e, "OIDC login failed");
            return (StatusCode::UNAUTHORIZED, e.to_string()).into_response();
        }
    };
    match start_session(&state, &user).await {
        Ok(cookie) => {
            info!(user = %user.name, "logged in with OIDC");
            ([(header::SET_COOKIE, cookie)], Redirect::to("/")).into_response()
        }
        Err(e) => e.into_response(),
    }
}

async fn start_session(state: &ApiState, user: &UserRow) -> Result<HeaderValue, ApiError> {
    let fail = |e: &dyn std::fmt::Display| {
        warn!(error = %e, "could not create a session");
        ApiError::Internal
    };
    let (token, hash) = new_session_token().map_err(|e| fail(&e))?;
    let mut tx = state.store.write().await.map_err(|e| fail(&e))?;
    tx.create_session(&hash, user.id, "oidc", now_ms() + SESSION_TTL_MS).await.map_err(|e| fail(&e))?;
    tx.commit().await.map_err(|e| fail(&e))?;
    let secure = if state.secure_cookies { "; Secure" } else { "" };
    let value = format!(
        "{}={}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{secure}",
        state.cookie_name(),
        token.expose(),
        SESSION_TTL_MS / 1000
    );
    HeaderValue::from_str(&value).map_err(|e| fail(&e))
}

/// End the browser session (idempotent).
#[utoipa::path(post, path = "/auth/logout", tag = "auth", security(()), responses((status = 204)))]
async fn logout(State(state): State<Arc<ApiState>>, headers: HeaderMap) -> Response {
    if let Some(token) = cookie(&headers, state.cookie_name()) {
        let hash = hash_api_key(token);
        if let Ok(mut tx) = state.store.write().await
            && tx.delete_session(&hash).await.is_ok()
        {
            let _ = tx.commit().await;
        }
    }
    let secure = if state.secure_cookies { "; Secure" } else { "" };
    let clear = format!("{}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{secure}", state.cookie_name());
    match HeaderValue::from_str(&clear) {
        Ok(v) => ([(header::SET_COOKIE, v)], StatusCode::NO_CONTENT).into_response(),
        Err(_) => StatusCode::NO_CONTENT.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookies_are_found_among_others() {
        let mut h = HeaderMap::new();
        h.append(header::COOKIE, HeaderValue::from_static("a=1; chorus_session=abc; b=2"));
        assert_eq!(cookie(&h, "chorus_session"), Some("abc"));
        assert_eq!(cookie(&h, "missing"), None);
    }
}
