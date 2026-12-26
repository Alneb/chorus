//! One's own account over the native API: password, "log out everywhere", devices, sink
//! accounts and listen imports. Each route is called by its owner, by another user (404) and,
//! for the session-only ones, with a device key (403). Credentials never come back out.

use std::fmt::Write as _;

use crate::common;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chorus_api::mode::Deployment;
use chorus_api::ports::{BoxFuture, LastFmSession, LinkError, ListenImports, Ports, SinkLinks};
use chorus_api::router;
use chorus_auth::{SESSION_TTL_MS, new_session_token, register_device};
use chorus_domain::device::DeviceKind;
use chorus_domain::id::UserId;
use chorus_domain::listen::{ImportFormat, ImportSource, ListenOrigin, ListenText, NewListen};
use chorus_domain::outbox::{BaseUrl, Sink};
use chorus_domain::secret::Secret;
use chorus_domain::time::UnixMs;
use chorus_store::testutil::store;
use chorus_store::{SessionMethod, Store};
use chorus_wire::imports::ImportFileReport;
use common::req;
use serde_json::{Value, json};

/// ListenBrainz and Last.fm as the tests want them: token `good` is valid, `down` can't be
/// checked; the Last.fm token is approved once `approved` is set.
#[derive(Debug, Default)]
struct FakeLinks {
    approved: AtomicBool,
}

impl SinkLinks for FakeLinks {
    fn lastfm_available(&self) -> bool {
        true
    }

    fn default_url(&self, protocol: Sink) -> BaseUrl {
        protocol.default_url()
    }

    fn check_lb_token<'a>(
        &'a self,
        _: &'a BaseUrl,
        token: &'a Secret<String>,
    ) -> BoxFuture<'a, Result<String, LinkError>> {
        Box::pin(async move {
            match token.expose().as_str() {
                "good" => Ok("lb-name".to_owned()),
                "down" => Err(LinkError::Unavailable("ListenBrainz could not be reached".into())),
                _ => Err(LinkError::Refused("ListenBrainz says this token is not valid".into())),
            }
        })
    }

    fn set_lastfm_app(&self, _: Secret<String>, secret: Secret<String>) -> BoxFuture<'_, Result<(), LinkError>> {
        let ok = secret.expose() == "good";
        Box::pin(async move { if ok { Ok(()) } else { Err(LinkError::Refused("Last.fm refused".into())) } })
    }

    fn lastfm_start<'a>(&'a self, _: &'a BaseUrl) -> BoxFuture<'a, Result<(String, String), LinkError>> {
        Box::pin(async { Ok(("tok1".to_owned(), "https://last.fm/api/auth?token=tok1".to_owned())) })
    }

    fn lastfm_session<'a>(
        &'a self,
        _: &'a BaseUrl,
        token: &'a str,
    ) -> BoxFuture<'a, Result<Option<LastFmSession>, LinkError>> {
        Box::pin(async move {
            assert_eq!(token, "tok1");
            Ok(self
                .approved
                .load(Ordering::SeqCst)
                .then(|| LastFmSession { name: "lfm-name".into(), key: Secret::new("sk-secret".into()) }))
        })
    }
}

/// Stores nothing: reports the file's length as `rows`; a file named `boom` fails.
#[derive(Debug)]
struct FakeImports;

impl ListenImports for FakeImports {
    fn import_file<'a>(
        &'a self,
        _: UserId,
        _: ImportFormat,
        name: &'a str,
        path: &'a Path,
        _: bool,
    ) -> BoxFuture<'a, Result<ImportFileReport, String>> {
        Box::pin(async move {
            if name == "boom" {
                return Err("unreadable export".to_owned());
            }
            let rows = std::fs::metadata(path).unwrap().len();
            Ok(ImportFileReport { name: name.to_owned(), rows, ..ImportFileReport::default() })
        })
    }
}

struct World {
    app: Router,
    store: Store,
    links: Arc<FakeLinks>,
    /// Device keys: alice's app and scrobbler, bob's app.
    alice: String,
    alice_scrobbler: String,
    bob: String,
    /// alice's browser session cookie.
    alice_session: String,
    bob_session: String,
    dir: tempfile::TempDir,
}

