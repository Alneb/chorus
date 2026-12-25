//! Human logins (`/auth/*`) and the description of what this server offers
//! (`GET /api/auth/methods`). Which routes answer is decided by the deployment mode
//! ([`crate::mode`]); the others say 404 and name the mode.
//!
//! * OIDC: `GET /auth/oidc/login[?return_to=/pair?code=…]` → the IdP → `GET /auth/oidc/callback`
//!   → a session cookie → redirect to `return_to` (a validated same-origin path) or `/`.
//! * Password (mode `local` only): `POST /auth/login` → a session cookie; `POST /api/auth/token`
//!   → a new device and its API key (shown once), for the TUI and apps. Both take JSON, so a
//!   cross-site form can't post them (login CSRF): `application/json` needs a CORS preflight.
//! * `POST /auth/logout` deletes the session (every mode).

use std::sync::Arc;

use crate::extract::Json;
use crate::extract::Query;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use chorus_auth::oidc::{Login, Resolved};
use chorus_auth::password::LoginRefusal;
use chorus_auth::return_to::ReturnTo;
use chorus_auth::{AuthError, SESSION_TTL_MS, app_password, hash_api_key, new_session_token};
use chorus_domain::id::UserId;
use chorus_services::model::{SessionMethod, UserRow};
use chorus_wire::login::{AuthMethods, NewDeviceKey, PasswordLogin, TokenRequest};
use serde::Deserialize;
use tracing::{info, warn};
use utoipa::IntoParams;

use crate::client_addr::ClientAddr;
use crate::mode::LoginMethod;
use crate::{ApiError, ApiState, ErrorBody, cookie, now_ms};

/// The deployment mode and its login methods. Public: a client asks this before it has any
/// credential. Device API keys, Subsonic app passwords and signed URLs work in every mode.
#[utoipa::path(get, path = "/api/auth/methods", tag = "auth", security(()),
    responses((status = 200, body = AuthMethods)))]
pub async fn methods(State(state): State<Arc<ApiState>>) -> Json<AuthMethods> {
    let mode = state.deployment.mode();
    Json(AuthMethods {
        mode,
        methods: mode.login_methods().to_vec(),
        redirect_to_idp: mode.redirects_to_idp(),
        device_login: state.device_login.methods(),
    })
}

/// A login route this mode doesn't offer: 404 with the mode named, so the client can ask
/// `/api/auth/methods` what it does offer.
fn not_offered(state: &ApiState, method: LoginMethod) -> Response {
    let why = format!(
        "{method} login is not available in auth mode `{}`; see GET /api/auth/methods",
        state.deployment.mode()
    );
    (StatusCode::NOT_FOUND, axum::Json(ErrorBody::new(why))).into_response()
}

/// The cookie binding an OIDC login to the browser that started it (`__Host-` when secure).
const OIDC_COOKIE_SECURE: &str = "__Host-chorus_oidc";
const OIDC_COOKIE_PLAIN: &str = "chorus_oidc";
/// As long as a pending login lives in [`chorus_auth::oidc`].
const OIDC_COOKIE_MAX_AGE_S: i64 = 600;

const fn oidc_cookie_name(state: &ApiState) -> &'static str {
    if state.secure_cookies { OIDC_COOKIE_SECURE } else { OIDC_COOKIE_PLAIN }
}

/// A `Set-Cookie` value with chorus's attributes: host-only, `HttpOnly`, `SameSite=Lax` (the IdP's
/// redirect back is a top-level GET, which Lax allows), `Secure` unless `--insecure-cookies`.
/// `max_age_s = 0` deletes the cookie.
fn set_cookie(state: &ApiState, name: &str, value: &str, max_age_s: i64) -> Option<HeaderValue> {
    let secure = if state.secure_cookies { "; Secure" } else { "" };
    let v = format!("{name}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age_s}{secure}");
    HeaderValue::from_str(&v).inspect_err(|e| warn!(error = %e, "could not build a cookie")).ok()
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LoginStart {
    /// Where to go after signing in: a same-origin path such as `/pair?code=ABCD-EFGH`. Anything
    /// else (another host, a scheme, `//…`, a backslash) is ignored and the login ends on `/`.
    return_to: Option<String>,
}

/// Start a browser login at the identity provider; binds it to this browser with a short-lived
/// cookie holding the OIDC `state`.
#[utoipa::path(get, path = "/auth/oidc/login", tag = "auth", security(()), params(LoginStart),
    responses((status = 303, description = "to the identity provider; sets the login-binding cookie"),
        (status = 404, body = ErrorBody, description = "not an OIDC mode")))]
