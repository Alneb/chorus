//! Sync over real HTTP: `/api/sync` paging, privacy and resets; `/api/events` pushes and closes
//! when the device is revoked.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chorus_api::mode::Deployment;
use chorus_api::{ApiState, router};
use chorus_auth::{ServerKey, new_api_key};
use chorus_domain::device::DeviceKind;
use chorus_domain::entity::User;
use chorus_domain::id::Id;
use chorus_domain::path::LibRoot;
use chorus_services::transcode::Transcoder;
use chorus_store::{Store, StoreOptions};
use futures_util::{SinkExt, StreamExt};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tower::ServiceExt;

fn state(store: Store, dir: &std::path::Path) -> ApiState {
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    ApiState {
        search: chorus_services::search::Search::empty(store.clone()),
        scrobbles: chorus_services::scrobble::Scrobbles::new(store.clone()),
        scans: chorus_services::scans::Scans::new(store.clone()),
        background: chorus_services::background::Background::new(store.clone()),
        store,
        root: LibRoot::new(dir.join("lib")).unwrap(),
        transcoder: Transcoder::new("ffmpeg", dir.join("cache"), 1 << 20).unwrap(),
        art: chorus_services::art::ArtCache::new(dir.join("art-cache"), 1 << 20).unwrap(),
        key: ServerKey::load_or_create(&dir.join("server.key")).unwrap(),
        deployment: Deployment::local(),
        connect: chorus_services::connect::Hub::new(),
        secure_cookies: false,
        public_origin: "http://127.0.0.1:4533".into(),
        logouts: tokio::sync::watch::Sender::new(0),
        device_login: chorus_api::pairing::DeviceLogin::new(None, None),
        forwarded_for: chorus_api::client_addr::ForwardedFor::none(),
        ports: chorus_api::ports::Ports::none(),
        server_settings: tokio::sync::watch::Sender::new(chorus_domain::settings::ServerSettings::default()),
        discover: chorus_services::discover::Discover::none(),
    }
}

/// A first-party device for `user`, returning its bearer key.
async fn device(store: &Store, user: Id<User>, name: &str) -> (Id<chorus_domain::entity::Device>, String) {
    let mut tx = store.write().await.unwrap();
    let k = DeviceKind::ChorusApp;
    let id = tx.create_device(user, name, k, k.default_scopes(), false).await.unwrap();
    let (key, hash) = new_api_key().unwrap();
    tx.add_api_key(id, &hash).await.unwrap();
    tx.commit().await.unwrap();
    (id, key.expose().to_owned())
}

