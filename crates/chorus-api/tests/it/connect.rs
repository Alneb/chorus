//! Chorus Connect end to end: the versioned queue over REST, and presence, remote control and
//! transfer between two real WebSocket clients.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::http::header;
use chorus_api::mode::Deployment;
use chorus_api::{ApiState, router};
use chorus_auth::{ServerKey, new_api_key};
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::entity::User;
use chorus_domain::id::Id;
use chorus_domain::path::LibPath;
use chorus_domain::time::{DurationMs, UnixMs};
use chorus_services::connect::Hub;
use chorus_services::transcode::Transcoder;
use chorus_store::{EditionFacts, NewLocalFile, Store, StoreOptions, TagArtist, TagFacts};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

pub(crate) fn track(n: u32) -> NewLocalFile {
    let a = vec![TagArtist { name: "Caribou".into(), join: String::new(), mbid: None }];
    NewLocalFile {
        path: LibPath::existing(format!("Sync/Caribou/Swim/{n:02}.opus")).unwrap(),
        codec: Codec::Opus,
        size: 2048,
        mtime: UnixMs(1),
        duration: Some(DurationMs(300_000)),
        bitrate_kbps: Some(160),
        sample_rate: None,
        channels: None,
        has_lrc: false,
        raw_tags: None,
        tags: TagFacts {
            title: format!("Song {n}"),
            artists: a.clone(),
            album: "Swim".into(),
            album_artists: a,
            disc: None,
            track: Some(n),
            edition: EditionFacts::dated(2010),
            recording_mbid: None,
            release_mbid: None,
            isrcs: Vec::new(),
            composers: Vec::new(),
            genres: Vec::new(),
        },
    }
}

async fn device(store: &Store, user: Id<User>, name: &str, kind: DeviceKind) -> String {
    let mut tx = store.write().await.unwrap();
    let id = tx.create_device(user, name, kind, kind.default_scopes(), false).await.unwrap();
    let (key, hash) = new_api_key().unwrap();
    tx.add_api_key(id, &hash).await.unwrap();
    tx.commit().await.unwrap();
    key.expose().to_owned()
}

/// The phone's connection breaks (no goodbye) and it comes back: the same device, still the player.
#[tokio::test]
async fn a_player_whose_connection_broke_is_the_player_when_it_returns() {
    plays_on_after(None).await;
}

/// A page that opens a new connection in place of its old one says so as it closes it.
#[tokio::test]
async fn a_player_that_replaces_its_connection_is_still_the_player() {
    let frame = CloseFrame { code: CloseCode::from(4000), reason: "".into() };
    plays_on_after(Some(Message::Close(Some(frame)))).await;
}

async fn plays_on_after(last_words: Option<Message>) {
    let (_dir, addr, _store, [phone_key, tui_key, _]) = serve().await;
    let hello = json!({"type": "announce", "name": "phone", "can_play": true, "instance": "phone-1"});
    let mut tui = connect(addr, &tui_key).await;
    let mut phone = connect(addr, &phone_key).await;
    let phone_id = expect(&mut phone, "welcome").await["endpoint"].clone();
    say(&mut phone, hello.clone()).await;
    say(&mut phone, json!({"type": "claim", "position_ms": 0, "entry": null})).await;
    let epoch = loop {
        let p = expect(&mut tui, "player").await;
        if p["active"] == phone_id {
            break p["epoch"].clone();
        }
    };
    if let Some(words) = last_words {
        phone.send(words).await.unwrap();
    }
    drop(phone);
    loop {
        let d = expect(&mut tui, "devices").await;
        if d["endpoints"][0]["presence"] == "reconnecting" {
            break;
        }
    }
    let mut phone = connect(addr, &phone_key).await;
    let provisional = expect(&mut phone, "welcome").await["endpoint"].clone();
    assert_ne!(provisional, phone_id);
    say(&mut phone, hello).await;
    assert_eq!(expect(&mut phone, "welcome").await["endpoint"], phone_id);
    say(&mut phone, json!({"type": "state", "epoch": epoch, "playing": true, "position_ms": 5_000, "entry": null}))
        .await;
    let p = loop {
        let p = expect(&mut tui, "player").await;
        if p["position_ms"].as_u64().unwrap() >= 5_000 {
            break p;
        }
    };
    assert_eq!((&p["active"], &p["epoch"], &p["playing"]), (&phone_id, &epoch, &json!(true)));
}

/// A well-formed track uuid that names nothing.
const STRANGER: &str = "0190f3a4-7b2c-7d3e-8f40-123456789abc";

