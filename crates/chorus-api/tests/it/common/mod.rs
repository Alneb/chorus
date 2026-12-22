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
use chorus_services::transcode::Transcoder;
use chorus_store::{Store, StoreOptions};
use http_body_util::BodyExt;
use tower::ServiceExt;

/// A fresh store in `dir`, its library directory `dir/lib` (the root [`state`] serves).
pub async fn store(dir: &std::path::Path) -> Store {
    let store = Store::open(&dir.join("db"), &StoreOptions::default()).await.unwrap();
    chorus_store::testutil::seed_lib(&store, &dir.join("lib")).await;
    store
}

/// An `ApiState` over `store` with a temp library root, transcoder and server key.
pub fn state(store: Store, dir: &std::path::Path, deployment: Deployment, secure_cookies: bool) -> ApiState {
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    ApiState {
        search: chorus_services::search::Search::empty(store.clone()),
        scrobbles: chorus_services::scrobble::Scrobbles::new(store.clone()),
        scans: chorus_services::scans::Scans::new(store.clone()),
        lists: chorus_services::listing::Lists::default(),
        background: chorus_services::background::Background::new(store.clone()),
        store,
        transcoder: Transcoder::new("ffmpeg", dir.join("cache"), 1 << 20).unwrap(),
        art: chorus_services::art::ArtCache::new(dir.join("art-cache"), 1 << 20).unwrap(),
        key: ServerKey::load_or_create(&dir.join("server.key")).unwrap(),
        deployment,
        connect: chorus_services::connect::Hub::new(),
        secure_cookies,
        public_origin: "http://127.0.0.1:4533".into(),
        logouts: tokio::sync::watch::Sender::new(0),
        device_login: chorus_api::pairing::DeviceLogin::new(None, None),
        forwarded_for: chorus_api::client_addr::ForwardedFor::none(),
        ports: chorus_api::ports::Ports::none(),
        server_settings: tokio::sync::watch::Sender::new(chorus_domain::settings::ServerSettings::default()),
        discover: chorus_services::discover::Discover::none(),
    }
}

/// Run one request; (status, body as text).
pub async fn call(app: &axum::Router, req: Request<Body>) -> (StatusCode, String) {
    let (status, bytes) = call_bytes(app, req).await;
    (status, String::from_utf8(bytes).unwrap())
}

/// Run one request; (status, body).
pub async fn call_bytes(app: &axum::Router, req: Request<Body>) -> (StatusCode, Vec<u8>) {
    let resp = app.clone().oneshot(req).await.unwrap();
    (resp.status(), resp.into_body().collect().await.unwrap().to_bytes().to_vec())
}

/// A request with a credential (a device key, or a `chorus_session=…` cookie from [`session`]),
/// and a JSON body when given.
pub fn req(method: &str, uri: &str, key: &str, body: Option<&serde_json::Value>) -> Request<Body> {
    let r = Request::builder().method(method).uri(uri);
    let r = if key.starts_with("chorus_session=") {
        r.header(axum::http::header::COOKIE, key)
    } else {
        r.header(axum::http::header::AUTHORIZATION, format!("Bearer {key}"))
    };
    match body {
        Some(b) => {
            r.header(axum::http::header::CONTENT_TYPE, "application/json").body(Body::from(b.to_string())).unwrap()
        }
        None => r.body(Body::empty()).unwrap(),
    }
}

/// A response body as JSON.
pub fn json_of(s: &str) -> serde_json::Value {
    serde_json::from_str(s).unwrap()
}

/// Mark a request as coming from TCP peer `peer` (what axum's connect info would say).
pub fn from_peer(mut req: Request<Body>, peer: &str) -> Request<Body> {
    let peer: SocketAddr = peer.parse().unwrap();
    req.extensions_mut().insert(ConnectInfo(peer));
    req
}

/// A fake IdP on loopback that only answers discovery; returns its issuer URL. Enough to build
/// an [`Oidc`] (the login redirect works; a code exchange fails).
pub async fn fake_idp() -> String {
    fake_idp_with_tokens().await.issuer
}

