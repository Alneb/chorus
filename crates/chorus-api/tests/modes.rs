//! Every deployment mode over HTTP: what `/api/auth/methods` says, which login routes answer,
//! whether `Remote-User` is read, and that device keys work in all of them.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chorus_api::mode::{AuthMode, Deployment, ProxyTrust};
use chorus_api::router;
use chorus_auth::new_api_key;
use chorus_domain::device::DeviceKind;
use common::{call, fake_oidc, from_peer, state, store};
use serde_json::Value;

const PROXY: &str = "10.0.0.2:51000";

async fn deployment(mode: AuthMode) -> Deployment {
    match mode {
        AuthMode::Local => Deployment::local(),
        AuthMode::Oidc => Deployment::Oidc(fake_oidc("http://127.0.0.1:4533").await),
        AuthMode::OidcGated => Deployment::OidcGated(fake_oidc("http://127.0.0.1:4533").await),
        AuthMode::ProxyHeader => Deployment::ProxyHeader(ProxyTrust {
            trusted_proxies: vec!["10.0.0.2".parse().unwrap()],
            admin_group: None,
        }),
    }
}

#[tokio::test]
async fn each_mode_offers_its_logins_and_only_proxy_header_reads_remote_user() {
    for mode in AuthMode::ALL.iter().copied() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path()).await;
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user("owner", false).await.unwrap();
        let k = DeviceKind::ChorusApp;
        let tui = tx.create_device(owner, "tui", k, k.default_scopes(), false).await.unwrap();
        let (key, h) = new_api_key().unwrap();
        tx.add_api_key(tui, &h).await.unwrap();
        tx.commit().await.unwrap();
        let app = router(Arc::new(state(store, dir.path(), deployment(mode).await, false)));

        // What the server offers, unauthenticated.
        let (st, body) = call(&app, Request::get("/api/auth/methods").body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK, "{mode}: {body}");
        let m: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(m["mode"], mode.as_str());
        let methods: Vec<&str> = m["methods"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        let expected: Vec<&str> = mode.login_methods().iter().map(|l| l.as_str()).collect();
        assert_eq!(methods, expected, "{mode}");
        assert_eq!(m["redirect_to_idp"], mode.redirects_to_idp(), "{mode}");

        // The OIDC login exists only in the OIDC modes; elsewhere 404 names the mode.
        let (st, body) = call(&app, Request::get("/auth/oidc/login").body(Body::empty()).unwrap()).await;
        if mode.needs_oidc() {
            assert_eq!(st, StatusCode::SEE_OTHER, "{mode}: {body}");
        } else {
            assert_eq!(st, StatusCode::NOT_FOUND, "{mode}");
            assert!(body.contains(mode.as_str()), "{mode}: the reason names the mode: {body}");
        }

        // `Remote-User` from the would-be proxy: believed only in proxy-header.
        let me = Request::get("/api/me").header("remote-user", "owner").body(Body::empty()).unwrap();
        let (st, body) = call(&app, from_peer(me, PROXY)).await;
        let want = if mode.reads_remote_user() { StatusCode::OK } else { StatusCode::UNAUTHORIZED };
        assert_eq!(st, want, "{mode}: {body}");

        // Device API keys work in every mode.
        let me = Request::get("/api/me").header(header::AUTHORIZATION, format!("Bearer {}", key.expose()));
        let (st, body) = call(&app, me.body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK, "{mode}: {body}");
    }
}

#[tokio::test]
async fn an_oidc_login_is_bound_to_the_browser_that_started_it() {
    use chorus_auth::oidc::OidcError;
    let dir = tempfile::tempdir().unwrap();
    let app = router(Arc::new(state(store(dir.path()).await, dir.path(), deployment(AuthMode::Oidc).await, false)));
    let resp = tower::ServiceExt::oneshot(app.clone(), Request::get("/auth/oidc/login").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    let location = resp.headers()[header::LOCATION].to_str().unwrap().to_owned();
    let state_param = location.split(['?', '&']).find_map(|kv| kv.strip_prefix("state=")).unwrap().to_owned();
    let cookie = resp.headers()[header::SET_COOKIE].to_str().unwrap().to_owned();
    assert!(cookie.starts_with(&format!("chorus_oidc={state_param};")), "{cookie}");
    assert!(cookie.contains("HttpOnly") && cookie.contains("Max-Age=600"), "{cookie}");

    // The callback without the cookie (another browser) is refused, with a generic body.
    let cb = format!("/auth/oidc/callback?code=c&state={state_param}");
    let (st, body) = call(&app, Request::get(&cb).body(Body::empty()).unwrap()).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    assert!(body.contains("details in the server log"), "{body}");
    // The IdP's error text is never reflected.
    let marker = "%3Cscript%3Ealert(1)%3C%2Fscript%3E";
    let (st, body) = call(
        &app,
        Request::get(format!("/auth/oidc/callback?error=x&error_description={marker}")).body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    assert!(!body.contains("alert"), "{body}");

    // At the library level: the binding is checked before anything else.
    let oidc = fake_oidc("http://127.0.0.1:4533").await;
    let (_, st) = oidc.begin();
    assert!(matches!(oidc.finish("c", &st, None).await, Err(OidcError::StateMismatch)));
    assert!(matches!(oidc.finish("c", &st, Some("other")).await, Err(OidcError::StateMismatch)));
    // With the right cookie it gets as far as the (fake, absent) token endpoint.
    assert!(matches!(oidc.finish("c", &st, Some(&st)).await, Err(OidcError::Exchange(_))));
}
