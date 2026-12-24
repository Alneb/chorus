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

use crate::extract::Json;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chorus_auth::AuthError;
use chorus_auth::at_idp::AtIdp;
use chorus_auth::device_flow::DeviceTokens;
use chorus_auth::handover;
use chorus_auth::oidc::{OidcError, OidcPolicy};
use chorus_auth::pairing::{PairingError, Pairings, PendingInfo, Poll, Started, Timing, device_name_ok};
use chorus_domain::device::DeviceKind;
use chorus_domain::id::UserId;
use chorus_domain::secret::Secret;
use chorus_services::model::UserRow;
use chorus_wire::login::NewDeviceKey;
use chorus_wire::pairing::{
    AppPass, AppPassAsk, DeviceExchange, DeviceGrantError, DeviceLoginMethods, DeviceStart, DeviceStarted,
    DeviceTokenRefusal, DeviceTokenRequest, IdpDeviceInfo, PendingPairing, UserCodeBody,
};
use tracing::{error, info, warn};

use crate::accounts::Person;
use crate::client_addr::ClientAddr;
use crate::login::new_device_key;
use crate::{ApiState, ErrorBody};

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
    /// Named in `GET /api/auth/methods` without asking the IdP.
    pub issuer: String,
    pub client_id: String,
    /// The IdP's signing keys, fetched at first use (chorus starts while the IdP is down).
    pub tokens: Arc<AtIdp<DeviceTokens>>,
    pub policy: OidcPolicy,
}