pub async fn oidc_login(State(state): State<Arc<ApiState>>, Query(start): Query<LoginStart>) -> Response {
    let oidc = match provider(&state).await {
        Ok(o) => o,
        Err(r) => return r,
    };
    let return_to = start.return_to.as_deref().and_then(|r| {
        let parsed = ReturnTo::parse(r);
        if parsed.is_none() {
            // Not echoed: it may be an attack link; the length is enough to recognise it.
            warn!(len = r.len(), "ignored a return_to that is not a same-origin path");
        }
        parsed
    });
    let (url, binding) = oidc.begin(return_to);
    match set_cookie(&state, oidc_cookie_name(&state), &binding, OIDC_COOKIE_MAX_AGE_S) {
        Some(c) => ([(header::SET_COOKIE, c)], Redirect::to(&url)).into_response(),
        None => ApiError::Internal.into_response(),
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct Callback {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

/// The OIDC provider, or the answer when this mode has none or it can't be reached yet.
async fn provider(state: &ApiState) -> Result<&chorus_auth::oidc::Oidc, Response> {
    let Some(oidc) = state.oidc() else { return Err(not_offered(state, LoginMethod::Oidc)) };
    oidc.get().await.map_err(|e| idp_unreachable(&e))
}

/// The identity provider can't be reached: chorus runs, its logins wait for the IdP.
fn idp_unreachable(e: &chorus_auth::oidc::OidcError) -> Response {
    warn!(error = %e, "an OIDC login while the identity provider can't be reached");
    let body = axum::Json(ErrorBody::new(
        "the sign-in service can't be reached right now; try again in a minute (apps already signed in keep working)"
            .to_owned(),
    ));
    (StatusCode::SERVICE_UNAVAILABLE, body).into_response()
}

/// The body of every failed OIDC login: what went wrong stays in the server log.
const FAILED: &str = "the login failed; start again at /auth/oidc/login (details in the server log)";

/// A refused OIDC login: a generic body (details only in the server log, never reflected).
fn oidc_refused(state: &ApiState, status: StatusCode, msg: &str) -> Response {
    let body = axum::Json(ErrorBody::new(msg.to_owned()));
    match set_cookie(state, oidc_cookie_name(state), "", 0) {
        Some(clear) => (status, [(header::SET_COOKIE, clear)], body).into_response(),
        None => (status, body).into_response(),
    }
}

/// Where the identity provider sends the browser back; sets the session cookie.
#[utoipa::path(get, path = "/auth/oidc/callback", tag = "auth", security(()), params(Callback),
    responses((status = 303, description = "logged in: session cookie set, redirect to the login's `return_to` or `/`"),
        (status = 400, body = ErrorBody, description = "missing code or state"),
        (status = 401, body = ErrorBody, description = "the login failed (refused by the IdP, expired, or started in another browser)"),
        (status = 403, body = ErrorBody, description = "this identity may not use chorus")))]
pub async fn oidc_callback(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Query(cb): Query<Callback>,
) -> Response {
    let oidc = match provider(&state).await {
        Ok(o) => o,
        Err(r) => return r,
    };
    if let Some(e) = cb.error {
        warn!(error = %e, description = cb.error_description.as_deref().unwrap_or(""), "the IdP refused a login");
        return oidc_refused(&state, StatusCode::UNAUTHORIZED, FAILED);
    }
    let (Some(code), Some(st)) = (cb.code, cb.state) else {
        return oidc_refused(&state, StatusCode::BAD_REQUEST, "missing code or state; start again at /auth/oidc/login");
    };
    let Login { identity, return_to } = match oidc.finish(&code, &st, cookie(&headers, oidc_cookie_name(&state))).await
    {
        Ok(l) => l,
        Err(e) => {
            warn!(error = %e, "OIDC login failed");
            return oidc_refused(&state, StatusCode::UNAUTHORIZED, FAILED);
        }
    };
    let user = match state.svc().accounts().resolve_oidc_user(&oidc.policy, &identity).await {
        Ok(r) => signed_in(&state, r).await,
        Err(e) => {
            warn!(error = %e, subject = %identity.subject, "OIDC identity refused");
            return oidc_refused(
                &state,
                StatusCode::FORBIDDEN,
                "this identity may not use chorus (details in the server log)",
            );
        }
    };
    let (Ok(session), Some(clear)) =
        (start_session(&state, &user, SessionMethod::Oidc).await, set_cookie(&state, oidc_cookie_name(&state), "", 0))
    else {
        return ApiError::Internal.into_response();
    };
    info!(user = %user.name, "logged in with OIDC");
    let mut resp = Redirect::to(return_to.as_ref().map_or("/", ReturnTo::as_str)).into_response();
    resp.headers_mut().append(header::SET_COOKIE, session);
    resp.headers_mut().append(header::SET_COOKIE, clear);
    resp
}

/// Carry out what a sign-in at the IdP changed; who signed in.
pub(crate) async fn signed_in(state: &ApiState, r: Resolved) -> UserRow {
    if r.changed {
        rights_changed(state, r.user.id, r.became_guest).await;
    }
    r.user
}

/// Somebody's rights are other ones now. A new guest's queue holds the library's songs, which may play
/// nothing for them any more; open event sockets look at their rights again.
pub(crate) async fn rights_changed(state: &ApiState, user: UserId, became_guest: bool) {
    if became_guest && crate::queue::empty(state, user).await.is_err() {
        warn!(user = user.raw(), "could not empty a new guest's queue");
    }
    state.logouts.send_modify(|n| *n += 1);
}

pub(crate) async fn start_session(
    state: &ApiState,
    user: &UserRow,
    method: SessionMethod,
) -> Result<HeaderValue, ApiError> {
    let fail = |e: &dyn std::fmt::Display| {
        warn!(error = %e, "could not create a session");
        ApiError::Internal
    };
    let (token, hash) = new_session_token().map_err(|e| fail(&e))?;
    state
        .svc()
        .accounts()
        .create_session(&hash, user.id, method, now_ms() + SESSION_TTL_MS)
        .await
        .map_err(|e| fail(&e))?;
    set_cookie(state, state.cookie_name(), token.expose(), SESSION_TTL_MS / 1000).ok_or(ApiError::Internal)
}

/// End the browser session (idempotent). Open event sockets of that session close at once.
#[utoipa::path(post, path = "/auth/logout", tag = "auth", security(()), responses((status = 204)))]
pub async fn logout(State(state): State<Arc<ApiState>>, headers: HeaderMap) -> Response {
    if let Some(token) = cookie(&headers, state.cookie_name()) {
        let hash = hash_api_key(token);
        match state.svc().accounts().delete_session(&hash).await {
            // Wake every event socket to re-check its credentials (the session is gone now).
            Ok(()) => state.logouts.send_modify(|n| *n += 1),
            Err(e) => warn!(error = %e, "could not delete a session at logout"),
        }
    }
    match set_cookie(&state, state.cookie_name(), "", 0) {
        Some(v) => ([(header::SET_COOKIE, v)], StatusCode::NO_CONTENT).into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    }
}

/// Check a password login (mode `local` only): the user, or why not.
async fn check_password(
    state: &ApiState,
    username: &str,
    password: &str,
    client: ClientAddr,
) -> Result<UserRow, Response> {
    let Some(logins) = state.deployment.passwords() else { return Err(not_offered(state, LoginMethod::Password)) };
    match state.svc().accounts().password_login(logins, username.trim(), password, client.0).await {
        Ok(Ok(user)) => Ok(user),
        Ok(Err(LoginRefusal::WrongCredentials)) => {
            info!(client = ?client.0, "password login refused");
            Err(ApiError::WrongCredentials.into_response())
        }
        Ok(Err(LoginRefusal::Disabled)) => {
            info!(client = ?client.0, user = %username.trim(), "password login of a disabled user refused");
            Err(ApiError::NotAllowed("this account is disabled; ask an admin").into_response())
        }
        Ok(Err(LoginRefusal::TooManyAttempts(wait))) => {
            warn!(client = ?client.0, "password login rate-limited");
            Err(ApiError::TooManyAttempts(wait).into_response())
        }
        Err(e) => {
            warn!(error = %e, "password login failed");
            Err(ApiError::Internal.into_response())
        }
    }
}

/// Sign the browser in with a password (mode `local` only); sets the session cookie.
#[utoipa::path(post, path = "/auth/login", tag = "auth", security(()), request_body = PasswordLogin,
    responses((status = 204, description = "signed in: session cookie set"),
        (status = 401, body = ErrorBody, description = "wrong username or password"),
        (status = 404, body = ErrorBody, description = "not mode `local`"),
        (status = 429, body = ErrorBody, description = "too many failed attempts; see `Retry-After`")))]
