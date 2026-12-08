//! Device logins over HTTP, each ending in a device API key returned exactly once (owner
//! decision: no access/refresh tokens). Design and failure modes: docs/design/AUTH.md §"Device
//! pairing" and §"IdP device flow".
//!
//! **Native pairing** (RFC 8628's shape, served by chorusd, works in every deployment mode):
//! * `POST /api/auth/device/start` (no credentials, rate-limited per client address) → device code,
//!   user code;
//! * the person opens `/pair?code=…` while signed in and calls `pending`, then `approve` or `deny`.
//!   The approver must be a **person**: a session or the trusted proxy's user, never a device key
//!   (a stolen key must not be able to mint more keys);
//! * the device polls `POST /api/auth/device/token`: RFC 8628 errors until decided, then its key.
//!
//! **IdP device flow** (oidc modes): the client runs the device grant at the IdP itself and posts
//! the ID token to `POST /api/auth/oidc/device-exchange` (verified in `chorus_auth::device_flow`).
//!
//! `GET /api/auth/methods` (`device_login`) tells a client which of the two it can use.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use chorus_auth::device_flow::DeviceTokens;
use chorus_auth::oidc::{OidcError, OidcPolicy, resolve_user};
use chorus_auth::pairing::{PairingError, Pairings, PendingInfo, Poll, Timing, device_name_ok};
use chorus_auth::{AuthError, register_device};
use chorus_domain::device::DeviceKind;
use chorus_domain::id::UserId;
use chorus_domain::scope::LibraryScope;
use chorus_store::UserRow;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};
use utoipa::ToSchema;

use crate::client_addr::ClientAddr;
use crate::login::NewDeviceKey;
use crate::{ApiState, Authed, ErrorBody, Principal};

/// Starts allowed per client address ([`ClientAddr`]) per minute. Behind a reverse proxy that
/// isn't in `--forwarded-for-from`, every request has the proxy's address, so this becomes one
/// shared budget (the request cap still bounds memory).
const STARTS: Budget = Budget { max: 10, window: Duration::from_secs(60) };
/// Wrong user codes a signed-in person may enter per 10 minutes. Short codes (Plex's 4, Jellyfin
/// Quick Connect's 6 characters) need such a limit; ours have 2^34.6 values, but guessing should
/// still not be free: approving a stranger's code would log *their* device into *your* account.
const WRONG_CODES: Budget = Budget { max: 10, window: Duration::from_secs(600) };
/// Bound on each limiter's table.
const LIMITER_MAX: usize = 10_000;
/// The scopes requested at the IdP in the device flow (the same as the browser login).
const IDP_SCOPES: &str = "openid profile groups";

/// The IdP device flow's server half: the token verifier and the browser login's user policy.
#[derive(Debug)]
pub struct IdpDevice {
    pub tokens: DeviceTokens,
    pub policy: OidcPolicy,
}

/// Device-login state: pending pairings, the start limiter, and the IdP device flow if configured.
#[derive(Debug)]
pub struct DeviceLogin {
    pairings: Pairings,
    starts: Limiter<Option<IpAddr>>,
    wrong_codes: Limiter<UserId>,
    /// chorus's public base URL; the approval page is `<public_url>/pair`. `None`: a relative
    /// `/pair`, which the client resolves against the URL it called.
    public_url: Option<String>,
    idp: Option<IdpDevice>,
}

impl DeviceLogin {
    pub fn new(public_url: Option<String>, idp: Option<IdpDevice>) -> Self {
        Self::with_timing(public_url, idp, Timing::default())
    }

    pub fn with_timing(public_url: Option<String>, idp: Option<IdpDevice>, timing: Timing) -> Self {
        Self {
            pairings: Pairings::new(timing),
            starts: Limiter::new(STARTS),
            wrong_codes: Limiter::new(WRONG_CODES),
            public_url: public_url.map(|u| u.trim_end_matches('/').to_owned()),
            idp,
        }
    }

    /// What a client can use to log in as a device (part of `GET /api/auth/methods`).
    pub fn methods(&self) -> DeviceLoginMethods {
        DeviceLoginMethods {
            pairing: true,
            idp_device: self.idp.as_ref().map(|i| IdpDeviceInfo {
                issuer: i.tokens.issuer().to_owned(),
                client_id: i.tokens.client_id().to_owned(),
                scopes: IDP_SCOPES.to_owned(),
            }),
        }
    }
}

