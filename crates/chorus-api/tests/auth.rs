//! The `Authed<S>` extractor over real HTTP: bearer device keys, session cookies, scopes, logout.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chorus_api::gate::Gate;
use chorus_api::{ApiState, router};
use chorus_auth::{ServerKey, hash_api_key, new_api_key};
use chorus_domain::device::DeviceKind;
use chorus_domain::path::LibRoot;
use chorus_services::transcode::Transcoder;
use chorus_store::{Store, StoreOptions};
use http_body_util::BodyExt;
use tower::ServiceExt;

/// An `ApiState` over `store` with a temp library root, transcoder and server key.
fn state(store: Store, dir: &std::path::Path, gate: Gate, secure_cookies: bool) -> ApiState {
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    ApiState {
        search: chorus_services::search::Search::empty(store.clone()),
        store,
        root: LibRoot::new(dir.join("lib")).unwrap(),
        transcoder: Transcoder::new("ffmpeg", dir.join("cache"), 1 << 20).unwrap(),
        key: ServerKey::load_or_create(&dir.join("server.key")).unwrap(),
        gate,
        oidc: None,
        connect: chorus_services::connect::Hub::new(),
        secure_cookies,
    }
}

async fn call(app: &axum::Router, req: Request<Body>) -> (StatusCode, String) {
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    (status, String::from_utf8(resp.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap())
}

#[tokio::test]
async fn bearer_keys_sessions_scopes_and_logout() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
    let mut tx = store.write().await.unwrap();
    let owner = tx.create_user("owner", true).await.unwrap();
    let k = DeviceKind::ChorusApp;
    let tui = tx.create_device(owner, "tui", k, k.default_scopes(), false).await.unwrap();
    let (tui_key, h) = new_api_key().unwrap();
    tx.add_api_key(tui, &h).await.unwrap();
    let s = DeviceKind::Scrobbler;
    let pano = tx.create_device(owner, "pano", s, s.default_scopes(), false).await.unwrap();
    let (pano_key, h) = new_api_key().unwrap();
    tx.add_api_key(pano, &h).await.unwrap();
    tx.create_session(&hash_api_key("cookie-token"), owner, "oidc", i64::MAX).await.unwrap();
    tx.commit().await.unwrap();
    let app = router(Arc::new(state(store, dir.path(), Gate::None, false)));

    let me = |auth: Option<String>, cookie: Option<&str>| {
        let mut r = Request::get("/api/me");
        if let Some(a) = auth {
            r = r.header(header::AUTHORIZATION, a);
        }
        if let Some(c) = cookie {
            r = r.header(header::COOKIE, c);
        }
        r.body(Body::empty()).unwrap()
    };

    let (st, body) = call(&app, me(None, None)).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "{body}");
    let (st, body) = call(&app, me(Some(format!("Bearer {}", tui_key.expose())), None)).await;
    assert_eq!(st, StatusCode::OK);
    assert!(body.contains(r#""via":"device""#) && body.contains(r#""device":"tui""#), "{body}");
    let (st, body) = call(&app, me(Some(format!("Bearer {}", pano_key.expose())), None)).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "a scrobbler has no `library` scope: {body}");
    let (st, _) = call(&app, me(Some("Bearer chk_wrong".into()), None)).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    let (st, body) = call(&app, me(None, Some("x=1; chorus_session=cookie-token"))).await;
    assert_eq!(st, StatusCode::OK);
    assert!(body.contains(r#""via":"session""#) && body.contains(r#""admin":true"#), "{body}");

    let out = Request::post("/auth/logout")
        .header(header::COOKIE, "chorus_session=cookie-token")
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(out).await.unwrap();
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    assert!(resp.headers()[header::SET_COOKIE].to_str().unwrap().contains("Max-Age=0"));
    let (st, _) = call(&app, me(None, Some("chorus_session=cookie-token"))).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "the session is gone after logout");

    let (st, body) = call(&app, Request::get("/auth/oidc/login").body(Body::empty()).unwrap()).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{body}");
}

#[tokio::test]
async fn a_bearer_request_marks_the_device_seen_at_most_once_a_minute() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
    let mut tx = store.write().await.unwrap();
    let owner = tx.create_user("owner", false).await.unwrap();
    let k = DeviceKind::ChorusApp;
    let tui = tx.create_device(owner, "tui", k, k.default_scopes(), false).await.unwrap();
    let (key, h) = new_api_key().unwrap();
    tx.add_api_key(tui, &h).await.unwrap();
    tx.commit().await.unwrap();
    let app = router(Arc::new(state(store.clone(), dir.path(), Gate::None, false)));
    let me = || {
        Request::get("/api/me").header(header::AUTHORIZATION, format!("Bearer {}", key.expose())).body(Body::empty())
    };
    let seen = || async { store.device(tui).await.unwrap().unwrap().last_seen_ms };

    assert_eq!(seen().await, None);
    assert_eq!(call(&app, me().unwrap()).await.0, StatusCode::OK);
    let first = seen().await.expect("the first request records last_seen_at");
    // A write now would store a later time; within the minute there must be none.
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    assert_eq!(call(&app, me().unwrap()).await.0, StatusCode::OK);
    assert_eq!(seen().await, Some(first), "a second request within a minute must not write");
}

#[tokio::test]
async fn the_authelia_gate_trusts_only_its_proxy() {
    use axum::extract::ConnectInfo;
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
    let mut tx = store.write().await.unwrap();
    tx.create_user("owner", false).await.unwrap();
    tx.commit().await.unwrap();
    let proxy: std::net::SocketAddr = "10.0.0.2:51000".parse().unwrap();
    let gate = Gate::Authelia { trusted_proxies: vec![proxy.ip()], admin_group: Some("admins".into()) };
    let app = router(Arc::new(state(store, dir.path(), gate, true)));

    let req = |peer: std::net::SocketAddr, user: &str| {
        let mut r = Request::get("/api/me")
            .header("remote-user", user)
            .header("remote-groups", "music,admins")
            .body(Body::empty())
            .unwrap();
        r.extensions_mut().insert(ConnectInfo(peer));
        r
    };
    let (st, body) = call(&app, req(proxy, "owner")).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert!(body.contains(r#""via":"proxy""#) && body.contains(r#""admin":true"#), "{body}");
    let (st, _) = call(&app, req("192.168.1.50:4000".parse().unwrap(), "owner")).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "a direct client forging Remote-User");
    let (st, _) = call(&app, req(proxy, "stranger")).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "the proxy can't create accounts");
}