/// A served app with an owner, two tracks and three devices.
async fn serve() -> (tempfile::TempDir, SocketAddr, Store, [String; 3]) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("lib")).unwrap();
    let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
    chorus_store::testutil::seed_lib(&store, &dir.path().join("lib")).await;
    let scan = store.begin_scan(chorus_store::testutil::DIR).await.unwrap();
    let mut tx = store.write().await.unwrap();
    tx.upsert_local_file(&track(1), scan).await.unwrap();
    tx.upsert_local_file(&track(2), scan).await.unwrap();
    let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let phone = device(&store, owner, "phone", DeviceKind::ChorusApp).await;
    let tui = device(&store, owner, "tui", DeviceKind::ChorusApp).await;
    let pano = device(&store, owner, "pano", DeviceKind::Scrobbler).await;
    let state = ApiState {
        search: chorus_services::search::Search::empty(store.clone()),
        scrobbles: chorus_services::scrobble::Scrobbles::new(store.clone()),
        scans: chorus_services::scans::Scans::new(store.clone()),
        lists: chorus_services::listing::Lists::default(),
        background: chorus_services::background::Background::new(store.clone()),
        store: store.clone(),
        transcoder: Transcoder::new("ffmpeg", dir.path().join("cache"), 1 << 20).unwrap(),
        art: chorus_services::art::ArtCache::new(dir.path().join("art-cache"), 1 << 20).unwrap(),
        key: ServerKey::load_or_create(&dir.path().join("server.key")).unwrap(),
        deployment: Deployment::local(),
        connect: Hub::new(),
        secure_cookies: false,
        public_origin: "http://127.0.0.1:4533".into(),
        logouts: tokio::sync::watch::Sender::new(0),
        device_login: chorus_api::pairing::DeviceLogin::new(None, None),
        forwarded_for: chorus_api::client_addr::ForwardedFor::none(),
        ports: chorus_api::ports::Ports::none(),
        server_settings: tokio::sync::watch::Sender::new(chorus_domain::settings::ServerSettings::default()),
        discover: chorus_services::discover::Discover::none(),
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = router(Arc::new(state));
    tokio::spawn(async move {
        axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
    });
    (dir, addr, store, [phone, tui, pano])
}

/// A tiny HTTP/1.1 client over the same socket address (keeps the test on one real server).
async fn http(addr: SocketAddr, method: &str, path: &str, key: &str, body: Option<Value>) -> (u16, Value) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {key}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    s.write_all(req.as_bytes()).await.unwrap();
    let mut raw = String::new();
    s.read_to_string(&mut raw).await.unwrap();
    let status: u16 = raw[9..12].parse().unwrap();
    let (_, payload) = raw.split_once("\r\n\r\n").unwrap();
    (status, serde_json::from_str(payload).unwrap_or(Value::Null))
}

async fn connect(addr: SocketAddr, key: &str) -> Ws {
    let mut req = format!("ws://{addr}/api/events").into_client_request().unwrap();
    req.headers_mut().insert(header::AUTHORIZATION, format!("Bearer {key}").parse().unwrap());
    tokio_tungstenite::connect_async(req).await.unwrap().0
}

/// The next text message whose `type` is `kind`, skipping others; panics after 2 s.
async fn expect(ws: &mut Ws, kind: &str) -> Value {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(2), ws.next())
            .await
            .unwrap_or_else(|_| panic!("no `{kind}` message within 2 s"))
            .unwrap()
            .unwrap();
        if let Message::Text(t) = msg {
            let v: Value = serde_json::from_str(&t).unwrap();
            if v["type"] == kind {
                return v;
            }
        }
    }
}

async fn say(ws: &mut Ws, msg: Value) {
    ws.send(Message::Text(msg.to_string().into())).await.unwrap();
}

/// Whoever has the queue go on by itself gets songs like the last one after it; nobody else does.
#[tokio::test]
async fn the_queue_goes_on_with_similar_songs_for_those_who_want_it() {
    let (_dir, addr, store, [phone, tui, _]) = serve().await;
    // The list below has two songs: something has to be left to follow it.
    let scan = store.begin_scan(chorus_store::testutil::DIR).await.unwrap();
    let mut tx = store.write().await.unwrap();
    for n in 3..=4 {
        tx.upsert_local_file(&track(n), scan).await.unwrap();
    }
    tx.commit().await.unwrap();
    let all: Vec<String> = store.tracks_page(10, 0).await.unwrap().iter().map(|t| t.uid.to_string()).collect();
    let mut watching = connect(addr, &tui).await;
    expect(&mut watching, "welcome").await;
    let two = json!({"expect": 0, "op": {"op": "replace", "tracks": [all[1], all[0]], "start": 1}});
    let (st, q) = http(addr, "POST", "/api/queue", &phone, Some(two)).await;
    assert_eq!((st, q["entries"].as_array().unwrap().len()), (200, 2), "off unless asked for");

    // Switched on while the last song plays: it goes on from there, and the other devices see it.
    let (st, _) = http(addr, "PATCH", "/api/me/settings", &phone, Some(json!({"keep_playing": true}))).await;
    assert_eq!(st, 200);
    let queue = loop {
        let said = expect(&mut watching, "queue").await;
        if said["queue"]["version"].as_u64() == Some(2) {
            break said["queue"].clone();
        }
    };
    let tracks: Vec<&str> = queue["entries"].as_array().unwrap().iter().map(|e| e["track"].as_str().unwrap()).collect();
    assert_eq!((tracks[1], &queue["current"]), (all[0].as_str(), &q["current"]), "what plays is left alone");
    assert_eq!(tracks.len(), all.len(), "every other song of the artist, each once: {tracks:?}");
}