impl World {
    /// So many listens of theirs from before any account was connected.
    async fn heard_before(&self, name: &str, listens: i64) {
        let user = self.store.user_by_name(name).await.unwrap().unwrap().id;
        let mut tx = self.store.write().await.unwrap();
        for at in 1..=listens {
            let text = ListenText::new("Burial", &format!("Song {at}"), None).unwrap();
            let origin = ListenOrigin::Imported { source: ImportSource::Spotify };
            let listen = NewListen { user, at: UnixMs(at * 1_000), text, origin, recording: None };
            tx.insert_listen(&listen, None, None).await.unwrap();
        }
        tx.commit().await.unwrap();
    }
}

async fn session(store: &Store, user: UserId) -> String {
    let (token, hash) = new_session_token().unwrap();
    let mut tx = store.write().await.unwrap();
    let now =
        i64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis()).unwrap();
    tx.create_session(&hash, user, SessionMethod::Password, now + SESSION_TTL_MS).await.unwrap();
    tx.commit().await.unwrap();
    format!("chorus_session={}", token.expose())
}

impl World {
    async fn new() -> Self {
        Self::of(false).await
    }

    /// `guest`: alice and bob are guests.
    async fn of(guest: bool) -> Self {
        let (store, dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let alice = tx.create_user(&chorus_domain::user::UserName::parse("alice").unwrap(), false).await.unwrap();
        let bob = tx.create_user(&chorus_domain::user::UserName::parse("bob").unwrap(), false).await.unwrap();
        for user in [alice, bob] {
            tx.set_guest(user, guest).await.unwrap();
        }
        tx.commit().await.unwrap();
        let key = async |user, name, kind| {
            register_device(&store, user, name, kind).await.unwrap().api_key.expose().to_owned()
        };
        let links = Arc::new(FakeLinks::default());
        let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
        state.ports = Ports::new(links.clone(), Arc::new(FakeImports)).with_spool(dir.path().join("spool"));
        Self {
            app: router(Arc::new(state)),
            alice: key(alice, "phone", DeviceKind::ChorusApp).await,
            alice_scrobbler: key(alice, "pano", DeviceKind::Scrobbler).await,
            bob: key(bob, "phone", DeviceKind::ChorusApp).await,
            alice_session: session(&store, alice).await,
            bob_session: session(&store, bob).await,
            store,
            links,
            dir,
        }
    }

    async fn send(&self, r: Request<Body>) -> (StatusCode, Value) {
        let (status, text) = common::call(&self.app, r).await;
        // Axum's own rejections (a bad path segment…) are plain text, kept as a string.
        (status, if text.is_empty() { Value::Null } else { serde_json::from_str(&text).unwrap_or(Value::String(text)) })
    }

    /// With a device key.
    async fn call(&self, method: &str, uri: &str, key: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.send(req(method, uri, key, body.as_ref())).await
    }

    /// With a session cookie.
    async fn web(&self, method: &str, uri: &str, cookie: &str, body: Option<Value>) -> (StatusCode, Value) {
        let r = Request::builder().method(method).uri(uri).header(header::COOKIE, cookie);
        let r = match body {
            Some(b) => r.header(header::CONTENT_TYPE, "application/json").body(Body::from(b.to_string())),
            None => r.body(Body::empty()),
        };
        self.send(r.unwrap()).await
    }
}

/// Another app on a sibling subdomain gets the session cookie sent along; it must not change anything.
#[tokio::test]
async fn only_chorus_own_pages_change_things_with_a_session() {
    let w = World::new().await;
    let ask = async |method: &str, uri: &str, site: Option<&str>, with: (header::HeaderName, &str)| {
        let mut r = Request::builder().method(method).uri(uri).header(with.0, with.1);
        if let Some(site) = site {
            r = r.header("sec-fetch-site", site);
        }
        w.send(r.body(Body::empty()).unwrap()).await.0
    };
    let session = || (header::COOKIE, w.alice_session.as_str());
    for site in ["same-site", "cross-site"] {
        assert_eq!(ask("POST", "/api/listens/resolve", Some(site), session()).await, StatusCode::FORBIDDEN, "{site}");
    }
    for site in [Some("same-origin"), Some("none"), None] {
        assert_eq!(ask("POST", "/api/listens/resolve", site, session()).await, StatusCode::OK, "{site:?}");
    }
    // Reading is harmless (the other page can't see the answer), and a key is sent on purpose.
    assert_eq!(ask("GET", "/api/playlists", Some("same-site"), session()).await, StatusCode::OK);
    let key = format!("Bearer {}", w.alice);
    let with_key = (header::AUTHORIZATION, key.as_str());
    assert_ne!(ask("POST", "/api/listens/resolve", Some("cross-site"), with_key).await, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn devices_are_managed_from_a_session_and_only_ones_own() {
    let w = World::new().await;
    // A device key can't list, mint or reveal devices.
    for (method, uri) in [
        ("GET", "/api/devices"),
        ("POST", "/api/devices"),
        ("GET", "/api/devices/00000000-0000-0000-0000-000000000001/password"),
    ] {
        let body = (method == "POST").then(|| json!({"name": "x", "kind": "subsonic_app"}));
        let (status, _) = w.call(method, uri, &w.alice, body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri}");
    }
    // A cross-site page can't use the session either.
    let r = Request::builder()
        .method("GET")
        .uri("/api/devices")
        .header(header::COOKIE, &w.alice_session)
        .header("sec-fetch-site", "cross-site")
        .body(Body::empty())
        .unwrap();
    assert_eq!(w.send(r).await.0, StatusCode::FORBIDDEN);

    let (status, new) = w
        .web("POST", "/api/devices", &w.alice_session, Some(json!({"name": "Symfonium", "kind": "subsonic_app"})))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{new}");
    let id = new["device_id"].as_str().unwrap().to_owned();
    let (key, pw) = (new["api_key"].as_str().unwrap().to_owned(), new["app_password"].as_str().unwrap().to_owned());
    let (status, _) =
        w.web("POST", "/api/devices", &w.alice_session, Some(json!({"name": "Symfonium", "kind": "chorus_app"}))).await;
    assert_eq!(status, StatusCode::CONFLICT, "names are unique per user");

    let (status, list) = w.web("GET", "/api/devices", &w.alice_session, None).await;
    assert_eq!(status, StatusCode::OK);
    let names: Vec<_> = list.as_array().unwrap().iter().map(|d| d["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["phone", "pano", "Symfonium"]);
    assert!(!list.to_string().contains(&key) && !list.to_string().contains(&pw), "no secrets in the list");

    let uri = format!("/api/devices/{id}/password");
    let (status, got) = w.web("GET", &uri, &w.alice_session, None).await;
    assert_eq!(
        (status, got["app_password"].as_str(), got["username"].as_str()),
        (StatusCode::OK, Some(pw.as_str()), Some("alice"))
    );
    // Bob sees neither the password nor the device.
    assert_eq!(w.web("GET", &uri, &w.bob_session, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.web("DELETE", &format!("/api/devices/{id}"), &w.bob_session, None).await.0, StatusCode::NOT_FOUND);
    // A kind without an app password.
    let phone = list[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        w.web("GET", &format!("/api/devices/{phone}/password"), &w.alice_session, None).await.0,
        StatusCode::CONFLICT
    );

    // Revoked: its key stops working at once.
    assert_eq!(w.call("GET", "/api/me", &key, None).await.0, StatusCode::OK);
    assert_eq!(w.web("DELETE", &format!("/api/devices/{id}"), &w.alice_session, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(w.call("GET", "/api/me", &key, None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(w.web("GET", &uri, &w.alice_session, None).await.0, StatusCode::CONFLICT, "revoked");
}

/// The owner, 2026-12-13: "admin in apps too". From a browser, an admin lets one of their devices
/// manage the server and takes it back; a plain user can't turn it on, and a device key can't
/// change it at all (not even its own).
#[tokio::test]
async fn an_admin_lets_a_device_manage_the_server_from_a_browser_and_takes_it_back() {
    let w = World::new().await;
    let mut tx = w.store.write().await.unwrap();
    let carol = tx.create_user(&chorus_domain::user::UserName::parse("carol").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let carol_key = register_device(&w.store, carol, "tablet", DeviceKind::ChorusApp).await.unwrap();
    let carol_session = session(&w.store, carol).await;
    let (id, key) = (carol_key.device.uid.to_string(), carol_key.api_key.expose().to_owned());
    let admin_uri = format!("/api/devices/{id}/admin");
    let on = || Some(json!({"admin": true}));

    assert_eq!(w.call("GET", "/api/admin/users", &key, None).await.0, StatusCode::FORBIDDEN, "not yet");
    assert_eq!(w.call("POST", &admin_uri, &key, on()).await.0, StatusCode::FORBIDDEN, "a key can't raise itself");
    let (status, dto) = w.web("POST", &admin_uri, &carol_session, on()).await;
    assert_eq!(status, StatusCode::OK, "{dto}");
    assert!(dto["scopes"].as_array().unwrap().iter().any(|s| s == "admin"));
    assert_eq!(w.call("GET", "/api/admin/users", &key, None).await.0, StatusCode::OK, "granted");
    assert_eq!(w.web("POST", &admin_uri, &carol_session, Some(json!({"admin": false}))).await.0, StatusCode::OK);
    assert_eq!(w.call("GET", "/api/admin/users", &key, None).await.0, StatusCode::FORBIDDEN, "taken back at once");

    // Alice isn't an admin: she can't turn it on for her own device.
    let (_, list) = w.web("GET", "/api/devices", &w.alice_session, None).await;
    let phone = list[0]["id"].as_str().unwrap().to_owned();
    let alice_uri = format!("/api/devices/{phone}/admin");
    assert_eq!(w.web("POST", &alice_uri, &w.alice_session, on()).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn ones_password_needs_the_current_one_and_logout_ends_every_session() {
    let w = World::new().await;
    let set = json!({"new": "first password"});
    assert_eq!(
        w.call("PUT", "/api/me/password", &w.alice, Some(set.clone())).await.0,
        StatusCode::FORBIDDEN,
        "device key"
    );
    assert_eq!(
        w.web("PUT", "/api/me/password", &w.alice_session, Some(set)).await.0,
        StatusCode::NO_CONTENT,
        "the first one"
    );
    let short = json!({"current": "first password", "new": "short"});
    assert_eq!(w.web("PUT", "/api/me/password", &w.alice_session, Some(short)).await.0, StatusCode::BAD_REQUEST);
    let missing = json!({"new": "second password"});
    assert_eq!(w.web("PUT", "/api/me/password", &w.alice_session, Some(missing)).await.0, StatusCode::UNAUTHORIZED);
    let wrong = json!({"current": "nope nope nope", "new": "second password"});
    assert_eq!(w.web("PUT", "/api/me/password", &w.alice_session, Some(wrong)).await.0, StatusCode::UNAUTHORIZED);
    let right = json!({"current": "first password", "new": "second password"});
    assert_eq!(w.web("PUT", "/api/me/password", &w.alice_session, Some(right)).await.0, StatusCode::NO_CONTENT);
    let hash = w.store.password_by_name("alice").await.unwrap().unwrap().hash.unwrap();
    assert!(chorus_auth::password::verify_password(Some(&hash), "second password"));

    let second = session(&w.store, w.store.user_by_name("alice").await.unwrap().unwrap().id).await;
    assert_eq!(w.call("POST", "/api/me/logout", &w.alice, None).await.0, StatusCode::FORBIDDEN, "device key");
    let (status, out) = w.web("POST", "/api/me/logout", &w.alice_session, None).await;
    assert_eq!((status, out["sessions"].as_u64()), (StatusCode::OK, Some(2)));
    assert_eq!(w.web("GET", "/api/me", &second, None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(w.call("GET", "/api/me", &w.alice, None).await.0, StatusCode::OK, "devices keep working");
    assert_eq!(w.web("GET", "/api/me", &w.bob_session, None).await.0, StatusCode::OK, "bob is untouched");
}

#[tokio::test]
async fn sink_accounts_are_ones_own_and_never_echo_credentials() {
    for guest in [false, true] {
        sink_accounts_are_ones_own_and_never_echo_credentials_for(World::of(guest).await).await;
    }
}

async fn sink_accounts_are_ones_own_and_never_echo_credentials_for(w: World) {
    let (status, list) = w.call("GET", "/api/sinks", &w.alice_scrobbler, None).await;
    assert_eq!((status, list["accounts"].as_array().unwrap().len()), (StatusCode::OK, 0));
    assert_eq!(list["lastfm_available"], true);

    w.heard_before("alice", 3).await;
    let put = |token: &str| Some(json!({"token": token}));
    let uri = "/api/sinks/listenbrainz/token";
    assert_eq!(w.call("PUT", uri, &w.alice, put("bad")).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(w.call("PUT", uri, &w.alice, put("down")).await.0, StatusCode::BAD_GATEWAY);
    let (status, lb) = w.call("PUT", uri, &w.alice, put("good")).await;
    assert_eq!(status, StatusCode::OK, "{lb}");
    assert_eq!(
        (lb["account_name"].as_str(), lb["enabled"].as_bool(), lb["state"].as_str(), lb["base_url"].as_str()),
        (Some("lb-name"), Some(true), Some("active"), Some("https://api.listenbrainz.org"))
    );
    // What was heard before goes there when asked for, once; a guest's as well as a member's.
    let past = format!("/api/sinks/{}/past", lb["id"].as_str().unwrap());
    let waiting = w.call("GET", &past, &w.alice, None).await;
    assert_eq!(waiting, (StatusCode::OK, json!({"listens": 3, "from_there": 0})), "said before it is done");
    assert_eq!(w.call("GET", &past, &w.bob, None).await.0, StatusCode::NOT_FOUND);
    let too = format!("{past}?from_there=true");
    assert_eq!(w.call("POST", &too, &w.alice, None).await.0, StatusCode::CONFLICT, "nobody knows that it is empty");
    let (status, sent) = w.call("POST", &past, &w.alice, None).await;
    assert_eq!((status, &sent), (StatusCode::OK, &json!({"queued": 3, "minutes": 1})));
    assert_eq!(w.call("POST", &past, &w.alice, None).await.1["queued"], 0, "each of them once");
    assert_eq!(w.call("POST", &past, &w.bob, None).await.0, StatusCode::NOT_FOUND);
    let (_, list) = w.call("GET", "/api/sinks", &w.alice, None).await;
    assert_eq!(list["accounts"][0]["listens"], json!([{"state": "pending", "count": 3}]));

    // The same address again replaces the token; another server is another account.
    let (_, again) = w.call("PUT", uri, &w.alice, put("good")).await;
    assert_eq!(again["id"], lb["id"]);
    let koito = Some(json!({"token": "good", "url": "https://koito.example/apis/listenbrainz/", "backfill_since": 0}));
    let (status, k) = w.call("PUT", uri, &w.alice, koito).await;
    assert_eq!((status, k["base_url"].as_str()), (StatusCode::OK, Some("https://koito.example/apis/listenbrainz")));
    assert_ne!(k["id"], lb["id"]);
    let bad_url = Some(json!({"token": "good", "url": "ftp://nope"}));
    assert_eq!(w.call("PUT", uri, &w.alice, bad_url).await.0, StatusCode::UNPROCESSABLE_ENTITY);

    // Last.fm: start, not approved yet, someone else's token, approved.
    let (status, started) = w.call("POST", "/api/sinks/lastfm/start", &w.alice, Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK);
    let finish = Some(json!({"token": started["token"]}));
    assert_eq!(w.call("POST", "/api/sinks/lastfm/finish", &w.alice, finish.clone()).await.0, StatusCode::CONFLICT);
    assert_eq!(w.call("POST", "/api/sinks/lastfm/finish", &w.bob, finish.clone()).await.0, StatusCode::NOT_FOUND);
    w.links.approved.store(true, Ordering::SeqCst);
    let (status, lfm) = w.call("POST", "/api/sinks/lastfm/finish", &w.alice, finish.clone()).await;
    assert_eq!((status, lfm["account_name"].as_str()), (StatusCode::OK, Some("lfm-name")));
    assert_eq!(lfm["base_url"], "https://ws.audioscrobbler.com/2.0");
    assert_eq!(w.call("POST", "/api/sinks/lastfm/finish", &w.alice, finish).await.0, StatusCode::NOT_FOUND, "used up");

    let (_, list) = w.call("GET", "/api/sinks", &w.alice, None).await;
    let text = list.to_string();
    assert_eq!(list["accounts"].as_array().unwrap().len(), 3);
    assert!(!text.contains("good") && !text.contains("sk-secret"), "no credential in {text}");

    // Switches, retry and removal, by account; bob has none of it.
    let at = |id: &serde_json::Value, action: &str| format!("/api/sinks/{}{action}", id.as_str().unwrap());
    let (status, no) = w.call("POST", &at(&lfm["id"], "/past"), &w.alice, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "Last.fm takes nothing old: {no}");
    let (status, off) = w.call("POST", &at(&lfm["id"], "/disable"), &w.alice, None).await;
    assert_eq!((status, off["enabled"].as_bool()), (StatusCode::OK, Some(false)));
    let (status, on) = w.call("POST", &at(&lfm["id"], "/enable"), &w.alice, None).await;
    assert_eq!((status, on["enabled"].as_bool()), (StatusCode::OK, Some(true)));
    let (status, retried) = w.call("POST", &at(&lb["id"], "/retry"), &w.alice, None).await;
    assert_eq!((status, retried["due"].as_u64()), (StatusCode::OK, Some(0)));
    for (method, uri) in [
        ("POST", at(&lfm["id"], "/disable")),
        ("POST", at(&lfm["id"], "/enable")),
        ("POST", at(&lfm["id"], "/retry")),
        ("DELETE", at(&lfm["id"], "")),
    ] {
        assert_eq!(w.call(method, &uri, &w.bob, None).await.0, StatusCode::NOT_FOUND, "bob: {method} {uri}");
    }
    assert_eq!(w.call("GET", "/api/sinks", &w.bob, None).await.1["accounts"], json!([]));
    assert_eq!(w.call("DELETE", &at(&lb["id"], ""), &w.alice, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(w.call("DELETE", &at(&lb["id"], ""), &w.alice, None).await.0, StatusCode::NOT_FOUND);
    let (_, list) = w.call("GET", "/api/sinks", &w.alice, None).await;
    assert_eq!(list["accounts"].as_array().unwrap().len(), 2, "the Koito account is still there");
    assert_eq!(w.call("POST", "/api/sinks/nowhere/enable", &w.alice, None).await.0, StatusCode::BAD_REQUEST);
    // A non-admin can't read everyone's outbox.
    assert_eq!(w.call("GET", "/api/admin/sinks", &w.alice, None).await.0, StatusCode::FORBIDDEN);
}

fn upload(uri: &str, key: &str, files: &[(&str, &str)]) -> Request<Body> {
    let mut body = String::new();
    for (name, content) in files {
        write!(
            body,
            "--XyZ\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/json\r\n\r\n{content}\r\n"
        )
        .unwrap();
    }
    body.push_str("--XyZ--\r\n");
    Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {key}"))
        .header(header::CONTENT_TYPE, "multipart/form-data; boundary=XyZ")
        .body(Body::from(body))
        .unwrap()
}

impl World {
    /// Poll import `id` until it is no longer running.
    async fn finished(&self, id: &str, key: &str) -> Value {
        for _ in 0..200 {
            let (status, s) = self.call("GET", &format!("/api/imports/{id}"), key, None).await;
            assert_eq!(status, StatusCode::OK, "{s}");
            if s["state"] != "running" {
                return s;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("import {id} never finished");
    }
}

#[tokio::test]
async fn listen_imports_run_in_the_background_and_are_ones_own() {
    for guest in [false, true] {
        listen_imports_run_in_the_background_and_are_ones_own_for(World::of(guest).await).await;
    }
}

async fn listen_imports_run_in_the_background_and_are_ones_own_for(w: World) {
    let (status, started) =
        w.send(upload("/api/imports?format=lastfm", &w.alice_scrobbler, &[("a.json", "12345"), ("b.json", "1")])).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{started}");
    let id = started["id"].as_str().unwrap().to_owned();
    let done = w.finished(&id, &w.alice).await;
    assert_eq!(done["state"], "done");
    let rows: Vec<_> = done["reports"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["name"].as_str().unwrap(), r["rows"].as_u64().unwrap()))
        .collect();
    assert_eq!(rows, [("a.json", 5), ("b.json", 1)]);
    assert!(done["finished_at"].is_i64());

    // Bob can't see it; it is in alice's list.
    assert_eq!(w.call("GET", &format!("/api/imports/{id}"), &w.bob, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.call("GET", "/api/imports", &w.bob, None).await.1, json!([]));
    assert_eq!(w.call("GET", "/api/imports", &w.alice, None).await.1.as_array().unwrap().len(), 1);

    // A failing file stops the import and says why.
    let (_, started) =
        w.send(upload("/api/imports?format=maloja", &w.alice, &[("boom", "x"), ("later.json", "x")])).await;
    let failed = w.finished(started["id"].as_str().unwrap(), &w.alice).await;
    assert_eq!(failed["state"], "failed");
    assert!(failed["error"].as_str().unwrap().contains("unreadable export"));
    assert_eq!(failed["reports"], json!([]));

    // No file, an unknown format, and the spool is cleaned up.
    assert_eq!(w.send(upload("/api/imports?format=lastfm", &w.alice, &[])).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(w.send(upload("/api/imports?format=winamp", &w.alice, &[("a", "b")])).await.0, StatusCode::BAD_REQUEST);
    let spool = w.dir.path().join("spool");
    for _ in 0..100 {
        if std::fs::read_dir(&spool).unwrap().count() == 0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("spooled uploads are removed when done");
}

/// G-002 (owner, 2026-12-11: imports are resumable): a job a restart interrupted after its first
/// file continues at start-up (`imports::resume`): the done file isn't read again, the rest is,
/// and the job ends `done` with every report.
#[tokio::test]
async fn an_interrupted_import_continues_after_a_restart() {
    let w = World::new().await;
    let alice = w.store.user_by_name("alice").await.unwrap().unwrap().id;
    // The state a crash leaves: a running job, file 0 read, file 1 not, both still spooled.
    let mut tx = w.store.write().await.unwrap();
    let names = vec!["a.json".to_owned(), "b.json".to_owned()];
    let (job, uid) = tx.create_import_job(alice, ImportFormat::LastFm, &names, false).await.unwrap();
    let first = ImportFileReport { name: "a.json".into(), rows: 99, ..ImportFileReport::default() };
    tx.import_file_done(job, 0, &serde_json::to_string(&first).unwrap()).await.unwrap();
    tx.commit().await.unwrap();
    let spool = w.dir.path().join("spool");
    let dir = spool.join(format!("import-{uid}"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("0"), "x").unwrap(); // would report 1 row if read again
    std::fs::write(dir.join("1"), "123").unwrap();

    // "Restart": a fresh state over the same database and spool.
    let mut state = common::state(w.store.clone(), w.dir.path(), Deployment::local(), false);
    state.ports = Ports::new(w.links.clone(), Arc::new(FakeImports)).with_spool(spool.clone());
    chorus_api::imports::resume(&Arc::new(state)).await;

    let done = w.finished(&uid.to_string(), &w.alice).await;
    assert_eq!(done["state"], "done", "{done}");
    let rows: Vec<_> = done["reports"].as_array().unwrap().iter().map(|r| r["rows"].as_u64().unwrap()).collect();
    assert_eq!(rows, [99, 3], "file 0 kept its report (not read again), file 1 was read");
    // Removed just after the job is said to be done.
    for _ in 0..100 {
        if !dir.exists() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("the spool goes when the job ends");
}

#[tokio::test]
async fn an_app_signs_itself_out_and_a_browser_does_not_do_it_this_way() {
    let w = World::new().await;
    assert_eq!(w.call("POST", "/api/device/sign-out", &w.alice_session, None).await.0, StatusCode::FORBIDDEN);
    assert_eq!(w.call("GET", "/api/sinks", &w.alice, None).await.0, StatusCode::OK);
    assert_eq!(w.call("POST", "/api/device/sign-out", &w.alice, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(w.call("GET", "/api/sinks", &w.alice, None).await.0, StatusCode::UNAUTHORIZED, "its key is gone");
    assert_eq!(w.call("GET", "/api/sinks", &w.bob, None).await.0, StatusCode::OK, "only its own");
}

#[tokio::test]
async fn an_admin_sets_the_servers_lastfm_account() {
    let w = World::new().await;
    let mut tx = w.store.write().await.unwrap();
    let root = tx.create_user(&chorus_domain::user::UserName::parse("root").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let admin = session(&w.store, root).await;
    let app = |secret: &str| Some(json!({ "api_key": "key", "shared_secret": secret }));
    let uri = "/api/admin/lastfm";
    assert_eq!(w.call("PUT", uri, &w.alice_session, app("good")).await.0, StatusCode::FORBIDDEN);
    assert_eq!(w.call("PUT", uri, &admin, app("good")).await.0, StatusCode::NO_CONTENT);
    assert_eq!(w.call("PUT", uri, &admin, app("")).await.0, StatusCode::BAD_REQUEST);
    let (status, refused) = w.call("PUT", uri, &admin, app("bad")).await;
    assert!(status.is_client_error(), "{status} {refused}");
}
