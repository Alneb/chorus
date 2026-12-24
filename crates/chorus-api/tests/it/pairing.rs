//! Device logins over real HTTP: native pairing (RFC 8628 shape) and the IdP device flow's
//! ID-token exchange, each ending in a device key that works as a bearer on `/api/me`.

use crate::common;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chorus_api::client_addr::ForwardedFor;
use chorus_api::mode::Deployment;
use chorus_api::pairing::{DeviceLogin, IdpDevice};
use chorus_api::router;
use chorus_auth::device_flow::DeviceTokens;
use chorus_auth::device_flow::test_idp::{ISSUER, jwks, mint};
use chorus_auth::oidc::OidcPolicy;
use chorus_auth::pairing::Timing;
use chorus_auth::roles::RoleGroups;
use chorus_auth::{hash_api_key, new_api_key};
use chorus_domain::device::DeviceKind;
use chorus_domain::secret::Secret;
use chorus_store::{SessionMethod, Store, StoreOptions};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

const SESSION: &str = "chorus_session=owner-cookie";

struct Env {
    app: axum::Router,
    /// A device key of the owner (must not be able to approve pairings).
    device_key: String,
    _dir: tempfile::TempDir,
}

/// An app with one user `owner`, a browser session for it, and a device key.
async fn env(device_login: DeviceLogin) -> Env {
    env_behind(device_login, ForwardedFor::none()).await
}

/// [`env`] with these proxies' `X-Forwarded-For` believed.
async fn env_behind(device_login: DeviceLogin, forwarded_for: ForwardedFor) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
    let mut tx = store.write().await.unwrap();
    let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    tx.create_session(&hash_api_key("owner-cookie"), owner, SessionMethod::Oidc, i64::MAX).await.unwrap();
    let k = DeviceKind::ChorusApp;
    let d = tx.create_device(owner, "old phone", k, k.default_scopes(), false).await.unwrap();
    let (key, h) = new_api_key().unwrap();
    tx.add_api_key(d, &h).await.unwrap();
    tx.commit().await.unwrap();
    let mut state = common::state(store, dir.path(), Deployment::local(), false);
    state.device_login = device_login;
    state.forwarded_for = forwarded_for;
    Env { app: router(Arc::new(state)), device_key: key.expose().clone(), _dir: dir }
}

/// Polls may come as fast as the test likes (interval 0); requests live `ttl`.
fn fast(ttl: Duration) -> DeviceLogin {
    DeviceLogin::with_timing(Some("https://chorus.test/".into()), None, Timing { ttl, interval: Duration::ZERO })
}

async fn post(app: &axum::Router, path: &str, auth: Option<&str>, body: &Value) -> (StatusCode, Value) {
    let mut r = Request::post(path).header(header::CONTENT_TYPE, "application/json");
    match auth {
        Some(c) if c.starts_with("chk_") => r = r.header(header::AUTHORIZATION, format!("Bearer {c}")),
        Some(c) => r = r.header(header::COOKIE, c),
        None => {}
    }
    send(app, r.body(Body::from(body.to_string())).unwrap()).await
}