impl IdpDevice {
    /// With keys already fetched (tests).
    pub fn ready(tokens: DeviceTokens, policy: OidcPolicy) -> Self {
        Self {
            issuer: tokens.issuer().to_owned(),
            client_id: tokens.client_id().to_owned(),
            tokens: Arc::new(AtIdp::ready("the device flow's keys", tokens)),
            policy,
        }
    }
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
    /// The headers that let an app past the login page in front of this server.
    app_pass: Option<Secret<String>>,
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
            app_pass: None,
        }
    }

    /// Give apps these headers (one `Name: value` to a line) when a signed-in person asks for them.
    #[must_use]
    pub fn with_app_pass(self, headers: Option<Secret<String>>) -> Self {
        Self { app_pass: headers, ..self }
    }

    /// Start a pairing asked for from `client`; `None` when that address asks too often. Every way to
    /// start one goes through here, so they share the limit.
    pub fn start(
        &self,
        name: &str,
        kind: DeviceKind,
        admin: bool,
        client: Option<IpAddr>,
    ) -> Result<Option<Result<Started, PairingError>>, AuthError> {
        if !self.starts.hit(client, Instant::now()) {
            return Ok(None);
        }
        self.pairings.start_asking(name, kind, admin, client).map(Some)
    }

    pub const fn pairings(&self) -> &Pairings {
        &self.pairings
    }

    /// What a client can use to log in as a device (part of `GET /api/auth/methods`).
    pub fn methods(&self) -> DeviceLoginMethods {
        DeviceLoginMethods {
            pairing: true,
            idp_device: self.idp.as_ref().map(|i| IdpDeviceInfo {
                issuer: i.issuer.clone(),
                client_id: i.client_id.clone(),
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

fn refuse(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(ErrorBody::new(msg.into()))).into_response()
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
    let started = match dl.start(&body.device_name, body.kind, body.admin, client) {
        Ok(None) => {
            return refuse(StatusCode::TOO_MANY_REQUESTS, "too many pairings from this address; wait a minute");
        }
        Ok(Some(Ok(s))) => s,
        Ok(Some(Err(e))) => return refuse(StatusCode::BAD_REQUEST, e.to_string()),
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
fn pending_dto(code: &str, info: PendingInfo) -> PendingPairing {
    PendingPairing {
        user_code: code.to_owned(),
        device_name: info.device_name,
        kind: info.kind,
        requested_from: info.requested_from.map(|ip| ip.to_string()),
        admin: info.admin,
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

/// The headers that let an app past the login page in front of this server, for the person's own app: the page
/// `/app-pass` asks, once they have signed in and said yes. They open that page's gate only; the app still signs in here.
#[utoipa::path(post, path = "/api/auth/app-pass", tag = "auth", request_body = AppPassAsk,
    security(("session" = [])),
    responses((status = 200, body = AppPass), (status = 400, description = "not a key", body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, description = "a device key, or a cross-site request", body = ErrorBody),
        (status = 404, description = "this server has none to give", body = ErrorBody)))]
pub(crate) async fn app_pass(
    State(state): State<Arc<ApiState>>,
    Person(user): Person,
    Json(body): Json<AppPassAsk>,
) -> Response {
    let Some(headers) = &state.device_login.app_pass else {
        return refuse(StatusCode::NOT_FOUND, "this server has no pass for apps");
    };
    let Some(key) = handover::key(&body.key) else {
        return refuse(StatusCode::BAD_REQUEST, "the app's key is 32 bytes in hex");
    };
    match handover::seal(key, headers) {
        Ok(sealed) => {
            info!(user = %user.name, "an app was given the way past the login page");
            ([(header::CACHE_CONTROL, "no-store")], Json(AppPass { sealed })).into_response()
        }
        Err(e) => {
            error!("sealing the pass for an app: {e}");
            refuse(StatusCode::INTERNAL_SERVER_ERROR, "the pass could not be made")
        }
    }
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
    Person(user): Person,
    Json(body): Json<UserCodeBody>,
) -> Response {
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
    Person(user): Person,
    Json(body): Json<UserCodeBody>,
) -> Response {
    decide(&state, &user, &body.user_code, true)
}

/// Deny a pairing: the device's next poll gets `access_denied`.
#[utoipa::path(post, path = "/api/auth/device/deny", tag = "auth", request_body = UserCodeBody,
    security(("session" = [])),
    responses((status = 200, body = PendingPairing), (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody), (status = 409, body = ErrorBody),
        (status = 429, body = ErrorBody)))]
pub(crate) async fn device_deny(
    State(state): State<Arc<ApiState>>,
    Person(user): Person,
    Json(body): Json<UserCodeBody>,
) -> Response {
    decide(&state, &user, &body.user_code, false)
}

/// A person (a browser session, never a device key) decides a pairing.
fn decide(state: &ApiState, user: &UserRow, code: &str, approve: bool) -> Response {
    let dl = &state.device_login;
    if let Some(r) = guessing(dl, user) {
        return r;
    }
    match counted(dl, user, dl.pairings.decide(code, approve.then_some(user.clone()))) {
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
        Poll::Approved { user, device_name, kind, admin } => {
            issue(&state, &user, &device_name, kind, admin, "pairing").await
        }
    }
}

/// Register the device and answer with its key (once).
pub(crate) async fn issue(
    state: &ApiState,
    user: &UserRow,
    device_name: &str,
    kind: DeviceKind,
    admin: bool,
    via: &str,
) -> Response {
    match state.svc().accounts().register_device_asking(user, device_name, kind, admin).await {
        Ok(new) => {
            let admin = new.device.scopes.contains(&chorus_domain::scope::Scope::Admin);
            info!(user = %user.name, device = %new.device.name, %kind, admin, via, "device registered");
            Json(new_device_key(&state.key, &new)).into_response()
        }
        Err(AuthError::DeviceNameTaken(_)) => refuse(
            StatusCode::CONFLICT,
            format!("this user already has devices named `{device_name}` up to (9); rename some"),
        ),
        Err(e) => internal(&e),
    }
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
    let tokens = match idp.tokens.get().await {
        Ok(t) => t,
        Err(e) => {
            warn!(error = %e, "an IdP device-flow exchange while the identity provider can't be reached");
            return refuse(
                StatusCode::SERVICE_UNAVAILABLE,
                "the sign-in service can't be reached right now; try again in a minute",
            );
        }
    };
    let identity = match tokens.identify(&body.id_token, body.access_token.as_deref(), &idp.policy).await {
        Ok(i) => i,
        Err(e) => {
            warn!(error = %e, "IdP device-flow token refused");
            return refuse(StatusCode::UNAUTHORIZED, e.to_string());
        }
    };
    match state.svc().accounts().resolve_oidc_user(&idp.policy, &identity).await {
        Ok(resolved) => {
            let user = crate::login::signed_in(&state, resolved).await;
            issue(&state, &user, &name, body.kind, body.admin, "idp-device-flow").await
        }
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