pub async fn password_login(
    State(state): State<Arc<ApiState>>,
    client: ClientAddr,
    Json(req): Json<PasswordLogin>,
) -> Response {
    let user = match check_password(&state, &req.username, &req.password, client).await {
        Ok(u) => u,
        Err(r) => return r,
    };
    match start_session(&state, &user, SessionMethod::Password).await {
        Ok(cookie) => {
            info!(user = %user.name, "logged in with a password");
            ([(header::SET_COOKIE, cookie)], StatusCode::NO_CONTENT).into_response()
        }
        Err(e) => e.into_response(),
    }
}

/// The body for a device just registered (every login path that issues a key uses this).
pub(crate) fn new_device_key(key: &chorus_auth::ServerKey, new: &chorus_auth::NewDevice) -> NewDeviceKey {
    let d = &new.device;
    NewDeviceKey {
        device_id: d.uid,
        device_name: d.name.clone(),
        kind: d.kind,
        scopes: d.scopes.clone(),
        api_key: new.api_key.expose().clone(),
        app_password: d.legacy_login.then(|| app_password(key, d).expose().clone()),
    }
}

/// Exchange a username and password for a new device API key (mode `local` only). For the TUI
/// and apps; the key works in every mode afterwards and is revoked like any device.
#[utoipa::path(post, path = "/api/auth/token", tag = "auth", security(()), request_body = TokenRequest,
    responses((status = 201, body = NewDeviceKey),
        (status = 400, body = ErrorBody, description = "a blank or too long device name"),
        (status = 401, body = ErrorBody, description = "wrong username or password"),
        (status = 404, body = ErrorBody, description = "not mode `local`"),
        (status = 409, body = ErrorBody, description = "this user already has devices by that name, up to \"(9)\""),
        (status = 429, body = ErrorBody, description = "too many failed attempts; see `Retry-After`")))]
pub async fn token(State(state): State<Arc<ApiState>>, client: ClientAddr, Json(req): Json<TokenRequest>) -> Response {
    let user = match check_password(&state, &req.username, &req.password, client).await {
        Ok(u) => u,
        Err(r) => return r,
    };
    let new = match state.svc().accounts().register_device_asking(&user, &req.device_name, req.kind, req.admin).await {
        Ok(n) => n,
        Err(e @ AuthError::DeviceName(_)) => return ApiError::Invalid(e.to_string()).into_response(),
        Err(e @ AuthError::DeviceNameTaken(_)) => return ApiError::Conflict(e.to_string()).into_response(),
        Err(e) => {
            warn!(error = %e, "could not register a device");
            return ApiError::Internal.into_response();
        }
    };
    let d = &new.device;
    let admin = d.scopes.contains(&chorus_domain::scope::Scope::Admin);
    info!(user = %user.name, device = d.id.raw(), kind = %d.kind, admin, "device registered with a password");
    (StatusCode::CREATED, Json(new_device_key(&state.key, &new))).into_response()
}