async fn send(app: &axum::Router, req: Request<Body>) -> (StatusCode, Value) {
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn me(app: &axum::Router, key: &str) -> (StatusCode, Value) {
    let req = Request::get("/api/me").header(header::AUTHORIZATION, format!("Bearer {key}")).body(Body::empty());
    send(app, req.unwrap()).await
}

async fn start(app: &axum::Router) -> Value {
    let body = json!({"device_name": "laptop TUI", "kind": "chorus_app"});
    let (st, started) = post(app, "/api/auth/device/start", None, &body).await;
    assert_eq!(st, StatusCode::OK, "{started}");
    started
}

async fn poll(app: &axum::Router, started: &Value) -> (StatusCode, Value) {
    post(app, "/api/auth/device/token", None, &json!({"device_code": started["device_code"]})).await
}

#[tokio::test]
async fn pairing_approved_by_a_session_yields_a_working_key_once() {
    let e = env(fast(Duration::from_secs(600))).await;
    let s = start(&e.app).await;
    let code = s["user_code"].as_str().unwrap();
    assert_eq!(code.len(), 9, "{s}");
    assert!(s["device_code"].as_str().unwrap().starts_with("chd_"));
    assert_eq!(s["verification_uri"], "https://chorus.test/pair");
    assert_eq!(s["verification_uri_complete"], format!("https://chorus.test/pair?code={code}"));
    assert_eq!((s["expires_in"].as_u64(), s["interval"].as_u64()), (Some(600), Some(0)));

    let (st, body) = poll(&e.app, &s).await;
    assert_eq!((st, body["error"].as_str()), (StatusCode::BAD_REQUEST, Some("authorization_pending")), "{body}");

    // The approval page first shows what asks; the code may be typed in lower case without the dash.
    let typed = code.replace('-', "").to_lowercase();
    let (st, body) = post(&e.app, "/api/auth/device/pending", Some(SESSION), &json!({"user_code": typed})).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!((body["device_name"].as_str(), body["kind"].as_str()), (Some("laptop TUI"), Some("chorus_app")));
    let (st, body) = post(&e.app, "/api/auth/device/approve", Some(SESSION), &json!({"user_code": code})).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    let (st, _) = post(&e.app, "/api/auth/device/deny", Some(SESSION), &json!({"user_code": code})).await;
    assert_eq!(st, StatusCode::CONFLICT, "no second decision");

    let (st, issued) = poll(&e.app, &s).await;
    assert_eq!(st, StatusCode::OK, "{issued}");
    assert_eq!((issued["device_name"].as_str(), issued["kind"].as_str()), (Some("laptop TUI"), Some("chorus_app")));
    let key = issued["api_key"].as_str().unwrap();
    let (st, who) = me(&e.app, key).await;
    assert_eq!(st, StatusCode::OK, "{who}");
    assert_eq!((who["via"].as_str(), who["device"].as_str()), (Some("device"), Some("laptop TUI")));

    let (st, body) = poll(&e.app, &s).await;
    assert_eq!((st, body["error"].as_str()), (StatusCode::BAD_REQUEST, Some("invalid_grant")), "one-shot: {body}");
}

/// Device names are unique per user; an approved pairing must not fail on a clash.
#[tokio::test]
async fn a_name_clash_gets_a_suffix_instead_of_failing() {
    let e = env(fast(Duration::from_secs(600))).await;
    let mut names = Vec::new();
    for _ in 0..2 {
        let s = start(&e.app).await;
        let (st, _) =
            post(&e.app, "/api/auth/device/approve", Some(SESSION), &json!({"user_code": s["user_code"]})).await;
        assert_eq!(st, StatusCode::OK);
        let (st, issued) = poll(&e.app, &s).await;
        assert_eq!(st, StatusCode::OK, "{issued}");
        names.push(issued["device_name"].as_str().unwrap().to_owned());
    }
    assert_eq!(names, ["laptop TUI", "laptop TUI (2)"]);
}

#[tokio::test]
async fn denied_and_expired_pairings_yield_no_key() {
    let e = env(fast(Duration::from_millis(300))).await;
    let s = start(&e.app).await;
    let (st, _) = post(&e.app, "/api/auth/device/deny", Some(SESSION), &json!({"user_code": s["user_code"]})).await;
    assert_eq!(st, StatusCode::OK);
    let (_, body) = poll(&e.app, &s).await;
    assert_eq!(body["error"], "access_denied", "{body}");

    let s = start(&e.app).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let (st, _) = post(&e.app, "/api/auth/device/approve", Some(SESSION), &json!({"user_code": s["user_code"]})).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "an expired code can't be approved");
    let (_, body) = poll(&e.app, &s).await;
    assert_eq!(body["error"], "expired_token", "{body}");
}

