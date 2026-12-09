//! End-to-end: a store with one indexed file, the `/rest` router, real HTTP requests (in process).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chorus_auth::{Authenticator, ServerKey, app_password};
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::path::{LibPath, LibRoot};
use chorus_domain::secret::Secret;
use chorus_domain::time::{DurationMs, UnixMs};
use chorus_services::scrobble::Scrobbles;
use chorus_services::transcode::Transcoder;
use chorus_store::{EditionFacts, NewLocalFile, Store, StoreOptions, TagArtist, TagFacts};
use chorus_subsonic::{SubsonicState, router};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

/// The router, the temp dir, query auth for a Subsonic-app device, and for a scrobbler device.
async fn fixture() -> (axum::Router, tempfile::TempDir, String, String) {
    let (app, dir, auth, pano, _) = fixture_with_scrobbles().await;
    (app, dir, auth, pano)
}

/// [`fixture`], plus the scrobble service to inspect what was stored.
async fn fixture_with_scrobbles() -> (axum::Router, tempfile::TempDir, String, String, Scrobbles) {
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
        raw_tags: None,
        tags: TagFacts {
            title: "Odessa".into(),
            artists: a.clone(),
            album: "Swim".into(),
            album_artists: a,
            disc: Some(1),
            track: Some(1),
            edition: EditionFacts::dated(2010),
            recording_mbid: None,
            release_mbid: None,
            isrcs: Vec::new(),
        },
    };
    let mut tx = store.write().await.unwrap();
    tx.upsert_local_file(&f, scan).await.unwrap();
    let user = tx.create_user("owner", true).await.unwrap();
    let app_kind = DeviceKind::SubsonicApp;
    let phone = tx.create_device(user, "phone", app_kind, app_kind.default_scopes(), true).await.unwrap();
    // A scrobbler that (unusually) has legacy login on: it can authenticate but not browse.
    let scrob = DeviceKind::Scrobbler;
    let pano = tx.create_device(user, "pano", scrob, scrob.default_scopes(), true).await.unwrap();
    tx.commit().await.unwrap();

    let key = ServerKey::load_or_create(&dir.path().join("server.key")).unwrap();
    let phone_pw = app_password(&key, &store.device(phone).await.unwrap().unwrap());
    let pano_pw = app_password(&key, &store.device(pano).await.unwrap().unwrap());
    let auth = Authenticator { store: store.clone(), key };
    let transcoder = Transcoder::new("ffmpeg", dir.path().join("cache"), 1 << 20).unwrap();
    let search = chorus_services::search::Search::once(store.clone()).await.unwrap();
    let scrobbles = Scrobbles::new(store.clone());
    let state = Arc::new(SubsonicState {
        store,
        search,
        root: LibRoot::new(lib).unwrap(),
        auth,
        transcoder,
        scrobbles: scrobbles.clone(),
    });
    let q = |pw: &Secret<String>| format!("u=owner&p={}&v=1.16.1&c=t&f=json", pw.expose());
    (router(state), dir, q(&phone_pw), q(&pano_pw), scrobbles)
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