/// A fake IdP whose token endpoint answers with `id_token` once a test has put one there (minted
/// with `chorus_auth::device_flow::test_idp::mint_for`, whose key its JWKS publishes); until then
/// a code exchange fails with 400. Its userinfo endpoint answers `userinfo` (`None`: 500).
#[derive(Debug, Clone)]
pub struct FakeIdp {
    pub issuer: String,
    pub id_token: std::sync::Arc<std::sync::Mutex<Option<String>>>,
    pub userinfo: std::sync::Arc<std::sync::Mutex<Option<serde_json::Value>>>,
}

pub async fn fake_idp_with_tokens() -> FakeIdp {
    use axum::http::header::CONTENT_TYPE;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let meta = serde_json::json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/authorize"),
        "token_endpoint": format!("{base}/token"),
        "jwks_uri": format!("{base}/jwks"),
        "userinfo_endpoint": format!("{base}/userinfo"),
        "response_types_supported": ["code"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["RS256"],
    })
    .to_string();
    let jwks = serde_json::to_string(&chorus_auth::device_flow::test_idp::jwks()).unwrap();
    let id_token = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
    let tok = id_token.clone();
    // What Authelia's userinfo says about `sub-1` (the profile its ID tokens may leave out).
    let userinfo = std::sync::Arc::new(std::sync::Mutex::new(Some(
        serde_json::json!({"sub": "sub-1", "preferred_username": "owner", "name": "Owner", "groups": ["admin"]}),
    )));
    let info = userinfo.clone();
    let app = axum::Router::new()
        .route(
            "/.well-known/openid-configuration",
            axum::routing::get(move || {
                let m = meta.clone();
                async move { ([(CONTENT_TYPE, "application/json")], m) }
            }),
        )
        .route(
            "/jwks",
            axum::routing::get(move || {
                let k = jwks.clone();
                async move { ([(CONTENT_TYPE, "application/json")], k) }
            }),
        )
        .route(
            "/userinfo",
            axum::routing::get(move || {
                let body = info.lock().unwrap().clone();
                async move {
                    match body {
                        Some(b) => (StatusCode::OK, [(CONTENT_TYPE, "application/json")], b.to_string()),
                        None => (StatusCode::INTERNAL_SERVER_ERROR, [(CONTENT_TYPE, "text/plain")], "down".to_owned()),
                    }
                }
            }),
        )
        .route(
            "/token",
            axum::routing::post(move || {
                let t = tok.lock().unwrap().clone();
                async move {
                    match t {
                        Some(t) => {
                            let body = serde_json::json!({"access_token": "at", "token_type": "Bearer", "id_token": t});
                            (StatusCode::OK, [(CONTENT_TYPE, "application/json")], body.to_string())
                        }
                        None => (
                            StatusCode::BAD_REQUEST,
                            [(CONTENT_TYPE, "application/json")],
                            r#"{"error":"invalid_grant"}"#.to_owned(),
                        ),
                    }
                }
            }),
        );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    FakeIdp { issuer: base, id_token, userinfo }
}

/// An OIDC client for the fake IdP; the callback is on `public_url`.
pub async fn fake_oidc(public_url: &str) -> Oidc {
    let issuer = fake_idp().await;
    let redirect = format!("{public_url}/auth/oidc/callback");
    Oidc::discover(&issuer, "chorus", None, &redirect, OidcPolicy::default()).await.unwrap()
}

/// A browser session of `user`, as the `Cookie` value [`req`] takes in place of a key.
pub async fn session(store: &Store, user: chorus_domain::id::UserId) -> String {
    let (token, hash) = chorus_auth::new_session_token().unwrap();
    let mut tx = store.write().await.unwrap();
    let now =
        i64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis()).unwrap();
    tx.create_session(&hash, user, chorus_store::SessionMethod::Password, now + chorus_auth::SESSION_TTL_MS)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    format!("chorus_session={}", token.expose())
}

/// For a look-up pass that tries nothing a second time.
pub const fn never_again() -> chorus_store::RetryBefore {
    let long_ago = chorus_domain::time::UnixMs(0);
    chorus_store::RetryBefore { answered: long_ago, failed: long_ago }
}