#[tokio::test]
async fn only_a_person_can_approve() {
    let e = env(fast(Duration::from_secs(600))).await;
    let s = start(&e.app).await;
    let code = json!({"user_code": s["user_code"]});
    let (st, body) = post(&e.app, "/api/auth/device/approve", Some(&e.device_key), &code).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "a device key: {body}");
    let (st, _) = post(&e.app, "/api/auth/device/approve", None, &code).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let cross = Request::post("/api/auth/device/approve")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::COOKIE, SESSION)
        .header("sec-fetch-site", "cross-site")
        .body(Body::from(code.to_string()))
        .unwrap();
    assert_eq!(send(&e.app, cross).await.0, StatusCode::FORBIDDEN, "cross-site");
    let (_, body) = poll(&e.app, &s).await;
    assert_eq!(body["error"], "authorization_pending", "still undecided: {body}");
}

#[tokio::test]
async fn the_approver_sees_where_the_request_came_from_and_cant_guess_codes() {
    use axum::extract::ConnectInfo;
    let e = env(fast(Duration::from_secs(600))).await;
    let peer: std::net::SocketAddr = "192.0.2.7:40000".parse().unwrap();
    let mut req = Request::post("/api/auth/device/start")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({"device_name": "tv", "kind": "chorus_app"}).to_string()))
        .unwrap();
    req.extensions_mut().insert(ConnectInfo(peer));
    let (st, s) = send(&e.app, req).await;
    assert_eq!(st, StatusCode::OK, "{s}");
    let (_, info) =
        post(&e.app, "/api/auth/device/pending", Some(SESSION), &json!({"user_code": s["user_code"]})).await;
    assert_eq!(info["requested_from"], "192.0.2.7", "{info}");

    // Ten wrong codes in ten minutes, then even the right one is refused for a while.
    for _ in 0..10 {
        let (st, _) = post(&e.app, "/api/auth/device/pending", Some(SESSION), &json!({"user_code": "BCDF-GHJK"})).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
    }
    let (st, _) = post(&e.app, "/api/auth/device/approve", Some(SESSION), &json!({"user_code": s["user_code"]})).await;
    assert_eq!(st, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn fast_polling_slows_down_and_starts_are_rate_limited() {
    let e = env(DeviceLogin::new(None, None)).await;
    let s = start(&e.app).await;
    assert_eq!(s["verification_uri"], "/pair", "no public URL: relative to the server");
    assert_eq!(poll(&e.app, &s).await.1["error"], "authorization_pending");
    let (_, body) = poll(&e.app, &s).await;
    assert_eq!((body["error"].as_str(), body["interval"].as_u64()), (Some("slow_down"), Some(10)), "{body}");
    // 10 starts a minute per peer: this test has made one.
    for _ in 0..9 {
        start(&e.app).await;
    }
    let again = json!({"device_name": "x", "kind": "chorus_app"});
    assert_eq!(post(&e.app, "/api/auth/device/start", None, &again).await.0, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn idp_device_flow_tokens_become_device_keys() {
    let idp = IdpDevice::ready(
        DeviceTokens::new(ISSUER, "chorus-tui", jwks()).unwrap(),
        OidcPolicy { allowed_group: Some("music".into()), link_existing: true, ..OidcPolicy::default() },
    );
    let e = env(DeviceLogin::new(None, Some(idp))).await;
    let (st, m) = send(&e.app, Request::get("/api/auth/methods").body(Body::empty()).unwrap()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(m["device_login"]["pairing"], true);
    assert_eq!(m["device_login"]["idp_device"]["issuer"], ISSUER);
    assert_eq!(m["device_login"]["idp_device"]["client_id"], "chorus-tui");

    let now = chrono::Utc::now();
    let exchange = |jwt: String| json!({"id_token": jwt, "device_name": "tui via IdP", "kind": "chorus_app"});
    let jwt = mint("chorus-tui", "sub-1", "owner", &["music"], now);
    let (st, issued) = post(&e.app, "/api/auth/oidc/device-exchange", None, &exchange(jwt.clone())).await;
    assert_eq!(st, StatusCode::OK, "{issued}");
    let (st, who) = me(&e.app, issued["api_key"].as_str().unwrap()).await;
    assert_eq!((st, who["device"].as_str()), (StatusCode::OK, Some("tui via IdP")));
    assert_eq!(who["user"], "owner", "linked to the existing account");

    let (st, body) = post(&e.app, "/api/auth/oidc/device-exchange", None, &exchange(jwt)).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "a replayed token: {body}");
    let browser_client = mint("chorus", "sub-1", "owner", &["music"], now);
    let (st, _) = post(&e.app, "/api/auth/oidc/device-exchange", None, &exchange(browser_client)).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "a token for another client");
    let stale = mint("chorus-tui", "sub-1", "owner", &["music"], now - chrono::TimeDelta::minutes(6));
    let (st, _) = post(&e.app, "/api/auth/oidc/device-exchange", None, &exchange(stale)).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "older than 5 minutes");
    let outsider = mint("chorus-tui", "sub-2", "guest", &[], now);
    let (st, _) = post(&e.app, "/api/auth/oidc/device-exchange", None, &exchange(outsider)).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "not in the allowed group");

    let plain = env(DeviceLogin::new(None, None)).await;
    let jwt = mint("chorus-tui", "sub-1", "owner", &["music"], now);
    let (st, _) = post(&plain.app, "/api/auth/oidc/device-exchange", None, &exchange(jwt)).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "no IdP configured");
    let (_, m) = send(&plain.app, Request::get("/api/auth/methods").body(Body::empty()).unwrap()).await;
    assert_eq!(m["device_login"]["idp_device"], Value::Null);
}