#[tokio::test]
async fn browse_search_stream_and_cover() {
    let (app, _dir, auth, _) = fixture().await;
    let auth = auth.as_str();
    assert_eq!(json(&app, &format!("/rest/ping.view?{auth}")).await["status"], "ok");
    assert_eq!(json(&app, "/rest/ping?u=owner&p=bad&f=json").await["error"]["code"], 40);

    let albums = json(&app, &format!("/rest/getAlbumList2?{auth}&type=newest")).await;
    let album = &albums["albumList2"]["album"][0];
    assert_eq!(album["name"], "Swim");
    assert_eq!(album["duration"], 305);
    let id = album["id"].as_str().unwrap().to_owned();

    let page = json(&app, &format!("/rest/getAlbum?{auth}&id={id}")).await;
    let song = &page["album"]["song"][0];
    assert_eq!(song["title"], "Odessa");
    assert_eq!(song["contentType"], "audio/ogg");
    let song_id = song["id"].as_str().unwrap().to_owned();

    let all = json(&app, &format!("/rest/search3?{auth}&query=")).await;
    assert_eq!(all["searchResult3"]["song"].as_array().unwrap().len(), 1);

    let (status, bytes) = get(&app, &format!("/rest/stream?{auth}&id={song_id}"), Some("bytes=0-99")).await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(bytes.len(), 100);

    let (status, bytes) = get(&app, &format!("/rest/getCoverArt?{auth}&id={id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(bytes.starts_with(b"\x89PNG"));

    // An album id where a song is expected is "not found", never a different entity.
    assert_eq!(json(&app, &format!("/rest/getSong?{auth}&id={id}")).await["error"]["code"], 70);
    let (status, _) = get(&app, &format!("/rest/getNowPlaying?{auth}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn scopes_limit_what_a_device_may_do() {
    let (app, _dir, _, pano) = fixture().await;
    assert_eq!(json(&app, &format!("/rest/ping?{pano}")).await["status"], "ok");
    let refused = json(&app, &format!("/rest/getArtists?{pano}")).await;
    assert_eq!(refused["error"]["code"], 50, "{refused}");
    assert_eq!(json(&app, &format!("/rest/scrobble?{pano}&id=tr-1")).await["status"], "ok");
}

#[tokio::test]
async fn scrobble_submissions_are_listens_and_now_playing_is_not() {
    let (app, _dir, auth, _, scrobbles) = fixture_with_scrobbles().await;
    let owner = chorus_domain::id::Id::from_raw(1);
    let latest = || scrobbles.store().recent_listens(owner, chorus_store::ListenRange::Latest, 10);
    let t = 1_700_000_000_000_i64;
    assert_eq!(json(&app, &format!("/rest/scrobble?{auth}&id=tr-1&submission=false")).await["status"], "ok");
    assert_eq!(latest().await.unwrap().len(), 0);
    assert!(scrobbles.now_playing(owner, chorus_services::scrobble::now()).is_some());
    assert_eq!(json(&app, &format!("/rest/scrobble?{auth}&id=tr-1&time={t}")).await["status"], "ok");
    // Symfonium retrying the same submission: still one listen.
    assert_eq!(json(&app, &format!("/rest/scrobble?{auth}&id=tr-1&time={}", t + 2_000)).await["status"], "ok");
    let listens = latest().await.unwrap();
    assert_eq!(listens.len(), 1);
    assert_eq!((listens[0].at.0, listens[0].text.title()), (t, "Odessa"));
    assert!(listens[0].recording.is_some(), "a library track is linked at once");
    let missing = json(&app, &format!("/rest/scrobble?{auth}&id=tr-999")).await;
    assert_eq!(missing["error"]["code"], 70, "{missing}");
    // Review (session 004, night): a `time` in seconds (1970 read as ms) or years ahead is
    // refused, not stored as a listen that both services would refuse.
    for odd in [t / 1000, 9_000_000_000_000] {
        let r = json(&app, &format!("/rest/scrobble?{auth}&id=tr-1&time={odd}")).await;
        assert_eq!(r["error"]["code"], 0, "{odd}: {r}");
    }
    assert_eq!(latest().await.unwrap().len(), 1);
}

#[tokio::test]
async fn xml_is_the_default_format() {
    let (app, _dir, auth, _) = fixture().await;
    let auth = auth.replace("&f=json", "");
    let (_, body) = get(&app, &format!("/rest/getArtists?{auth}"), None).await;
    let xml = String::from_utf8(body).unwrap();
    assert!(
        xml.contains(r#"<artist id="ar-1" name="Caribou" albumCount="1">"#) || xml.contains(r#"name="Caribou""#),
        "{xml}"
    );
    assert!(xml.starts_with(r#"<?xml version="1.0" encoding="UTF-8"?><subsonic-response"#));
}

#[tokio::test]
async fn stars_are_likes_and_show_on_every_listing() {
    let (app, _dir, auth, pano, scrobbles) = fixture_with_scrobbles().await;
    let auth = auth.as_str();
    let owner = chorus_domain::id::Id::from_raw(1);
    // A scrobbler key may not star (likes need `playlists`).
    assert_eq!(json(&app, &format!("/rest/star?{pano}&id=tr-1")).await["error"]["code"], 50);
    // A bad id changes nothing, even next to a good one.
    assert_eq!(json(&app, &format!("/rest/star?{auth}&id=tr-1&id=tr-999")).await["error"]["code"], 70);
    assert_eq!(scrobbles.store().likes(owner, 10).await.unwrap().len(), 0);
    assert_eq!(json(&app, &format!("/rest/star?{auth}")).await["error"]["code"], 10);

    assert_eq!(json(&app, &format!("/rest/star?{auth}&id=tr-1&albumId=al-1&artistId=ar-1")).await["status"], "ok");
    let starred = json(&app, &format!("/rest/getStarred2?{auth}")).await;
    let lists = &starred["starred2"];
    assert_eq!(lists["song"][0]["title"], "Odessa", "{starred}");
    assert_eq!(lists["album"][0]["name"], "Swim");
    assert_eq!(lists["artist"][0]["name"], "Caribou");
    assert!(lists["song"][0]["starred"].as_str().unwrap().ends_with('Z'));
    let list = json(&app, &format!("/rest/getAlbumList2?{auth}&type=starred")).await;
    assert_eq!(list["albumList2"]["album"][0]["name"], "Swim", "{list}");
    let album = json(&app, &format!("/rest/getAlbum?{auth}&id=al-1")).await;
    assert!(album["album"]["starred"].is_string() && album["album"]["song"][0]["starred"].is_string(), "{album}");
    assert!(json(&app, &format!("/rest/getSong?{auth}&id=tr-1")).await["song"]["starred"].is_string());
    assert!(
        json(&app, &format!("/rest/search3?{auth}&query=")).await["searchResult3"]["song"][0]["starred"].is_string()
    );
    let likes = scrobbles.store().likes(owner, 10).await.unwrap();
    assert_eq!(likes.len(), 1);
    assert_eq!(likes[0].feeling, chorus_domain::like::Feeling::Love);

    assert_eq!(json(&app, &format!("/rest/unstar?{auth}&id=tr-1&albumId=al-1")).await["status"], "ok");
    let lists = json(&app, &format!("/rest/getStarred?{auth}")).await;
    assert_eq!(lists["starred"]["song"].as_array().unwrap().len(), 0, "{lists}");
    assert_eq!(lists["starred"]["album"].as_array().unwrap().len(), 0);
    assert_eq!(lists["starred"]["artist"].as_array().unwrap().len(), 1);
    assert!(json(&app, &format!("/rest/getSong?{auth}&id=tr-1")).await["song"].get("starred").is_none());
    assert_eq!(scrobbles.store().likes(owner, 10).await.unwrap().len(), 0);
}

/// `setRating` (A4): 1–5 sets, 0 removes, anything else is refused; a song's rating shows as
/// `userRating` wherever the song is listed, an album's and an artist's likewise.
#[tokio::test]
async fn ratings_are_set_shown_and_removed() {
    let (app, _dir, auth, pano, _scrobbles) = fixture_with_scrobbles().await;
    let auth = auth.as_str();
    // A scrobbler key may not rate (ratings need `playlists`, like stars).
    assert_eq!(json(&app, &format!("/rest/setRating?{pano}&id=tr-1&rating=3")).await["error"]["code"], 50);
    assert_eq!(json(&app, &format!("/rest/setRating?{auth}&id=tr-999&rating=3")).await["error"]["code"], 70);
    assert_eq!(json(&app, &format!("/rest/setRating?{auth}&id=tr-1&rating=6")).await["error"]["code"], 0);
    assert_eq!(json(&app, &format!("/rest/setRating?{auth}&id=tr-1")).await["error"]["code"], 10);

    for id in ["tr-1", "al-1", "ar-1"] {
        assert_eq!(json(&app, &format!("/rest/setRating?{auth}&id={id}&rating=4")).await["status"], "ok", "{id}");
    }
    assert_eq!(json(&app, &format!("/rest/getSong?{auth}&id=tr-1")).await["song"]["userRating"], 4);
    let album = json(&app, &format!("/rest/getAlbum?{auth}&id=al-1")).await;
    assert_eq!(album["album"]["userRating"], 4, "{album}");
    assert_eq!(album["album"]["song"][0]["userRating"], 4);
    let artist = json(&app, &format!("/rest/getArtist?{auth}&id=ar-1")).await;
    assert_eq!(artist["artist"]["userRating"], 4, "{artist}");

    assert_eq!(json(&app, &format!("/rest/setRating?{auth}&id=tr-1&rating=0")).await["status"], "ok");
    assert!(json(&app, &format!("/rest/getSong?{auth}&id=tr-1")).await["song"].get("userRating").is_none());
}
