//! A real chorusd in process for client-core's tests: the real `chorus_api::router` over a real
//! store, served on a loopback port, with one user, one first-party device key and a small
//! library (two tracks of one album). Never the network, never real credentials.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use chorus_api::ApiState;
use chorus_api::ports::{BoxFuture, DiscogsPages, LastFmSession, LinkError, Ports, SinkLinks, Unwired};
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::id::{RecordingUid, TrackUid, UserId};
use chorus_domain::outbox::{BaseUrl, Sink};
use chorus_domain::secret::Secret;
use chorus_services::background::{Background, Job};
use chorus_services::discs::{Copier, Tools};
use chorus_services::metadata::{Metadata, MetadataError};
use chorus_services::scans::Scans;
use chorus_store::Store;
use chorus_store::testutil::{add_file, file};
use chorus_wire::discogs::{DiscogsList, DiscogsPage, DiscogsRow};

pub mod faults;

pub use faults::Faults;

#[derive(Debug)]
pub struct Server {
    pub url: String,
    pub key: String,
    /// The owner's (an admin's) browser session, as a key [`Server::admin_api`] sends: the test
    /// server turns `Bearer session:<token>` into the session cookie, so client-core's admin
    /// methods (browser-only on a real server) reach their routes as an admin and decode 2xx.
    pub admin_session: String,
    /// The device `key` belongs to (a device reads and sets its own stream-quality override).
    pub device: chorus_domain::id::DeviceUid,
    pub store: Store,
    pub user: UserId,
    /// (track, recording) of the two tracks, in album order.
    pub tracks: Vec<(TrackUid, RecordingUid)>,
    pub dir: tempfile::TempDir,
    /// Every request the server received, as (method, path without the query), in order: what
    /// the layer parity test maps to OpenAPI operations.
    pub hits: Hits,
    /// Every answer, as (method, path without the query, status), in order: what the decode
    /// sweep (layers.rs) maps to operations to know which 2xx bodies the client decoded.
    pub answers: Answers,
    /// What goes wrong on the way to one device or another.
    pub faults: Faults,
}

/// ListenBrainz (at this address, [`listenbrainz`]) and Last.fm, without either: the token `good` is valid, every
/// approval is given.
#[derive(Debug)]
struct Links(BaseUrl);

impl SinkLinks for Links {
    fn lastfm_available(&self) -> bool {
        true
    }

    fn default_url(&self, protocol: Sink) -> BaseUrl {
        if protocol == Sink::ListenBrainz { self.0.clone() } else { protocol.default_url() }
    }

    fn check_lb_token<'a>(
        &'a self,
        _: &'a BaseUrl,
        token: &'a Secret<String>,
    ) -> BoxFuture<'a, Result<String, LinkError>> {
        let good = token.expose() == "good";
        Box::pin(async move { if good { Ok("listener".into()) } else { Err(LinkError::Refused("not valid".into())) } })
    }

    fn set_lastfm_app(&self, _: Secret<String>, _: Secret<String>) -> BoxFuture<'_, Result<(), LinkError>> {
        Box::pin(async { Ok(()) })
    }

    fn lastfm_start<'a>(&'a self, _: &'a BaseUrl) -> BoxFuture<'a, Result<(String, String), LinkError>> {
        Box::pin(async { Ok(("asked".into(), "https://last.fm/api/auth?token=asked".into())) })
    }

    fn lastfm_session<'a>(
        &'a self,
        _: &'a BaseUrl,
        _: &'a str,
    ) -> BoxFuture<'a, Result<Option<LastFmSession>, LinkError>> {
        Box::pin(async { Ok(Some(LastFmSession { name: "listener".into(), key: Secret::new("key".into()) })) })
    }
}

pub type Hits = Arc<std::sync::Mutex<Vec<(String, String)>>>;
pub type Answers = Arc<std::sync::Mutex<Vec<(String, String, u16)>>>;

/// Runs after the server answered a request (path and query given), before the client sees the
/// answer: a test's way to change the server between two pages of a walk.
pub type Hook = Arc<dyn Fn(Store, String) -> futures_util::future::BoxFuture<'static, ()> + Send + Sync>;

pub async fn start() -> Server {
    start_hooked(None).await
}

pub async fn start_hooked(hook: Option<Hook>) -> Server {
    start_with(Arc::new(Unwired), hook).await
}

/// Discogs with one album, one list and one find.
#[derive(Debug)]
struct Pages;

