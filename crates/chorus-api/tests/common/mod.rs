//! Shared helpers for the API's HTTP tests: an `ApiState` per deployment mode, a request runner,
//! and a minimal fake identity provider (discovery + an empty key set) so the OIDC modes can be
//! built without a real IdP. The full OIDC round trip is `docs/scripts/oidc-e2e.sh` (Dex).
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::net::SocketAddr;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use chorus_api::ApiState;
use chorus_api::mode::Deployment;
use chorus_auth::ServerKey;
use chorus_auth::oidc::{Oidc, OidcPolicy};
use chorus_domain::path::LibRoot;
use chorus_services::transcode::Transcoder;
use chorus_store::{Store, StoreOptions};
use http_body_util::BodyExt;
use tower::ServiceExt;

/// A fresh store in `dir`.
pub async fn store(dir: &std::path::Path) -> Store {
    Store::open(&dir.join("db"), &StoreOptions::default()).await.unwrap()
}

/// An `ApiState` over `store` with a temp library root, transcoder and server key.
pub fn state(store: Store, dir: &std::path::Path, deployment: Deployment, secure_cookies: bool) -> ApiState {
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    ApiState {
        search: chorus_services::search::Search::empty(store.clone()),
        scrobbles: chorus_services::scrobble::Scrobbles::new(store.clone()),
        store,
        root: LibRoot::new(dir.join("lib")).unwrap(),
        transcoder: Transcoder::new("ffmpeg", dir.join("cache"), 1 << 20).unwrap(),
        key: ServerKey::load_or_create(&dir.join("server.key")).unwrap(),
        deployment,
        connect: chorus_services::connect::Hub::new(),
        secure_cookies,
        public_origin: "http://127.0.0.1:4533".into(),
        logouts: tokio::sync::watch::Sender::new(0),
        device_login: chorus_api::pairing::DeviceLogin::new(None, None),
    }
}

/// Run one request; (status, body as text).
pub async fn call(app: &axum::Router, req: Request<Body>) -> (StatusCode, String) {
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    (status, String::from_utf8(resp.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap())
}

/// Mark a request as coming from TCP peer `peer` (what axum's connect info would say).
pub fn from_peer(mut req: Request<Body>, peer: &str) -> Request<Body> {
    let peer: SocketAddr = peer.parse().unwrap();
    req.extensions_mut().insert(ConnectInfo(peer));
    req
}

/// A fake IdP on loopback that only answers discovery; returns its issuer URL. Enough to build
/// an [`Oidc`] (the login redirect works; a code exchange would fail).
pub async fn fake_idp() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let meta = serde_json::json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/authorize"),
        "token_endpoint": format!("{base}/token"),
        "jwks_uri": format!("{base}/jwks"),
        "response_types_supported": ["code"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["RS256"],
    })
    .to_string();
    let app = axum::Router::new()
        .route(
            "/.well-known/openid-configuration",
            axum::routing::get(move || {
                let m = meta.clone();
                async move { ([(axum::http::header::CONTENT_TYPE, "application/json")], m) }
            }),
        )
        .route(
            "/jwks",
            axum::routing::get(|| async {
                ([(axum::http::header::CONTENT_TYPE, "application/json")], r#"{"keys":[]}"#)
            }),
        );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    base
}

/// An OIDC client for the fake IdP; the callback is on `public_url`.
pub async fn fake_oidc(public_url: &str) -> Oidc {
    let issuer = fake_idp().await;
    let redirect = format!("{public_url}/auth/oidc/callback");
    Oidc::discover(&issuer, "chorus", None, &redirect, OidcPolicy::default()).await.unwrap()
}