async fn sync(app: &axum::Router, key: &str, query: &str) -> (StatusCode, Value) {
    let req = Request::get(format!("/api/sync{query}"))
        .header(header::AUTHORIZATION, format!("Bearer {key}"))
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
async fn pull_pages_hides_other_users_and_resets_foreign_cursors() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
    let mut tx = store.write().await.unwrap();
    let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    let bob = tx.create_user(&chorus_domain::user::UserName::parse("bob").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let (_, key) = device(&store, owner, "tui").await; // one change per device
    device(&store, owner, "phone").await;
    device(&store, bob, "bobs-phone").await; // private to bob, the newest seq
    let latest = *store.subscribe().borrow();
    let app = router(Arc::new(state(store, dir.path())));

    let (st, page) = sync(&app, &key, "").await;
    assert_eq!(st, StatusCode::OK, "{page}");
    let seqs: Vec<i64> = page["changes"].as_array().unwrap().iter().map(|c| c["seq"].as_i64().unwrap()).collect();
    assert_eq!(seqs.len(), 2, "owner's two devices, not bob's: {page}");
    assert!(page["changes"].as_array().unwrap().iter().all(|c| c["entity"] == "device"));
    // Bob's trailing change is skipped over: the cursor lands on `latest`, nothing is left.
    assert_eq!(page["cursor"], latest);
    assert_eq!(page["more"], false);
    assert_eq!(page["reset"], false);

    // Paging: one at a time, following the cursor.
    let (_, p1) = sync(&app, &key, "?limit=1").await;
    assert_eq!(p1["more"], true);
    assert_eq!(p1["cursor"], seqs[0]);
    let (_, p2) = sync(&app, &key, &format!("?since={}&limit=1", seqs[0])).await;
    assert_eq!(p2["changes"][0]["seq"], seqs[1]);

    // Caught up: empty, same cursor.
    let (_, p3) = sync(&app, &key, &format!("?since={latest}")).await;
    assert_eq!(p3["changes"].as_array().unwrap().len(), 0);
    assert_eq!(p3["cursor"], latest);

    // A cursor this database never issued (restored backup, another server): re-snapshot.
    let (_, p4) = sync(&app, &key, &format!("?since={}", latest + 100)).await;
    assert_eq!(p4["reset"], true);
    assert_eq!(p4["cursor"], latest);

    // One it issued, with the time of another change: the log was restored and grew past it.
    let mark = p3["mark"].as_i64().unwrap();
    let (_, same) = sync(&app, &key, &format!("?since={latest}&mark={mark}")).await;
    assert_eq!(same["reset"], false);
    let (_, other) = sync(&app, &key, &format!("?since={latest}&mark={}", mark - 1)).await;
    assert_eq!((&other["reset"], &other["mark"]), (&json!(true), &json!(mark)));
}

/// The next sync message (`hello`/`changed`), skipping pings and Connect messages; `None` on close or timeout.
async fn next_text<S>(ws: &mut S, wait: Duration) -> Option<Result<Value, u16>>
where
    S: StreamExt<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    loop {
        let msg = tokio::time::timeout(wait, ws.next()).await.ok()??.ok()?;
        match msg {
            Message::Text(t) => {
                let v: Value = serde_json::from_str(&t).unwrap();
                // Sync messages only; Chorus Connect's (`welcome`, `devices`, `player`) are tested in connect.rs.
                if v["type"] == "hello" || v["type"] == "changed" {
                    return Some(Ok(v));
                }
            }
            Message::Close(f) => return Some(Err(f.map_or(0, |f| f.code.into()))),
            _ => {}
        }
    }
}

#[tokio::test]
async fn push_announces_visible_changes_and_closes_on_revocation() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
    let mut tx = store.write().await.unwrap();
    let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    let bob = tx.create_user(&chorus_domain::user::UserName::parse("bob").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    chorus_store::testutil::seed_lib(&store, &dir.path().join("lib")).await;
    let scan = store.begin_scan(chorus_store::testutil::DIR).await.unwrap();
    let mut tx = store.write().await.unwrap();
    tx.upsert_local_file(&crate::connect::track(1), scan).await.unwrap();
    tx.commit().await.unwrap();
    let (tui, key) = device(&store, owner, "tui").await;
    let app = router(Arc::new(state(store.clone(), dir.path())));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
    });

    // Without credentials the upgrade is refused before any socket exists.
    let anon = tokio_tungstenite::connect_async(format!("ws://{addr}/api/events")).await;
    assert!(anon.is_err());

    let mut req = format!("ws://{addr}/api/events").into_client_request().unwrap();
    req.headers_mut().insert(header::AUTHORIZATION, format!("Bearer {key}").parse().unwrap());
    let (mut ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    let hello = next_text(&mut ws, Duration::from_secs(2)).await.unwrap().unwrap();
    assert_eq!(hello["type"], "hello");

    // Bob's private change wakes nobody else.
    device(&store, bob, "bobs-phone").await;
    assert!(next_text(&mut ws, Duration::from_millis(600)).await.is_none(), "pushed another user's change");

    // The owner's own change is announced.
    device(&store, owner, "phone").await;
    let pushed = next_text(&mut ws, Duration::from_secs(2)).await.unwrap().unwrap();
    assert_eq!(pushed["type"], "changed");
    assert_eq!(pushed["latest"], *store.subscribe().borrow());

    // Songs' files alone (a loudness run): the first is announced, the next ones wait together…
    let files = async || {
        let mut tx = store.write().await.unwrap();
        tx.set_loudness(Id::from_raw(1), None).await.unwrap();
        tx.commit().await.unwrap();
    };
    files().await;
    assert_eq!(next_text(&mut ws, Duration::from_secs(2)).await.unwrap().unwrap()["type"], "changed");
    files().await;
    assert!(next_text(&mut ws, Duration::from_millis(900)).await.is_none(), "every measured song woke the client");
    // …and never hold up anything else, which takes them along.
    device(&store, owner, "tablet").await;
    let pushed = next_text(&mut ws, Duration::from_secs(2)).await.unwrap().unwrap();
    assert_eq!(pushed["latest"], *store.subscribe().borrow());
    // What was held is announced in the end without another commit.
    files().await;
    let pushed = next_text(&mut ws, Duration::from_secs(12)).await.unwrap().unwrap();
    assert_eq!(pushed["latest"], *store.subscribe().borrow());

    // Revoking the socket's own device closes it with 4401.
    let mut tx = store.write().await.unwrap();
    tx.revoke_device(tui).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(next_text(&mut ws, Duration::from_secs(2)).await, Some(Err(4401)));
    let _ = ws.close(None).await;
}

