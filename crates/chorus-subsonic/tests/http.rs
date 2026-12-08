//! End-to-end: a store with one indexed file, the `/rest` router, real HTTP requests (in process).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chorus_domain::audio::Codec;
use chorus_domain::path::{LibPath, LibRoot};
use chorus_domain::secret::Secret;
use chorus_domain::time::{DurationMs, UnixMs};
use chorus_services::transcode::Transcoder;
use chorus_store::{NewLocalFile, Store, StoreOptions, TagArtist, TagFacts};
use chorus_subsonic::auth::Credentials;
use chorus_subsonic::{SubsonicState, router};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

async fn fixture() -> (axum::Router, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let lib = dir.path().join("lib");
    std::fs::create_dir_all(lib.join("Sync/Caribou/Swim")).unwrap();
    std::fs::write(lib.join("Sync/Caribou/Swim/01.opus"), vec![7_u8; 4096]).unwrap();
    std::fs::write(lib.join("Sync/Caribou/Swim/cover.png"), b"\x89PNG fake").unwrap();
    let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
    let scan = store.begin_scan().await.unwrap();
    let a = vec![TagArtist { name: "Caribou".into(), join: String::new(), mbid: None }];
    let f = NewLocalFile {
        path: LibPath::existing("Sync/Caribou/Swim/01.opus").unwrap(),
        codec: Codec::Opus,
        size: 4096,
        mtime: UnixMs(1),
        duration: Some(DurationMs(305_000)),
        bitrate_kbps: Some(160),
        sample_rate: Some(48_000),
        channels: Some(2),
        has_lrc: false,
        tags: TagFacts {
            title: "Odessa".into(),
            artists: a.clone(),
            album: "Swim".into(),
            album_artists: a,
            disc: Some(1),
            track: Some(1),
            year: Some(2010),
            recording_mbid: None,
            release_mbid: None,
            isrc: None,
        },
    };
    let mut tx = store.write().await.unwrap();
    tx.upsert_local_file(&f, scan).await.unwrap();
    tx.commit().await.unwrap();
    let credentials = Credentials { user: "owner".into(), password: Secret::new("pw".into()), api_key: None };
    let transcoder = Transcoder::new("ffmpeg", dir.path().join("cache"), 1 << 20).unwrap();
    let state = Arc::new(SubsonicState { store, root: LibRoot::new(lib).unwrap(), credentials, transcoder });
    (router(state), dir)
}

async fn get(app: &axum::Router, uri: &str, range: Option<&str>) -> (StatusCode, Vec<u8>) {
    let mut req = Request::get(uri);
    if let Some(r) = range {
        req = req.header(header::RANGE, r);
    }
    let resp = app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
    let status = resp.status();
    (status, resp.into_body().collect().await.unwrap().to_bytes().to_vec())
}

async fn json(app: &axum::Router, uri: &str) -> Value {
    let (_, body) = get(app, uri, None).await;
    let v: Value = serde_json::from_slice(&body).unwrap();
    v["subsonic-response"].clone()
}

const AUTH: &str = "u=owner&p=pw&v=1.16.1&c=t&f=json";

#[tokio::test]
async fn browse_search_stream_and_cover() {
    let (app, _dir) = fixture().await;
    assert_eq!(json(&app, &format!("/rest/ping.view?{AUTH}")).await["status"], "ok");
    assert_eq!(json(&app, "/rest/ping?u=owner&p=bad&f=json").await["error"]["code"], 40);

    let albums = json(&app, &format!("/rest/getAlbumList2?{AUTH}&type=newest")).await;
    let album = &albums["albumList2"]["album"][0];
    assert_eq!(album["name"], "Swim");
    assert_eq!(album["duration"], 305);
    let id = album["id"].as_str().unwrap().to_owned();

    let page = json(&app, &format!("/rest/getAlbum?{AUTH}&id={id}")).await;
    let song = &page["album"]["song"][0];
    assert_eq!(song["title"], "Odessa");
    assert_eq!(song["contentType"], "audio/ogg");
    let song_id = song["id"].as_str().unwrap().to_owned();

    let all = json(&app, &format!("/rest/search3?{AUTH}&query=")).await;
    assert_eq!(all["searchResult3"]["song"].as_array().unwrap().len(), 1);

    let (status, bytes) = get(&app, &format!("/rest/stream?{AUTH}&id={song_id}"), Some("bytes=0-99")).await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(bytes.len(), 100);

    let (status, bytes) = get(&app, &format!("/rest/getCoverArt?{AUTH}&id={id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(bytes.starts_with(b"\x89PNG"));

    // An album id where a song is expected is "not found", never a different entity.
    assert_eq!(json(&app, &format!("/rest/getSong?{AUTH}&id={id}")).await["error"]["code"], 70);
    let (status, _) = get(&app, &format!("/rest/getNowPlaying?{AUTH}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn xml_is_the_default_format() {
    let (app, _dir) = fixture().await;
    let (_, body) = get(&app, "/rest/getArtists?u=owner&p=pw", None).await;
    let xml = String::from_utf8(body).unwrap();
    assert!(
        xml.contains(r#"<artist id="ar-1" name="Caribou" albumCount="1">"#) || xml.contains(r#"name="Caribou""#),
        "{xml}"
    );
    assert!(xml.starts_with(r#"<?xml version="1.0" encoding="UTF-8"?><subsonic-response"#));
}
