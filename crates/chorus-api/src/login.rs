//! Human logins (`/auth/*`) and the description of what this server offers
//! (`GET /api/auth/methods`). Which routes answer is decided by the deployment mode
//! ([`crate::mode`]); the others say 404 and name the mode.
//!
//! * OIDC: `GET /auth/oidc/login` → the IdP → `GET /auth/oidc/callback` → a session cookie →
//!   redirect to `/`.
//! * `POST /auth/logout` deletes the session (every mode).

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use chorus_auth::oidc::resolve_user;
use chorus_auth::{SESSION_TTL_MS, hash_api_key, new_session_token};
use chorus_store::UserRow;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};
use utoipa::{IntoParams, ToSchema};

use crate::mode::{AuthMode, LoginMethod};
use crate::{ApiError, ApiState, ErrorBody, cookie, now_ms};

/// What this server offers for signing in, so a client can pick without guessing.
#[derive(Debug, Serialize, ToSchema)]
pub struct AuthMethods {
    pub mode: AuthMode,
    /// The human logins, in order of preference.
    pub methods: Vec<LoginMethod>,
    /// A browser without a session should go straight to `GET /auth/oidc/login` (no chorus login
    /// page in this mode).
    pub redirect_to_idp: bool,
}

/// The deployment mode and its login methods. Public: a client asks this before it has any
/// credential. Device API keys, Subsonic app passwords and signed URLs work in every mode.
#[utoipa::path(get, path = "/api/auth/methods", tag = "auth", security(()),
    responses((status = 200, body = AuthMethods)))]
pub async fn methods(State(state): State<Arc<ApiState>>) -> axum::Json<AuthMethods> {
    let mode = state.deployment.mode();
    axum::Json(AuthMethods { mode, methods: mode.login_methods().to_vec(), redirect_to_idp: mode.redirects_to_idp() })
}

/// A login route this mode doesn't offer: 404 with the mode named, so the client can ask
/// `/api/auth/methods` what it does offer.
fn not_offered(state: &ApiState, method: LoginMethod) -> Response {
    let why = format!(
        "{method} login is not available in auth mode `{}`; see GET /api/auth/methods",
        state.deployment.mode()
    );
    (StatusCode::NOT_FOUND, axum::Json(ErrorBody { error: why })).into_response()
}

/// Start a browser login at the identity provider.
#[utoipa::path(get, path = "/auth/oidc/login", tag = "auth", security(()),
    responses((status = 303, description = "to the identity provider"), (status = 404, body = ErrorBody, description = "not an OIDC mode")))]
pub async fn oidc_login(State(state): State<Arc<ApiState>>) -> Response {
    match state.oidc() {
        Some(o) => Redirect::to(&o.begin()).into_response(),
        None => not_offered(&state, LoginMethod::Oidc),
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

/// Where the identity provider sends the browser back; sets the session cookie.
#[utoipa::path(get, path = "/auth/oidc/callback", tag = "auth", security(()), params(Callback),
    responses((status = 303, description = "logged in: session cookie set, redirect to `/`"),
        (status = 400, description = "missing code or state"), (status = 401, description = "the IdP refused"),
        (status = 403, description = "this identity may not use chorus")))]
pub async fn oidc_callback(State(state): State<Arc<ApiState>>, Query(cb): Query<Callback>) -> Response {
    let Some(oidc) = state.oidc() else { return not_offered(&state, LoginMethod::Oidc) };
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

pub(crate) async fn start_session(state: &ApiState, user: &UserRow) -> Result<HeaderValue, ApiError> {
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
pub async fn logout(State(state): State<Arc<ApiState>>, headers: HeaderMap) -> Response {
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