#[tokio::test]
async fn a_session_socket_needs_the_public_origin_and_closes_at_logout() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
    let mut tx = store.write().await.unwrap();
    let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), false).await.unwrap();
    let hash = chorus_auth::hash_api_key("cookie-token");
    tx.create_session(&hash, owner, chorus_store::SessionMethod::Password, i64::MAX).await.unwrap();
    tx.commit().await.unwrap();
    let app = router(Arc::new(state(store, dir.path())));
    let http = app.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
    });
    let socket = |origin: &str| {
        let mut req = format!("ws://{addr}/api/events").into_client_request().unwrap();
        req.headers_mut().insert(header::COOKIE, "chorus_session=cookie-token".parse().unwrap());
        req.headers_mut().insert(header::ORIGIN, origin.parse().unwrap());
        tokio_tungstenite::connect_async(req)
    };

    // A sibling subdomain's page riding the cookie is refused before the upgrade.
    assert!(socket("http://evil.127.0.0.1:4533").await.is_err(), "foreign origin");
    let (mut ws, _) = socket("http://127.0.0.1:4533").await.unwrap();
    assert_eq!(next_text(&mut ws, Duration::from_secs(2)).await.unwrap().unwrap()["type"], "hello");

    // Logging out wakes the socket at once (not after the 60 s re-check).
    let out = Request::post("/auth/logout").header(header::COOKIE, "chorus_session=cookie-token");
    assert_eq!(http.oneshot(out.body(Body::empty()).unwrap()).await.unwrap().status(), StatusCode::NO_CONTENT);
    assert_eq!(next_text(&mut ws, Duration::from_secs(2)).await, Some(Err(4401)));
}

/// The next message of `kind`, others skipped; `None` when none came in time.
async fn next_push<S>(ws: &mut S, kind: &str, wait: Duration) -> Option<Value>
where
    S: StreamExt<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    let found = async {
        while let Some(Ok(msg)) = ws.next().await {
            if let Message::Text(t) = msg {
                let v: Value = serde_json::from_str(&t).unwrap();
                if v["type"] == kind {
                    return Some(v);
                }
            }
        }
        None
    };
    tokio::time::timeout(wait, found).await.ok().flatten()
}

/// What moves is pushed (docs/REFACTOR-downloads-live.md): the download list says it changed, and
/// each listener hears of their own streams, nobody of another's.
#[tokio::test]
async fn downloads_and_loading_streams_are_pushed_to_whom_they_concern() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
    let mut tx = store.write().await.unwrap();
    let mut people = Vec::new();
    for (name, admin) in [("owner", true), ("bob", false)] {
        let user = tx.create_user(&chorus_domain::user::UserName::parse(name).unwrap(), admin).await.unwrap();
        let hash = chorus_auth::hash_api_key(name);
        tx.create_session(&hash, user, chorus_store::SessionMethod::Password, i64::MAX).await.unwrap();
        people.push(user);
    }
    let streamed = tx
        .materialise_stream(&chorus_store::NewStream {
            stream: "ytmusic:4IJI6soiQhI".parse().unwrap(),
            title: "Near Dark".into(),
            artists: vec![chorus_store::testutil::artist("Burial")],
            album: Some("Untrue".into()),
            year: None,
            duration: None,
            place: chorus_store::TrackPlace::default(),
        })
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let [owner, bob] = people[..] else { unreachable!() };
    let state = state(store.clone(), dir.path());
    let board = state.discover.streams_board().clone();
    let app = router(Arc::new(state));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
    });
    let socket = async |token: &str| {
        let mut req = format!("ws://{addr}/api/events").into_client_request().unwrap();
        req.headers_mut().insert(header::COOKIE, format!("chorus_session={token}").parse().unwrap());
        req.headers_mut().insert(header::ORIGIN, "http://127.0.0.1:4533".parse().unwrap());
        tokio_tungstenite::connect_async(req).await.unwrap().0
    };
    let (mut owners, mut bobs) = (socket("owner").await, socket("bob").await);
    let soon = Duration::from_secs(3);
    assert!(
        next_push(&mut owners, "hello", soon).await.is_some() && next_push(&mut bobs, "hello", soon).await.is_some()
    );

    let mut tx = store.write().await.unwrap();
    assert_eq!(tx.ask_downloads(owner, &[streamed.recording], None).await.unwrap(), 1);
    tx.commit().await.unwrap();
    let push = next_push(&mut owners, "downloads", soon).await.unwrap();
    assert_eq!((&push["changed"], &push["now"]), (&Value::Bool(true), &Value::Null));

    let curators = next_push(&mut bobs, "downloads", Duration::from_secs(1)).await;
    assert!(curators.is_none(), "who can't read the list hears nothing of it: {curators:?}");

    let stream = board.watch(Some(bob), streamed.track);
    let push = next_push(&mut bobs, "streams", soon).await.unwrap();
    assert_eq!(push["items"][0]["phase"], "resolving");
    drop(stream);
    let push = next_push(&mut bobs, "streams", soon).await.unwrap();
    assert_eq!(push["items"], serde_json::json!([]), "it ended");
    let quiet = next_push(&mut owners, "streams", Duration::from_secs(1)).await;
    assert!(quiet.is_none(), "not even an administrator is sent another's streams: {quiet:?}");
}