#[tokio::test]
async fn the_queue_is_versioned_and_stale_edits_get_409() {
    let (_dir, addr, store, [phone, tui, pano]) = serve().await;
    let (st, q) = http(addr, "GET", "/api/queue", &phone, None).await;
    assert_eq!((st, q["version"].as_u64()), (200, Some(0)));

    let tracks: Vec<String> = store.tracks_page(10, 0).await.unwrap().iter().map(|t| t.uid.to_string()).collect();
    let replace = json!({"expect": 0, "op": {"op": "replace", "tracks": tracks, "start": 0}});
    let (st, q) = http(addr, "POST", "/api/queue", &phone, Some(replace)).await;
    assert_eq!(st, 200, "{q}");
    assert_eq!(q["version"], 1);
    assert_eq!(q["current"], q["entries"][0]["id"]);

    // The TUI, still at version 0, is refused and handed the queue as it is now.
    let (st, body) = http(addr, "POST", "/api/queue", &tui, Some(json!({"expect": 0, "op": {"op": "clear"}}))).await;
    assert_eq!(st, 409, "{body}");
    assert_eq!(body["queue"]["version"], 1);

    let (st, body) = http(
        addr,
        "POST",
        "/api/queue",
        &tui,
        Some(json!({"expect": 1, "op": {"op": "append", "tracks": [STRANGER]}})),
    )
    .await;
    assert_eq!((st, &body["tracks"]), (422, &json!([STRANGER])));

    // A scrobbler key can't see or touch the queue.
    let (st, _) = http(addr, "GET", "/api/queue", &pano, None).await;
    assert_eq!(st, 403);
}

#[tokio::test]
async fn remote_control_transfer_and_a_player_leaving() {
    let (_dir, addr, _store, [phone_key, tui_key, _]) = serve().await;
    let mut phone = connect(addr, &phone_key).await;
    let mut tui = connect(addr, &tui_key).await;
    let phone_id = expect(&mut phone, "welcome").await["endpoint"].clone();
    let tui_id = expect(&mut tui, "welcome").await["endpoint"].clone();
    say(&mut phone, json!({"type": "announce", "name": "phone", "can_play": true})).await;
    say(&mut tui, json!({"type": "announce", "name": "tui", "can_play": true})).await;
    loop {
        let d = expect(&mut tui, "devices").await;
        if d["endpoints"].as_array().unwrap().len() == 2 {
            break;
        }
    }

    // The phone plays; the TUI sees it ("Playing on phone") and pauses it remotely.
    say(&mut phone, json!({"type": "state", "playing": true, "position_ms": 10_000, "entry": 0})).await;
    let p = expect(&mut tui, "player").await;
    assert_eq!((&p["active"], &p["playing"]), (&phone_id, &json!(true)));
    say(&mut tui, json!({"type": "command", "target": null, "command": {"kind": "pause"}})).await;
    let c = expect(&mut phone, "command").await;
    assert_eq!((&c["from"], &c["command"]), (&tui_id, &json!({"kind": "pause"})));

    // A malformed or forbidden message is answered with an error, and the socket stays up.
    say(&mut tui, json!({"type": "command", "target": null, "command": {"kind": "start", "position_ms": 0}})).await;
    assert!(expect(&mut tui, "error").await["message"].as_str().unwrap().contains("unreadable"));

    // Picked in the TUI's list, the TUI is told to start; the phone plays on until it answered.
    say(&mut tui, json!({"type": "transfer", "to": tui_id, "play": true})).await;
    let start = expect(&mut tui, "command").await;
    assert_eq!(start["command"]["kind"], "start");
    assert!(start["command"]["position_ms"].as_u64().unwrap() >= 10_000);
    loop {
        let p = expect(&mut phone, "player").await;
        assert_eq!(p["active"], phone_id);
        if p["moving_to"] == tui_id {
            break;
        }
    }
    say(&mut tui, json!({"type": "ack", "epoch": start["command"]["epoch"]})).await;
    assert_eq!(expect(&mut phone, "command").await["command"]["kind"], "stop");

    // The TUI (now the player) disconnects: the phone sees nothing playing, and the position
    // was saved for resuming.
    tui.close(None).await.unwrap();
    loop {
        let p = expect(&mut phone, "player").await;
        if p["active"].is_null() {
            assert_eq!(p["playing"], false);
            break;
        }
    }
    let (_, q) = http(addr, "GET", "/api/queue", &phone_key, None).await;
    // No queue row exists yet (nobody edited), so there was nothing to attach a position to.
    assert_eq!(q["position_ms"], 0);
}