/// At most `max` events per `window`.
#[derive(Debug, Clone, Copy)]
struct Budget {
    max: u32,
    window: Duration,
}

/// A fixed-window event counter per key (a client address, a user).
#[derive(Debug)]
struct Limiter<K> {
    budget: Budget,
    counts: Mutex<HashMap<K, (Instant, u32)>>,
}

impl<K: std::hash::Hash + Eq + Copy> Limiter<K> {
    fn new(budget: Budget) -> Self {
        Self { budget, counts: Mutex::new(HashMap::new()) }
    }

    /// The events `key` has in its current window.
    fn count(&self, map: &HashMap<K, (Instant, u32)>, key: K, now: Instant) -> u32 {
        map.get(&key)
            .filter(|(start, _)| now.saturating_duration_since(*start) < self.budget.window)
            .map_or(0, |(_, n)| *n)
    }

    /// Whether `key` has used up its budget.
    fn exhausted(&self, key: K, now: Instant) -> bool {
        let map = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        self.count(&map, key, now) >= self.budget.max
    }

    /// Count one event for `key`; `false` if it is over budget. A full table refuses new keys
    /// (fail closed: a flood of addresses can't buy fresh budgets).
    fn hit(&self, key: K, now: Instant) -> bool {
        let mut map = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        if map.len() >= LIMITER_MAX {
            let window = self.budget.window;
            map.retain(|_, (start, _)| now.saturating_duration_since(*start) < window);
        }
        let n = self.count(&map, key, now);
        if n == 0 && map.len() >= LIMITER_MAX {
            return false;
        }
        let start = if n == 0 { now } else { map.get(&key).map_or(now, |e| e.0) };
        map.insert(key, (start, n + 1));
        n < self.budget.max
    }
}

/// Which device logins this server offers.
#[derive(Debug, Serialize, ToSchema)]
pub struct DeviceLoginMethods {
    /// Native pairing (`/api/auth/device/*`): always on.
    pub pairing: bool,
    /// The IdP device flow, when an IdP is configured.
    pub idp_device: Option<IdpDeviceInfo>,
}

/// Where and as whom to run the device grant at the IdP.
#[derive(Debug, Serialize, ToSchema)]
pub struct IdpDeviceInfo {
    /// Discover the IdP at `<issuer>/.well-known/openid-configuration`.
    pub issuer: String,
    /// The public client to run the device grant as.
    pub client_id: String,
    pub scopes: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DeviceStart {
    /// A name the person approving will recognise ("chorus TUI on laptop").
    pub device_name: String,
    pub kind: DeviceKind,
}

/// RFC 8628 §3.2's device authorization response.
#[derive(Debug, Serialize, ToSchema)]
pub struct DeviceStarted {
    /// The secret to poll with. Keep it; never show it.
    pub device_code: String,
    /// What the person types on the approval page, `XXXX-XXXX`.
    pub user_code: String,
    pub verification_uri: String,
    /// The approval page with the code filled in (for a QR code or a click).
    pub verification_uri_complete: String,
    /// Seconds until the request expires.
    pub expires_in: u64,
    /// Seconds to wait between polls.
    pub interval: u64,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UserCodeBody {
    pub user_code: String,
}

/// A pairing waiting for a decision.
#[derive(Debug, Serialize, ToSchema)]
pub struct PendingPairing {
    pub user_code: String,
    pub device_name: String,
    pub kind: DeviceKind,
    /// The address the device asked from (the proxy's, behind a reverse proxy). Check it is yours.
    pub requested_from: Option<String>,
    /// Seconds since the device asked.
    pub age: u64,
    pub expires_in: u64,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DeviceTokenRequest {
    pub device_code: String,
}

/// RFC 8628 §3.5 error codes (plus RFC 6749's `invalid_grant` for an unknown device code).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeviceGrantError {
    AuthorizationPending,
    SlowDown,
    AccessDenied,
    ExpiredToken,
    InvalidGrant,
}

/// 400 from the token endpoint, in RFC 8628's shape.
#[derive(Debug, Serialize, ToSchema)]
pub struct DeviceTokenRefusal {
    pub error: DeviceGrantError,
    pub error_description: String,
    /// With `slow_down`: the interval (seconds) to keep from now on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interval: Option<u64>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DeviceExchange {
    /// The ID token the IdP issued to the device client.
    pub id_token: String,
    pub device_name: String,
    pub kind: DeviceKind,
}

fn refuse(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(ErrorBody { error: msg.into() })).into_response()
}

fn internal(e: &dyn std::fmt::Display) -> Response {
    warn!(error = %e, "device login failed");
    refuse(StatusCode::INTERNAL_SERVER_ERROR, "internal error; see the server log")
}

/// Start a pairing (RFC 8628 §3.1–3.2). No credentials; rate-limited per client address.
#[utoipa::path(post, path = "/api/auth/device/start", tag = "auth", security(()), request_body = DeviceStart,
    responses((status = 200, body = DeviceStarted), (status = 400, body = ErrorBody),
        (status = 429, description = "too many pairings from this address; wait a minute", body = ErrorBody)))]