/// A guest hears of their own lists, devices and streams, and of nothing that happens in the library or
/// to anybody else.
#[tokio::test]
async fn a_guest_is_told_of_their_own_changes_alone() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
    let mut tx = store.write().await.unwrap();
    let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    let friend = tx.create_user(&chorus_domain::user::UserName::parse("friend").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    chorus_store::testutil::seed_lib(&store, &dir.path().join("lib")).await;
    let (_, owners) = device(&store, owner, "tui").await;
    let (phone, key) = device(&store, friend, "phone").await;
    // As a member: a star on the library's album and a playlist of the owner's.
    let scan = store.begin_scan(chorus_store::testutil::DIR).await.unwrap();
    let mut tx = store.write().await.unwrap();
    tx.upsert_local_file(&crate::connect::track(1), scan).await.unwrap();
    tx.star_artist(friend, Id::from_raw(1), true).await.unwrap();
    let shared = tx.create_playlist(owner, None, "Shared").await.unwrap();
    tx.set_playlist_member(owner, shared, friend, Some(chorus_domain::playlist::Role::Editor)).await.unwrap();
    let own = tx.create_playlist(friend, None, "Mine").await.unwrap();
    tx.commit().await.unwrap();
    let mut tx = store.write().await.unwrap();
    tx.set_guest(friend, true).await.unwrap();
    tx.commit().await.unwrap();

    let state = state(store.clone(), dir.path());
    let board = state.discover.streams_board().clone();
    let app = router(Arc::new(state));
    let told = async |query: &str| {
        let (status, page) = sync(&app, &key, query).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        page
    };
    let page = told("").await;
    let changes: Vec<_> =
        page["changes"].as_array().unwrap().iter().map(|c| (c["entity"].clone(), c["id"].clone())).collect();
    let (phone, own_id) = (store.device(phone).await.unwrap().unwrap().uid, store.uid_of(own).await.unwrap().unwrap());
    assert_eq!(
        changes,
        [
            (json!("device"), json!(phone)),
            (json!("playlist"), json!(own_id)),
            // That they are a guest now.
            (json!("settings"), json!(null)),
        ],
        "theirs, and nothing else: {page}"
    );
    assert_eq!(page["cursor"], page["latest"]);
    let (_, all) = sync(&app, &owners, "").await;
    assert!(all["changes"].as_array().unwrap().iter().any(|c| c["entity"] == "recording"), "{all}");

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let served = app.clone();
    tokio::spawn(async move {
        axum::serve(listener, served.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
    });
    let socket = async |key: &str| {
        let mut req = format!("ws://{addr}/api/events").into_client_request().unwrap();
        req.headers_mut().insert(header::AUTHORIZATION, format!("Bearer {key}").parse().unwrap());
        tokio_tungstenite::connect_async(req).await.unwrap().0
    };
    let soon = Duration::from_secs(3);
    let announce =
        |name: &str| Message::text(json!({ "type": "announce", "name": name, "can_play": true }).to_string());
    let mut owners_player = socket(&owners).await;
    owners_player.send(announce("the owner's")).await.unwrap();
    assert_eq!(players(&mut owners_player).await, ["the owner's"], "there before the guest looks");
    let mut ws = socket(&key).await;
    ws.send(announce("the guest's")).await.unwrap();
    assert_eq!(players(&mut ws).await, ["the guest's"], "the owner's player isn't theirs");

    // The owner's library, playlists and downloads move; the guest's socket stays still.
    let mut tx = store.write().await.unwrap();
    tx.set_loudness(Id::from_raw(1), None).await.unwrap();
    tx.upsert_local_file(&crate::connect::track(2), scan).await.unwrap();
    tx.rename_playlist(owner, shared, "Shared, renamed").await.unwrap();
    tx.ask_downloads(owner, &[Id::from_raw(1)], None).await.unwrap();
    tx.commit().await.unwrap();
    let quiet = anything_but(&mut ws, &["devices", "player", "welcome", "hello"], Duration::from_secs(2)).await;
    assert!(quiet.is_none(), "{quiet:?}");

    let mut tx = store.write().await.unwrap();
    tx.rename_playlist(friend, own, "Ours").await.unwrap();
    tx.commit().await.unwrap();
    let pushed = next_push(&mut ws, "changed", soon).await.unwrap();
    let since = format!("?since={}", page["cursor"]);
    let page = told(&since).await;
    assert_eq!(page["changes"].as_array().unwrap().len(), 1, "{page}");
    assert_eq!((&page["changes"][0]["id"], &page["cursor"]), (&json!(own_id), &pushed["latest"]));

    let stream = board.watch(Some(friend), Id::from_raw(1));
    let push = next_push(&mut ws, "streams", soon).await.unwrap();
    assert_eq!(push["items"][0]["phase"], "resolving");
    drop(stream);
}

/// The players a socket is told of, once there are any: the first list comes before one announces itself.
async fn players<S>(ws: &mut S) -> Vec<String>
where
    S: StreamExt<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    loop {
        let told = next_push(ws, "devices", Duration::from_secs(3)).await.unwrap();
        let names: Vec<_> =
            told["endpoints"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap().to_owned()).collect();
        if !names.is_empty() {
            return names;
        }
    }
}