/// Authelia 4.39+ keeps the groups out of its ID tokens: the app's access token gets them from
/// userinfo, as the browser login does [G-379].
#[tokio::test]
async fn an_idp_device_login_learns_its_groups_from_userinfo() {
    let fake = common::fake_idp_with_tokens().await;
    let policy = OidcPolicy {
        allowed_group: Some("admin".into()),
        roles: RoleGroups { admin: Some("admin".into()), ..RoleGroups::default() },
        link_existing: true,
        sign_in_again: None,
    };
    let tokens = DeviceTokens::discover(&fake.issuer, "chorus-tui").await.unwrap();
    let e = env(DeviceLogin::new(None, Some(IdpDevice::ready(tokens, policy)))).await;
    let exchange = |sub: &str, access: Option<&str>| {
        // Each token is its own: the same one is taken only once.
        let at = chrono::Utc::now() - chrono::TimeDelta::seconds(if access.is_some() { 1 } else { 2 });
        let jwt = chorus_auth::device_flow::test_idp::mint_for(&fake.issuer, "chorus-tui", None, sub, "", &[], at);
        json!({"id_token": jwt, "access_token": access, "device_name": "tui", "kind": "chorus_app", "admin": true})
    };
    let path = "/api/auth/oidc/device-exchange";
    let (st, body) = post(&e.app, path, None, &exchange("sub-1", None)).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "nobody named the groups: {body}");
    let (st, body) = post(&e.app, path, None, &exchange("sub-2", Some("at"))).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "userinfo speaks of somebody else: {body}");
    let (st, issued) = post(&e.app, path, None, &exchange("sub-1", Some("at"))).await;
    assert_eq!(st, StatusCode::OK, "{issued}");
    assert!(issued["scopes"].as_array().unwrap().iter().any(|s| s == "admin"), "{issued}");
}

/// A new person who signs in on an app first is a guest under a guest group, as in the browser.
#[tokio::test]
async fn an_idp_device_login_makes_a_new_person_a_guest() {
    let roles = RoleGroups { member: Some("m".into()), guest: Some("g".into()), ..RoleGroups::default() };
    let policy = OidcPolicy { roles, ..OidcPolicy::default() };
    let idp = IdpDevice::ready(DeviceTokens::new(ISSUER, "chorus-tui", jwks()).unwrap(), policy);
    let e = env(DeviceLogin::new(None, Some(idp))).await;
    for (sub, name, groups, sees) in
        [("s-1", "friend", &[][..], StatusCode::FORBIDDEN), ("s-2", "sister", &["m"][..], StatusCode::OK)]
    {
        let body = json!({"id_token": mint("chorus-tui", sub, name, groups, chrono::Utc::now()),
            "device_name": "tui", "kind": "chorus_app"});
        let (st, issued) = post(&e.app, "/api/auth/oidc/device-exchange", None, &body).await;
        assert_eq!(st, StatusCode::OK, "{issued}");
        let key = format!("Bearer {}", issued["api_key"].as_str().unwrap());
        let list = Request::get("/api/library/release-groups").header(header::AUTHORIZATION, key);
        assert_eq!(send(&e.app, list.body(Body::empty()).unwrap()).await.0, sees, "{name}");
    }
}