pub(crate) async fn device_start(
    State(state): State<Arc<ApiState>>,
    ClientAddr(client): ClientAddr,
    Json(body): Json<DeviceStart>,
) -> Response {
    let dl = &state.device_login;
    if !dl.starts.hit(client, Instant::now()) {
        return refuse(StatusCode::TOO_MANY_REQUESTS, "too many pairings from this address; wait a minute");
    }
    let started = match dl.pairings.start(&body.device_name, body.kind, client) {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => return refuse(StatusCode::BAD_REQUEST, e.to_string()),
        Err(e) => return internal(&e),
    };
    let page = format!("{}/pair", dl.public_url.as_deref().unwrap_or(""));
    let user_code = started.user_code.to_string();
    Json(DeviceStarted {
        device_code: started.device_code.expose().clone(),
        verification_uri_complete: format!("{page}?code={user_code}"),
        verification_uri: page,
        user_code,
        expires_in: started.expires_in.as_secs(),
        interval: started.interval.as_secs(),
    })
    .into_response()
}

/// The person approving: a session or the trusted proxy's user. A device key is refused (a stolen
/// key must not mint more keys), and so is a cross-site request.
fn approver(auth: &Authed<LibraryScope>, headers: &HeaderMap) -> Result<UserRow, Response> {
    if headers.get("sec-fetch-site").is_some_and(|v| v.as_bytes() == b"cross-site") {
        return Err(refuse(StatusCode::FORBIDDEN, "pairings are approved from chorus's own pages only"));
    }
    match &auth.principal {
        Principal::Session(u) | Principal::Proxy(u) => Ok(u.clone()),
        Principal::Device(_) => Err(refuse(
            StatusCode::FORBIDDEN,
            "a device key can't approve pairings; sign in in a browser and open /pair",
        )),
    }
}

fn pending_dto(code: &str, info: PendingInfo) -> PendingPairing {
    PendingPairing {
        user_code: code.to_owned(),
        device_name: info.device_name,
        kind: info.kind,
        requested_from: info.requested_from.map(|ip| ip.to_string()),
        age: info.age.as_secs(),
        expires_in: info.expires_in.as_secs(),
    }
}

fn pairing_refusal(e: &PairingError) -> Response {
    let status = match e {
        PairingError::UnknownCode => StatusCode::NOT_FOUND,
        PairingError::AlreadyDecided => StatusCode::CONFLICT,
        PairingError::BadName => StatusCode::BAD_REQUEST,
    };
    refuse(status, e.to_string())
}

/// What the pairing behind a user code asks for (shown before approving).
#[utoipa::path(post, path = "/api/auth/device/pending", tag = "auth", request_body = UserCodeBody,
    security(("session" = [])),
    responses((status = 200, body = PendingPairing), (status = 401, body = ErrorBody),
        (status = 403, description = "a device key, or a cross-site request", body = ErrorBody),
        (status = 404, description = "no such pending code", body = ErrorBody),
        (status = 409, description = "already decided", body = ErrorBody),
        (status = 429, description = "too many wrong codes", body = ErrorBody)))]