impl DiscogsPages for Pages {
    fn page<'a>(&'a self, kind: &'a str, id: u64) -> BoxFuture<'a, Result<Option<DiscogsPage>, MetadataError>> {
        let page = DiscogsPage { at: format!("{kind}/{id}"), title: "Low Water".into(), ..DiscogsPage::default() };
        Box::pin(async move { Ok(Some(page)) })
    }
    fn list<'a>(&'a self, _: &'a str, _: u64, _: u32) -> BoxFuture<'a, Result<Option<DiscogsList>, MetadataError>> {
        Box::pin(async { Ok(Some(DiscogsList { items: vec![low_water()], next: Some(2) })) })
    }
    fn search<'a>(&'a self, _: &'a str, _: u32) -> BoxFuture<'a, Result<DiscogsList, MetadataError>> {
        Box::pin(async { Ok(DiscogsList { items: vec![low_water()], next: None }) })
    }
}

fn low_water() -> DiscogsRow {
    DiscogsRow { at: "master/7".into(), title: "Low Water".into(), note: String::new() }
}

/// A server that can link scrobble accounts ([`Links`]).
pub async fn start_linked() -> Server {
    start_with(Arc::new(Links(listenbrainz().await)), None).await
}

/// In ListenBrainz' place: every playlist is one song long, and it takes whatever it is sent.
async fn listenbrainz() -> BaseUrl {
    let said = serde_json::json!({
        "status": "ok",
        "playlist_mbid": "32eb8dad-da2e-4f70-bddf-be573556ae6c",
        "playlist": { "title": "Rain", "creator": "ann", "track": [{
            "identifier": ["https://musicbrainz.org/recording/13dd61c7-ce73-4e97-9f0c-9f0e53144411"],
            "title": "Closer",
            "creator": "Nine Inch Nails",
        }] },
    })
    .to_string();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = BaseUrl::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let app = axum::Router::new().fallback(move || std::future::ready(said.clone()));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    base
}

fn untrue() -> chorus_services::metadata::fixed::FixedSource {
    let songs = [("Archangel", 200_000), ("Nowhere Here", 1_000)];
    chorus_services::metadata::fixed::FixedSource::release(
        "5b11f4ce-a62d-471e-81fc-a69a8278c7da",
        "Untrue",
        "Burial",
        &songs,
    )
    .unwrap()
}

/// Takes the discs that are sent to it, and asks nobody about them.
fn copier(store: &Store) -> Copier {
    let tools = Tools { cyanrip: "cyanrip".into(), ffmpeg: "ffmpeg".into(), others: None };
    Copier::new(store.clone(), Metadata::new(store.clone(), Vec::new()), Scans::new(store.clone()), tools)
}

async fn start_with(links: Arc<dyn SinkLinks>, hook: Option<Hook>) -> Server {
    let (store, dir) = chorus_store::testutil::store_with_lib().await;
    let mut tracks = Vec::new();
    for (n, title) in [(1, "Archangel"), (2, "Near Dark")] {
        let (rec, track) =
            add_file(&store, &file(&format!("Sync/Burial/Untrue/0{n}.opus"), title, n, Codec::Opus)).await;
        tracks.push((store.uid_of(track).await.unwrap().unwrap(), store.uid_of(rec).await.unwrap().unwrap()));
    }
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let device = chorus_auth::register_device(&store, user, "laptop TUI", DeviceKind::ChorusApp).await.unwrap();
    std::fs::create_dir_all(dir.path().join("lib")).unwrap();
    let state = ApiState {
        background: a_quiet_job(store.clone()),
        public_origin: "http://127.0.0.1".into(),
        // One fixed MusicBrainz release, so the metadata calls answer 2xx (the layers sweep).
        ports: Ports::new(links, Arc::new(Unwired))
            .with_metadata(Metadata::new(store.clone(), vec![Arc::new(untrue())]))
            .with_discogs(Some(Arc::new(Pages)))
            .with_discs(Some(copier(&store))),
        discover: chorus_services::discover::Discover::new(
            vec![Arc::new(chorus_services::discover::Canned::ytmusic(&[(
                "4IJI6soiQhI",
                "Karma Police",
                "Radiohead",
                264,
            )]))],
            None,
        ),
        ..chorus_api::testutil::state(store.clone(), dir.path())
    };
    let mut app = chorus_api::router(Arc::new(state));
    if let Some(hook) = hook {
        let store = store.clone();
        app = app.layer(axum::middleware::from_fn(move |req: axum::extract::Request, next: axum::middleware::Next| {
            let (hook, store) = (hook.clone(), store.clone());
            async move {
                let path = req.uri().path_and_query().map(ToString::to_string).unwrap_or_default();
                let resp = next.run(req).await;
                hook(store, path).await;
                resp
            }
        }));
    }
    app = app.layer(axum::middleware::from_fn(session_key_as_cookie));
    let hits: Hits = Arc::default();
    let answers: Answers = Arc::default();
    let (seen, answered) = (hits.clone(), answers.clone());
    app = app.layer(axum::middleware::from_fn(move |req: axum::extract::Request, next: axum::middleware::Next| {
        let (method, path) = (req.method().to_string(), req.uri().path().to_owned());
        seen.lock().unwrap().push((method.clone(), path.clone()));
        let answered = answered.clone();
        async move {
            let resp = next.run(req).await;
            answered.lock().unwrap().push((method, path, resp.status().as_u16()));
            resp
        }
    }));
    let faults = Faults::default();
    app = app.layer(axum::middleware::from_fn_with_state(faults.clone(), faults::layer));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
    });
    let admin_session = admin_session(&store, user).await;
    Server {
        url,
        key: device.api_key.expose().clone(),
        admin_session,
        device: device.device.uid,
        store,
        user,
        tracks,
        dir,
        hits,
        answers,
        faults,
    }
}

