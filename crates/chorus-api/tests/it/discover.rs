//! `/api/discover/*` (DISCOVERY.md §15, phase B1): searching the stream providers through the
//! server and their health, with a canned provider (no sidecar, no network).

use crate::common;
use std::sync::Arc;

use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_auth::register_device;
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::skip::{SkipKind, SkipSegment};
use chorus_services::discover::{Canned, Discover, StreamCache};
use chorus_store::testutil::{add_file, file, store};
use common::{json_of, req};
use http_body_util::BodyExt;
use serde_json::json;
use tower::ServiceExt;

#[tokio::test]
async fn search_answers_provider_rows_and_reports_every_provider() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let alice = tx.create_user(&chorus_domain::user::UserName::parse("alice").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let key = register_device(&store, alice, "phone", DeviceKind::ChorusApp).await.unwrap().api_key.expose().to_owned();
    let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    state.discover = Discover::new(
        vec![Arc::new(Canned::ytmusic(&[
            ("4IJI6soiQhI", "Karma Police", "Radiohead", 264),
            ("tIOBLlehkpA", "Karma Police (Live)", "Radiohead", 346),
            ("-UAm_4HI3qY", "Paranoid Android", "Radiohead", 387),
        ]))],
        None,
    );
    let app = router(Arc::new(state));

    let (status, body) = common::call(&app, req("GET", "/api/discover/search?q=karma%20police", &key, None)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let v = json_of(&body);
    assert_eq!(v["hits"].as_array().unwrap().len(), 2);
    let first = &v["hits"][0];
    assert_eq!((first["provider"].as_str(), first["kind"].as_str()), (Some("ytmusic"), Some("song")));
    assert_eq!(first["provider_ref"], "4IJI6soiQhI");
    assert_eq!(first["web_url"], "https://music.youtube.com/watch?v=4IJI6soiQhI");
    assert_eq!(v["hits"][1]["version"], "live");
    assert_eq!(v["providers"][0]["outcome"], "ok");
    assert_eq!(v["providers"][0]["hits"], 2);

    // A bad kind or an empty query is the caller's mistake.
    let (status, _) = common::call(&app, req("GET", "/api/discover/search?q=x&kinds=videos", &key, None)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = common::call(&app, req("GET", "/api/discover/search?q=%20", &key, None)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // No credential, no search.
    let (status, _) = common::call(&app, req("GET", "/api/discover/search?q=karma", "chk_nope", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, body) = common::call(&app, req("GET", "/api/discover/providers", &key, None)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let v = json_of(&body);
    assert_eq!(v["providers"][0]["state"], "ok");
    assert_eq!(v["extractor"], serde_json::Value::Null);
}

#[tokio::test]
async fn the_extractor_admin_routes_are_admin_only_and_say_when_updates_are_off() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let admin = tx.create_user(&chorus_domain::user::UserName::parse("root").unwrap(), true).await.unwrap();
    let bob = tx.create_user(&chorus_domain::user::UserName::parse("bob").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let (root, b) = (common::session(&store, admin).await, common::session(&store, bob).await);
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));

    let (status, body) = common::call(&app, req("GET", "/api/admin/extractor", &root, None)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let v = json_of(&body);
    assert_eq!((v["updates"].as_bool(), &v["extractor"]), (Some(false), &serde_json::Value::Null));
    let (status, _) = common::call(&app, req("GET", "/api/admin/extractor", &b, None)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let hold = serde_json::json!({"hold": true, "reason": "testing"});
    let (status, _) = common::call(&app, req("POST", "/api/admin/extractor/hold", &root, Some(&hold))).await;
    assert_eq!(status, StatusCode::CONFLICT, "no updater on this server");
    let (status, _) = common::call(&app, req("POST", "/api/admin/extractor/check", &b, None)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

/// The bytes a provider's file server gives (Range honoured by `ServeFile`, as theirs is).
pub async fn cdn(dir: &std::path::Path) -> (String, Vec<u8>) {
    let bytes: Vec<u8> = (0..50_000_u32).map(|i| u8::try_from(i % 251).unwrap()).collect();
    std::fs::write(dir.join("song.webm"), &bytes).unwrap();
    let app = axum::Router::new().fallback_service(tower_http::services::ServeDir::new(dir));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/song.webm", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await });
    (url, bytes)
}

/// B3's bar (DISCOVERY.md §16): a hit plays, can be liked and put in a playlist beside an owned
/// song, and the .m3u8 holds both. Until somebody keeps it, the library doesn't show it.
#[tokio::test]
async fn a_hit_plays_is_liked_and_shares_a_playlist_with_an_owned_song() {
    let dir = tempfile::tempdir().unwrap();
    let store = common::store(dir.path()).await;
    let owned = add_file(&store, &file("Sync/Burial/Untrue/02.opus", "Archangel", 2, Codec::Opus)).await.0;
    let owned = store.uids_of(&[owned]).await.unwrap()[&owned];
    let mut tx = store.write().await.unwrap();
    let alice = tx.create_user(&chorus_domain::user::UserName::parse("alice").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let key = common::session(&store, alice).await;
    let (url, bytes) = cdn(dir.path()).await;
    let talk = SkipSegment { start_ms: 0, end_ms: 9_000, kind: SkipKind::NonMusic };
    let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    let canned = Canned::ytmusic(&[("4IJI6soiQhI", "Karma Police", "Radiohead", 264)]).playing(url, "webm", vec![talk]);
    state.discover = Discover::new(vec![Arc::new(canned)], None);
    let kept = StreamCache::new(dir.path().join("kept"), 1_000_000).unwrap();
    state.discover.keep_streams(kept.clone());
    let app = router(Arc::new(state));
    let call = async |method: &str, uri: &str, body: Option<serde_json::Value>| {
        let (status, text) = common::call(&app, req(method, uri, &key, body.as_ref())).await;
        assert!(status.is_success(), "{method} {uri}: {status} {text}");
        if text.is_empty() { serde_json::Value::Null } else { json_of(&text) }
    };

    let found = call("GET", "/api/discover/search?q=karma", None).await;
    let hit = json!({ "hit": found["hits"][0]["hit"] });
    let placed = call("POST", "/api/discover/materialise", Some(hit.clone())).await;
    let track = &placed["track"];
    assert_eq!((&placed["owned_song"], &track["streamed"]), (&json!(false), &json!("ytmusic")));
    assert_eq!(call("POST", "/api/discover/materialise", Some(hit)).await["track"]["id"], track["id"], "once");
    let (status, _) =
        common::call(&app, req("POST", "/api/discover/materialise", &key, Some(&json!({"hit": "bm9wZQ.00"})))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "only this server's own hits");

    // It plays, whole and from the middle, and says what isn't music.
    let stream = track["stream_url"].as_str().unwrap();
    let get = async |range: Option<&str>| {
        let mut r = axum::http::Request::builder().uri(stream);
        if let Some(v) = range {
            r = r.header(axum::http::header::RANGE, v);
        }
        let resp = app.clone().oneshot(r.body(axum::body::Body::empty()).unwrap()).await.unwrap();
        (resp.status(), resp.into_body().collect().await.unwrap().to_bytes().to_vec())
    };
    assert_eq!(get(None).await, (StatusCode::OK, bytes.clone()));
    assert_eq!(get(Some("bytes=40000-")).await, (StatusCode::PARTIAL_CONTENT, bytes[40_000..].to_vec()));
    // Played once, it is here: the provider isn't needed again.
    let song_here = "ytmusic:4IJI6soiQhI".parse().unwrap();
    while kept.kept(&song_here).is_none() {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    std::fs::remove_file(dir.path().join("song.webm")).unwrap();
    assert_eq!(get(None).await, (StatusCode::OK, bytes.clone()));
    assert_eq!(get(Some("bytes=40000-")).await, (StatusCode::PARTIAL_CONTENT, bytes[40_000..].to_vec()));
    let skips = call("GET", &format!("/api/library/tracks/{}/skips", track["id"].as_str().unwrap()), None).await;
    assert_eq!(skips, json!([{"start_ms": 0, "end_ms": 9000, "kind": "non_music"}]));
    let edit = json!({"expect": 0, "op": {"op": "replace", "tracks": [track["id"]], "start": 0}});
    let (status, text) = common::call(&app, req("POST", "/api/queue", &key, Some(&edit))).await;
    assert_eq!(status, StatusCode::OK, "{text}");

    // Kept: loved, and in a playlist beside an owned song. The library's lists stay files only.
    let artists = async || {
        let v = call("GET", "/api/library/artists", None).await;
        v["items"].as_array().unwrap().iter().map(|a| a["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(artists().await, ["Burial"]);
    let song = track["recording"].as_str().unwrap();
    call("PUT", &format!("/api/likes/{song}"), Some(json!({"feeling": "love"}))).await;
    assert_eq!(artists().await, ["Burial"]);
    let list = call("POST", "/api/playlists", Some(json!({"name": "Night"}))).await;
    let entries = format!("/api/playlists/{}/entries", list["id"].as_str().unwrap());
    call("POST", &entries, Some(json!({"recordings": [owned, song]}))).await;
    chorus_services::playlist_files::sync::sync_configured(&store).await.unwrap();
    let m3u = std::fs::read_to_string(dir.path().join("lib/Playlists/alice/Night.m3u8")).unwrap();
    assert!(m3u.contains("\n../../Sync/Burial/Untrue/02.opus\n"), "{m3u}");
    assert!(m3u.contains(";remote=ytmusic:4IJI6soiQhI\nhttps://music.youtube.com/watch?v=4IJI6soiQhI\n"), "{m3u}");

    // Another player rewrites the file and drops our lines: the URL alone finds the song again.
    let bare = "#EXTM3U\nhttps://music.youtube.com/watch?v=4IJI6soiQhI\n../../Sync/Burial/Untrue/02.opus\n";
    std::fs::write(dir.path().join("lib/Playlists/alice/Night.m3u8"), bare).unwrap();
    chorus_services::playlist_files::sync::sync_configured(&store).await.unwrap();
    let list = call("GET", &format!("/api/playlists/{}", list["id"].as_str().unwrap()), None).await;
    let order: Vec<_> = list["entries"].as_array().unwrap().iter().map(|e| e["recording"].clone()).collect();
    assert_eq!(order, [json!(song), json!(owned)], "{list}");
}

/// An app is told how to get a stream by itself only where that is as good as the server's [G-450]: not for
/// a file, not when a transcode is wanted, not once the song is here.
#[tokio::test]
async fn an_app_is_told_how_to_look_a_stream_up_by_itself() {
    let dir = tempfile::tempdir().unwrap();
    let store = common::store(dir.path()).await;
    let file = add_file(&store, &file("Sync/Burial/Untrue/02.opus", "Archangel", 2, Codec::Opus)).await.1;
    let file = store.uids_of(&[file]).await.unwrap()[&file];
    let mut tx = store.write().await.unwrap();
    let alice = tx.create_user(&chorus_domain::user::UserName::parse("alice").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let key = common::session(&store, alice).await;
    let (url, _) = cdn(dir.path()).await;
    let client = json!({"name_id": 101, "host": "www.youtube.com", "context": {"client": {"clientName": "VISIONOS"}}});
    let canned = Canned {
        clients: vec![serde_json::from_value(client.clone()).unwrap()],
        ..Canned::ytmusic(&[("4IJI6soiQhI", "Karma Police", "Radiohead", 264)]).playing(url, "webm", Vec::new())
    };
    let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    state.discover = Discover::new(vec![Arc::new(canned)], None);
    let kept = StreamCache::new(dir.path().join("kept"), 1_000_000).unwrap();
    state.discover.keep_streams(kept.clone());
    let app = router(Arc::new(state));
    let call = async |method: &str, uri: &str, body: Option<serde_json::Value>| {
        let (status, text) = common::call(&app, req(method, uri, &key, body.as_ref())).await;
        assert!(status.is_success(), "{method} {uri}: {status} {text}");
        if text.is_empty() { serde_json::Value::Null } else { json_of(&text) }
    };
    let ask_the_server = json!({"video": null, "clients": []});

    assert_eq!(call("GET", &format!("/api/library/tracks/{file}/look-up"), None).await, ask_the_server);
    let found = call("GET", "/api/discover/search?q=karma", None).await;
    let hit = json!({ "hit": found["hits"][0]["hit"] });
    let track = call("POST", "/api/discover/materialise", Some(hit)).await["track"].clone();
    let look_up = format!("/api/library/tracks/{}/look-up", track["id"].as_str().unwrap());
    let by_itself = json!({"video": "4IJI6soiQhI", "clients": [client]});
    assert_eq!(call("GET", &look_up, None).await, by_itself);

    let quality = |q: &str| Some(json!({"stream_quality": {"wifi": q, "mobile": q}}));
    call("PATCH", "/api/me/settings", quality("mp3_low")).await;
    assert_eq!(call("GET", &look_up, None).await, ask_the_server, "the server makes the MP3");
    call("PATCH", "/api/me/settings", quality("original")).await;
    assert_eq!(call("GET", &look_up, None).await, by_itself);

    let played = app.clone().oneshot(req("GET", track["stream_url"].as_str().unwrap(), "", None)).await.unwrap();
    assert_eq!(played.status(), StatusCode::OK);
    played.into_body().collect().await.unwrap();
    while kept.kept(&"ytmusic:4IJI6soiQhI".parse().unwrap()).is_none() {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert_eq!(call("GET", &look_up, None).await, ask_the_server, "it is here");
}

/// A made-up address is refused before anything is fetched (its good answers: discover/cover.rs).
#[tokio::test]
async fn a_found_picture_needs_a_signed_address() {
    let (store, dir) = store().await;
    let app = router(Arc::new(common::state(store, dir.path(), Deployment::local(), false)));
    let (status, _) = common::call(&app, req("GET", "/cover/found/made-up", "", None)).await;
    assert!(status.is_client_error(), "{status}");
}