pub(crate) async fn device_pending(
    State(state): State<Arc<ApiState>>,
    auth: Authed<LibraryScope>,
    headers: HeaderMap,
    Json(body): Json<UserCodeBody>,
) -> Response {
    let user = match approver(&auth, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let dl = &state.device_login;
    if let Some(r) = guessing(dl, &user) {
        return r;
    }
    match counted(dl, &user, dl.pairings.lookup(&body.user_code)) {
        Ok(info) => Json(pending_dto(&body.user_code, info)).into_response(),
        Err(r) => r,
    }
}

/// 429 when this person has entered too many wrong codes lately.
fn guessing(dl: &DeviceLogin, user: &UserRow) -> Option<Response> {
    dl.wrong_codes.exhausted(user.id, Instant::now()).then(|| {
        refuse(StatusCode::TOO_MANY_REQUESTS, "too many wrong codes; wait 10 minutes and check the code on the device")
    })
}

/// A lookup or decision result; an unknown code counts against the person's wrong-code budget.
fn counted(dl: &DeviceLogin, user: &UserRow, r: Result<PendingInfo, PairingError>) -> Result<PendingInfo, Response> {
    r.map_err(|e| {
        if e == PairingError::UnknownCode {
            dl.wrong_codes.hit(user.id, Instant::now());
        }
        pairing_refusal(&e)
    })
}

/// Approve a pairing: the device's next poll receives an API key for the signed-in user.
#[utoipa::path(post, path = "/api/auth/device/approve", tag = "auth", request_body = UserCodeBody,
    security(("session" = [])),
    responses((status = 200, body = PendingPairing), (status = 401, body = ErrorBody),
        (status = 403, description = "a device key, or a cross-site request", body = ErrorBody),
        (status = 404, body = ErrorBody), (status = 409, body = ErrorBody), (status = 429, body = ErrorBody)))]
pub(crate) async fn device_approve(
    State(state): State<Arc<ApiState>>,
    auth: Authed<LibraryScope>,
    headers: HeaderMap,
    Json(body): Json<UserCodeBody>,
) -> Response {
    decide(&state, &auth, &headers, &body.user_code, true)
}

/// Deny a pairing: the device's next poll gets `access_denied`.
#[utoipa::path(post, path = "/api/auth/device/deny", tag = "auth", request_body = UserCodeBody,
    security(("session" = [])),
    responses((status = 200, body = PendingPairing), (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody), (status = 409, body = ErrorBody),
        (status = 429, body = ErrorBody)))]
pub(crate) async fn device_deny(
    State(state): State<Arc<ApiState>>,
    auth: Authed<LibraryScope>,
    headers: HeaderMap,
    Json(body): Json<UserCodeBody>,
) -> Response {
    decide(&state, &auth, &headers, &body.user_code, false)
}

fn decide(state: &ApiState, auth: &Authed<LibraryScope>, headers: &HeaderMap, code: &str, approve: bool) -> Response {
    let user = match approver(auth, headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let dl = &state.device_login;
    if let Some(r) = guessing(dl, &user) {
        return r;
    }
    match counted(dl, &user, dl.pairings.decide(code, approve.then_some(user.clone()))) {
        Ok(info) => {
            let from = info.requested_from.map(|ip| ip.to_string()).unwrap_or_default();
            info!(user = %user.name, device = %info.device_name, kind = %info.kind, %from, approve, "pairing decided");
            Json(pending_dto(code, info)).into_response()
        }
        Err(r) => r,
    }
}

fn grant_error(error: DeviceGrantError, interval: Option<Duration>) -> Response {
    let error_description = match error {
        DeviceGrantError::AuthorizationPending => "waiting for someone to approve the code at /pair",
        DeviceGrantError::SlowDown => "polling too fast; keep the new interval",
        DeviceGrantError::AccessDenied => "the pairing was denied",
        DeviceGrantError::ExpiredToken => "the pairing expired; start again",
        DeviceGrantError::InvalidGrant => "unknown device code (never issued, already used, or long expired)",
    };
    let body = DeviceTokenRefusal {
        error,
        error_description: error_description.to_owned(),
        interval: interval.map(|i| i.as_secs()),
    };
    (StatusCode::BAD_REQUEST, Json(body)).into_response()
}

/// Poll a pairing (RFC 8628 §3.4–3.5). Approved: the device is created and its key returned, once.
#[utoipa::path(post, path = "/api/auth/device/token", tag = "auth", security(()), request_body = DeviceTokenRequest,
    responses((status = 200, body = NewDeviceKey),
        (status = 400, description = "RFC 8628: authorization_pending, slow_down, access_denied, expired_token, invalid_grant",
            body = DeviceTokenRefusal)))]
