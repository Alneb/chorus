//! The `Authed<S>` extractor over real HTTP: bearer device keys, session cookies, scopes, logout.

use crate::common;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chorus_api::mode::{Deployment, ProxyTrust};
use chorus_api::router;
use chorus_auth::roles::RoleGroups;
use chorus_auth::{hash_api_key, new_api_key};
use chorus_domain::device::DeviceKind;
use chorus_store::{Store, StoreOptions};
use common::{call, state};
use tower::ServiceExt;

#[tokio::test]
async fn bearer_keys_sessions_scopes_and_logout() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
    let mut tx = store.write().await.unwrap();
    let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    let k = DeviceKind::ChorusApp;
    let tui = tx.create_device(owner, "tui", k, k.default_scopes(), false).await.unwrap();
    let (tui_key, h) = new_api_key().unwrap();
    tx.add_api_key(tui, &h).await.unwrap();
    let s = DeviceKind::Scrobbler;
    let pano = tx.create_device(owner, "pano", s, s.default_scopes(), false).await.unwrap();
    let (pano_key, h) = new_api_key().unwrap();
    tx.add_api_key(pano, &h).await.unwrap();
    tx.create_session(&hash_api_key("cookie-token"), owner, chorus_store::SessionMethod::Oidc, i64::MAX).await.unwrap();
    tx.commit().await.unwrap();
    let app = router(Arc::new(state(store, dir.path(), Deployment::local(), false)));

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
    let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), false).await.unwrap();
    let k = DeviceKind::ChorusApp;
    let tui = tx.create_device(owner, "tui", k, k.default_scopes(), false).await.unwrap();
    let (key, h) = new_api_key().unwrap();
    tx.add_api_key(tui, &h).await.unwrap();
    tx.commit().await.unwrap();
    let app = router(Arc::new(state(store.clone(), dir.path(), Deployment::local(), false)));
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
async fn proxy_header_mode_trusts_only_its_proxy() {
    use axum::extract::ConnectInfo;
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
    let mut tx = store.write().await.unwrap();
    tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let proxy: std::net::SocketAddr = "10.0.0.2:51000".parse().unwrap();
    let trust = ProxyTrust {
        trusted_proxies: vec![proxy.ip()],
        roles: RoleGroups { admin: Some("admins".into()), ..RoleGroups::default() },
    };
    let app = router(Arc::new(state(store, dir.path(), Deployment::ProxyHeader(trust), true)));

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

#[tokio::test]
async fn logout_everywhere_kills_sessions_and_session_signed_urls() {
    let dir = tempfile::tempdir().unwrap();
    let store = common::store(dir.path()).await;
    let mut tx = store.write().await.unwrap();
    let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), false).await.unwrap();
    tx.create_session(&hash_api_key("cookie-token"), owner, chorus_store::SessionMethod::Oidc, i64::MAX).await.unwrap();
    tx.commit().await.unwrap();
    let app = router(Arc::new(state(store.clone(), dir.path(), Deployment::local(), false)));
    let key = chorus_auth::ServerKey::load_or_create(&dir.path().join("server.key")).unwrap();
    let user = store.user_by_id(owner).await.unwrap().unwrap();
    let (signer, exp) = (chorus_auth::Signer::user(&user), chorus_domain::time::UnixMs(i64::MAX / 2));
    // A well-formed album uuid that names nothing.
    let album = "0190f3a4-7b2c-7d3e-8f40-123456789abc";
    let resource = format!("cover/{album}");
    let url = format!(
        "/{resource}?s={}&exp={}&sig={}",
        signer.tag(),
        exp.0,
        chorus_auth::sign(&key, &resource, &signer, exp)
    );
    let me =
        || Request::get("/api/me").header(header::COOKIE, "chorus_session=cookie-token").body(Body::empty()).unwrap();

    assert_eq!(call(&app, me()).await.0, StatusCode::OK);
    // A valid signature gets past the check (that album doesn't exist, hence 404, not 401).
    assert_eq!(call(&app, Request::get(&url).body(Body::empty()).unwrap()).await.0, StatusCode::NOT_FOUND);

    let mut tx = store.write().await.unwrap();
    assert_eq!(tx.logout_user(owner).await.unwrap(), Some(1));
    tx.commit().await.unwrap();
    assert_eq!(call(&app, me()).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(call(&app, Request::get(&url).body(Body::empty()).unwrap()).await.0, StatusCode::UNAUTHORIZED);
}