/// Admin is browser-only: the test server turns the test's `Bearer session:<token>` key into
/// the session cookie, so client-core's admin methods reach their routes as an admin.
async fn session_key_as_cookie(
    mut req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let auth = req.headers().get(axum::http::header::AUTHORIZATION).and_then(|v| v.to_str().ok()).map(str::to_owned);
    if let Some(token) = auth.as_deref().and_then(|a| a.strip_prefix("Bearer session:")) {
        let cookie = format!("chorus_session={token}");
        req.headers_mut().remove(axum::http::header::AUTHORIZATION);
        req.headers_mut().insert(axum::http::header::COOKIE, cookie.parse().unwrap());
    }
    next.run(req).await
}

/// A browser session of `user`, as the key [`session_key_as_cookie`] understands.
async fn admin_session(store: &Store, user: UserId) -> String {
    let (token, hash) = chorus_auth::new_session_token().unwrap();
    let now =
        i64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis()).unwrap();
    let mut tx = store.write().await.unwrap();
    tx.create_session(&hash, user, chorus_store::SessionMethod::Password, now + chorus_auth::SESSION_TTL_MS)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    format!("session:{}", token.expose())
}

impl Server {
    /// `n` changes in the log that no mirror holds anything of.
    pub async fn many_changes(&self, n: usize) {
        static BEFORE: AtomicUsize = AtomicUsize::new(0);
        let before = BEFORE.fetch_add(n, Relaxed);
        let kind = DeviceKind::Scrobbler;
        let mut tx = self.store.write().await.unwrap();
        for i in 0..n {
            tx.create_device(self.user, &format!("device {}", before + i), kind, kind.default_scopes(), false)
                .await
                .unwrap();
        }
        tx.commit().await.unwrap();
    }

    pub fn api(&self) -> chorus_client_core::api::Api {
        chorus_client_core::api::Api::new(&self.url, self.key.clone()).unwrap()
    }

    /// client-core as the owner's admin browser session (see [`Server::admin_session`]).
    pub fn admin_api(&self) -> chorus_client_core::api::Api {
        chorus_client_core::api::Api::new(&self.url, self.admin_session.clone()).unwrap()
    }

    /// A raw authenticated request, for setting things up the way another client would.
    pub async fn call(&self, method: &str, path: &str, body: Option<serde_json::Value>) -> serde_json::Value {
        let client = reqwest::Client::new();
        let mut req = client.request(method.parse().unwrap(), format!("{}{path}", self.url)).bearer_auth(&self.key);
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req.send().await.unwrap();
        let status = resp.status();
        let text = resp.text().await.unwrap();
        assert!(status.is_success(), "{method} {path}: {status} {text}");
        serde_json::from_str(&text).unwrap_or(serde_json::Value::Null)
    }

    /// The key of another device of the same user (a second client: phone, laptop…).
    pub async fn device_key(&self, name: &str) -> String {
        let d = chorus_auth::register_device(&self.store, self.user, name, DeviceKind::ChorusApp).await.unwrap();
        d.api_key.expose().clone()
    }

    /// A device key that was granted `admin` (its user is an admin, so it reaches admin routes).
    pub async fn admin_listed_key(&self) -> String {
        let (key, hash) = chorus_auth::new_api_key().unwrap();
        let mut scopes = DeviceKind::ChorusApp.default_scopes().to_vec();
        scopes.push(chorus_domain::scope::Scope::Admin);
        let mut tx = self.store.write().await.unwrap();
        let id = tx.create_device(self.user, "admin console", DeviceKind::ChorusApp, &scopes, false).await.unwrap();
        tx.add_api_key(id, &hash).await.unwrap();
        tx.commit().await.unwrap();
        key.expose().clone()
    }

    /// A temp mirror for this server.
    pub async fn mirror(&self, dir: &std::path::Path) -> chorus_client_core::mirror::Mirror {
        chorus_client_core::mirror::Mirror::open(&dir.join("mirror.db"), &self.url, "owner").await.unwrap()
    }
}

/// The background work of the test server: one job, which does nothing and only runs when asked.
fn a_quiet_job(store: Store) -> Background {
    let background = Background::new(store);
    background.start(Job::new("housekeeping", Duration::ZERO, || async { Ok(false) }).every(|| None));
    background
}