pub(crate) async fn device_token(State(state): State<Arc<ApiState>>, Json(body): Json<DeviceTokenRequest>) -> Response {
    match state.device_login.pairings.poll(body.device_code.trim()) {
        Poll::Pending => grant_error(DeviceGrantError::AuthorizationPending, None),
        Poll::SlowDown { interval } => grant_error(DeviceGrantError::SlowDown, Some(interval)),
        Poll::Denied => grant_error(DeviceGrantError::AccessDenied, None),
        Poll::Expired => grant_error(DeviceGrantError::ExpiredToken, None),
        Poll::Unknown => grant_error(DeviceGrantError::InvalidGrant, None),
        Poll::Approved { user, device_name, kind } => issue(&state, &user, &device_name, kind, "pairing").await,
    }
}

/// Register the device and answer with its key (once). A name the user already has gets a
/// suffix (" (2)" …): the person approved a device, and a name clash must not waste that.
async fn issue(state: &ApiState, user: &UserRow, device_name: &str, kind: DeviceKind, via: &str) -> Response {
    let mut name = device_name.to_owned();
    for n in 2..=10 {
        match register_device(&state.store, user.id, &name, kind).await {
            Ok(new) => {
                info!(user = %user.name, device = %new.device.name, %kind, via, "device registered");
                return Json(NewDeviceKey::new(&state.key, &new)).into_response();
            }
            Err(AuthError::DeviceNameTaken(_)) => name = format!("{device_name} ({n})"),
            Err(e) => return internal(&e),
        }
    }
    refuse(StatusCode::CONFLICT, format!("this user already has devices named `{device_name}` up to (9); rename some"))
}

/// Trade an ID token from the IdP device flow for a device key. Audience = the device client id
/// (`--oidc-device-client-id`); no nonce (the device grant has none); at most 5 minutes old; each
/// token works once. The user is mapped like a browser login (allowed group, linking, admin group).
#[utoipa::path(post, path = "/api/auth/oidc/device-exchange", tag = "auth", security(()), request_body = DeviceExchange,
    responses((status = 200, body = NewDeviceKey), (status = 400, body = ErrorBody),
        (status = 401, description = "the ID token is invalid, too old or already used", body = ErrorBody),
        (status = 403, description = "this identity may not use chorus", body = ErrorBody),
        (status = 404, description = "no IdP device flow configured", body = ErrorBody)))]
pub(crate) async fn oidc_device_exchange(
    State(state): State<Arc<ApiState>>,
    Json(body): Json<DeviceExchange>,
) -> Response {
    let Some(idp) = &state.device_login.idp else {
        return refuse(StatusCode::NOT_FOUND, "the IdP device flow is not configured on this server (--oidc-issuer)");
    };
    let Some(name) = device_name_ok(&body.device_name) else {
        return refuse(StatusCode::BAD_REQUEST, PairingError::BadName.to_string());
    };
    let identity = match idp.tokens.verify(&body.id_token) {
        Ok(i) => i,
        Err(e) => {
            warn!(error = %e, "IdP device-flow token refused");
            return refuse(StatusCode::UNAUTHORIZED, e.to_string());
        }
    };
    match resolve_user(&state.store, &idp.policy, &identity).await {
        Ok(user) => issue(&state, &user, &name, body.kind, "idp-device-flow").await,
        Err(OidcError::Auth(e)) => internal(&e),
        Err(e) => refuse(StatusCode::FORBIDDEN, e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limiters_count_per_key_and_window() {
        let l = Limiter::new(STARTS);
        let t0 = Instant::now();
        let a = Some(IpAddr::from([10, 0, 0, 1]));
        let b = Some(IpAddr::from([10, 0, 0, 2]));
        for _ in 0..STARTS.max {
            assert!(l.hit(a, t0));
        }
        assert!(!l.hit(a, t0), "the 11th start in a minute");
        assert!(l.hit(b, t0), "another peer has its own budget");
        assert!(l.hit(a, t0 + STARTS.window), "a new window");
        let wrong = Limiter::new(WRONG_CODES);
        let u = UserId::from_raw(1);
        for _ in 0..WRONG_CODES.max {
            assert!(!wrong.exhausted(u, t0));
            wrong.hit(u, t0);
        }
        assert!(wrong.exhausted(u, t0 + Duration::from_secs(599)));
        assert!(!wrong.exhausted(u, t0 + WRONG_CODES.window));
    }
}