/// The next message of a kind not in `known`; `None` when none came in time.
async fn anything_but<S>(ws: &mut S, known: &[&str], wait: Duration) -> Option<Value>
where
    S: StreamExt<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    let found = async {
        while let Some(Ok(msg)) = ws.next().await {
            if let Message::Text(t) = msg {
                let v: Value = serde_json::from_str(&t).unwrap();
                if !known.iter().any(|k| v["type"] == *k) {
                    return Some(v);
                }
            }
        }
        None
    };
    tokio::time::timeout(wait, found).await.ok().flatten()
}

/// A page never sees the socket's pings, so the server says in words that it is there; an app sees them.
#[tokio::test]
async fn a_browser_hears_that_the_server_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
    let mut tx = store.write().await.unwrap();
    let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    let (token, hash) = chorus_auth::new_session_token().unwrap();
    tx.create_session(&hash, owner, chorus_store::SessionMethod::Password, i64::MAX).await.unwrap();
    tx.commit().await.unwrap();
    let (_, key) = device(&store, owner, "tui").await;
    let state = state(store, dir.path());
    let origin = state.public_origin.clone();
    let app = router(Arc::new(state));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
    });
    let hears = async |name: header::HeaderName, value: String| {
        let mut req = format!("ws://{addr}/api/events").into_client_request().unwrap();
        req.headers_mut().insert(name, value.parse().unwrap());
        req.headers_mut().insert(header::ORIGIN, origin.parse().unwrap());
        let (mut ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
        while let Ok(Some(Ok(msg))) = tokio::time::timeout(Duration::from_millis(1500), ws.next()).await {
            if msg.to_text().is_ok_and(|t| t == r#"{"type":"alive"}"#) {
                return true;
            }
        }
        false
    };
    assert!(hears(header::COOKIE, format!("chorus_session={}", token.expose())).await);
    assert!(!hears(header::AUTHORIZATION, format!("Bearer {key}")).await);
}