/// Start a pairing from TCP peer `peer` with these `X-Forwarded-For` lines; the started body.
async fn start_via(app: &axum::Router, peer: &str, xff: &[&str]) -> (StatusCode, Value) {
    let mut r = Request::post("/api/auth/device/start").header(header::CONTENT_TYPE, "application/json");
    for line in xff {
        r = r.header("x-forwarded-for", *line);
    }
    let req = r.body(Body::from(json!({"device_name": "tv", "kind": "chorus_app"}).to_string())).unwrap();
    send(app, common::from_peer(req, peer)).await
}

async fn requested_from(app: &axum::Router, started: &Value) -> Value {
    let (_, info) =
        post(app, "/api/auth/device/pending", Some(SESSION), &json!({"user_code": started["user_code"]})).await;
    info["requested_from"].clone()
}

#[tokio::test]
async fn behind_a_trusted_proxy_the_client_address_comes_from_x_forwarded_for() {
    let proxy = ForwardedFor::new(["10.0.0.1".parse().unwrap()]).unwrap();
    let e = env_behind(fast(Duration::from_secs(600)), proxy).await;

    // nginx appended the real client to what the client sent.
    let (st, s) = start_via(&e.app, "10.0.0.1:443", &["1.1.1.1, 198.51.100.4"]).await;
    assert_eq!(st, StatusCode::OK, "{s}");
    assert_eq!(requested_from(&e.app, &s).await, "198.51.100.4", "the rightmost untrusted hop");

    // A direct client forging the header is shown as itself.
    let (_, s) = start_via(&e.app, "192.0.2.9:5000", &["198.51.100.5"]).await;
    assert_eq!(requested_from(&e.app, &s).await, "192.0.2.9", "untrusted peer: header ignored");

    // Garbage: the walk stops at the proxy.
    let (_, s) = start_via(&e.app, "10.0.0.1:443", &["not-an-ip"]).await;
    assert_eq!(requested_from(&e.app, &s).await, "10.0.0.1");

    // The start limit is per client, not one budget for everyone behind the proxy.
    for _ in 0..9 {
        assert_eq!(start_via(&e.app, "10.0.0.1:443", &["198.51.100.4"]).await.0, StatusCode::OK);
    }
    assert_eq!(start_via(&e.app, "10.0.0.1:443", &["198.51.100.4"]).await.0, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(start_via(&e.app, "10.0.0.1:443", &["198.51.100.6"]).await.0, StatusCode::OK, "another client");
}

#[tokio::test]
async fn an_app_gets_its_way_past_a_login_page_through_the_browser_only() {
    let e = env(DeviceLogin::new(None, None)).await;
    let key = "ab".repeat(32);
    let (st, _) = post(&e.app, "/api/auth/app-pass", Some(SESSION), &json!({"key": key})).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "no pass is set");

    let line = "X-Gate: token";
    let e = env(DeviceLogin::new(None, None).with_app_pass(Some(Secret::new(line.to_owned())))).await;
    let (st, _) = post(&e.app, "/api/auth/app-pass", None, &json!({"key": key})).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let (st, _) = post(&e.app, "/api/auth/app-pass", Some(SESSION), &json!({"key": "short"})).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, given) = post(&e.app, "/api/auth/app-pass", Some(SESSION), &json!({"key": key})).await;
    assert_eq!(st, StatusCode::OK, "{given}");
    assert!(!given.to_string().contains("token"), "sealed for the app: {given}");
}
