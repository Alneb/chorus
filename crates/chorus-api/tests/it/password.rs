//! Password login (`POST /auth/login`) and the token exchange (`POST /api/auth/token`) over HTTP:
//! only in mode `local`, rate-limited, and the issued key works like any device key.

use crate::common;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chorus_api::mode::{Deployment, ProxyTrust};
use chorus_api::router;
use chorus_auth::password::{LoginLimiter, PasswordLogins, hash_password};
use chorus_auth::roles::RoleGroups;
use chorus_store::Store;
use common::{call, from_peer, state, store};
use serde_json::{Value, json};
use tower::ServiceExt;

const PW: &str = "correct horse battery";

async fn store_with_owner(dir: &std::path::Path) -> Store {
    let store = store(dir).await;
    let mut tx = store.write().await.unwrap();
    let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), false).await.unwrap();
    tx.set_password_hash(owner, Some(&hash_password(PW).unwrap())).await.unwrap();
    tx.create_user(&chorus_domain::user::UserName::parse("keyonly").unwrap(), false).await.unwrap(); // no password at all
    tx.commit().await.unwrap();
    store
}

fn post(uri: &str, body: &Value) -> Request<Body> {
    let r = Request::post(uri).header(header::CONTENT_TYPE, "application/json").body(Body::from(body.to_string()));
    from_peer(r.unwrap(), "192.168.1.20:50000")
}

fn me(auth: (&'static str, String)) -> Request<Body> {
    Request::get("/api/me").header(auth.0, auth.1).body(Body::empty()).unwrap()
}

#[tokio::test]
async fn password_login_gives_a_session_and_token_gives_a_device_key() {
    let dir = tempfile::tempdir().unwrap();
    let app = router(Arc::new(state(store_with_owner(dir.path()).await, dir.path(), Deployment::local(), false)));

    let wrong = call(&app, post("/auth/login", &json!({"username": "owner", "password": "nope nope"}))).await;
    let unknown = call(&app, post("/auth/login", &json!({"username": "ghost", "password": "nope nope"}))).await;
    let no_pw = call(&app, post("/auth/login", &json!({"username": "keyonly", "password": "nope nope"}))).await;
    assert_eq!(wrong.0, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong, unknown, "an unknown user looks exactly like a wrong password");
    assert_eq!(wrong, no_pw, "so does a user without a password");

    let resp = app.clone().oneshot(post("/auth/login", &json!({"username": "owner", "password": PW}))).await.unwrap();
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    let cookie = resp.headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_owned();
    let (st, body) = call(&app, me(("cookie", cookie))).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert!(body.contains(r#""via":"session""#), "{body}");

    let req = json!({"username": "owner", "password": PW, "device_name": "TUI on the laptop", "kind": "chorus_app"});
    let (st, body) = call(&app, post("/api/auth/token", &req)).await;
    assert_eq!(st, StatusCode::CREATED, "{body}");
    let key: Value = serde_json::from_str(&body).unwrap();
    assert!(key["app_password"].is_null(), "a chorus app has no legacy login: {body}");
    let api_key = key["api_key"].as_str().unwrap().to_owned();
    let (st, body) = call(&app, me(("authorization", format!("Bearer {api_key}")))).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert!(body.contains(r#""device":"TUI on the laptop""#), "{body}");

    let (st, body) = call(&app, post("/api/auth/token", &req)).await;
    assert_eq!(st, StatusCode::CREATED, "the app installed again: {body}");
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["device_name"], "TUI on the laptop (2)");
    let sub = json!({"username": "owner", "password": PW, "device_name": "Symfonium", "kind": "subsonic_app"});
    let (st, body) = call(&app, post("/api/auth/token", &sub)).await;
    assert_eq!(st, StatusCode::CREATED, "{body}");
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["app_password"].as_str().unwrap().len(), 32);
    let blank = json!({"username": "owner", "password": PW, "device_name": "  ", "kind": "chorus_app"});
    assert_eq!(call(&app, post("/api/auth/token", &blank)).await.0, StatusCode::BAD_REQUEST);
    let wrong = json!({"username": "owner", "password": "nope nope", "device_name": "x", "kind": "chorus_app"});
    assert_eq!(call(&app, post("/api/auth/token", &wrong)).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn repeated_failures_are_rate_limited_per_username_and_peer() {
    let dir = tempfile::tempdir().unwrap();
    let logins = PasswordLogins::new(LoginLimiter::new(3, Duration::from_secs(600)));
    let app = router(Arc::new(state(store_with_owner(dir.path()).await, dir.path(), Deployment::Local(logins), false)));
    for _ in 0..3 {
        let (st, _) = call(&app, post("/auth/login", &json!({"username": "owner", "password": "guess guess"}))).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);
    }
    let resp = app.clone().oneshot(post("/auth/login", &json!({"username": "owner", "password": PW}))).await.unwrap();
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS, "locked, even with the right password");
    let wait: u64 = resp.headers()[header::RETRY_AFTER].to_str().unwrap().parse().unwrap();
    assert!((1..=600).contains(&wait), "Retry-After {wait}");
    // Another peer is a different key.
    let other = Request::post("/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({"username": "owner", "password": PW}).to_string()))
        .unwrap();
    assert_eq!(call(&app, from_peer(other, "192.168.1.99:1")).await.0, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn password_routes_answer_404_outside_local_mode() {
    let trust = ProxyTrust { trusted_proxies: vec!["10.0.0.2".parse().unwrap()], roles: RoleGroups::default() };
    for deployment in
        [Deployment::OidcGated(common::fake_oidc("http://127.0.0.1:4533").await.into()), Deployment::ProxyHeader(trust)]
    {
        let mode = deployment.mode();
        let dir = tempfile::tempdir().unwrap();
        let app = router(Arc::new(state(store_with_owner(dir.path()).await, dir.path(), deployment, false)));
        let (st, body) = call(&app, post("/auth/login", &json!({"username": "owner", "password": PW}))).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{mode}");
        assert!(body.contains(mode.as_str()), "the reason names the mode: {body}");
        let req = json!({"username": "owner", "password": PW, "device_name": "x", "kind": "chorus_app"});
        assert_eq!(call(&app, post("/api/auth/token", &req)).await.0, StatusCode::NOT_FOUND, "{mode}");
    }
}

#[tokio::test]
async fn behind_a_trusted_proxy_failures_count_per_forwarded_client() {
    let dir = tempfile::tempdir().unwrap();
    let logins = PasswordLogins::new(LoginLimiter::new(3, Duration::from_secs(600)));
    let mut st = state(store_with_owner(dir.path()).await, dir.path(), Deployment::Local(logins), false);
    st.forwarded_for = chorus_api::client_addr::ForwardedFor::new(["10.0.0.2".parse().unwrap()]).unwrap();
    let app = router(Arc::new(st));
    let via_proxy = |client: &str, password: &str| {
        let r = Request::post("/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-forwarded-for", client)
            .body(Body::from(json!({"username": "owner", "password": password}).to_string()))
            .unwrap();
        from_peer(r, "10.0.0.2:40000")
    };
    for _ in 0..3 {
        assert_eq!(call(&app, via_proxy("198.51.100.7", "guess guess")).await.0, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(call(&app, via_proxy("198.51.100.7", PW)).await.0, StatusCode::TOO_MANY_REQUESTS, "locked");
    assert_eq!(call(&app, via_proxy("198.51.100.8", PW)).await.0, StatusCode::NO_CONTENT, "another client behind it");
}
