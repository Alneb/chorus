//! Albums and artists in full, over the API (docs/REFACTOR-discovery-unified.md §7b).

use std::sync::Arc;

use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::ports::Ports;
use chorus_api::router;
use chorus_domain::audio::Codec;
use chorus_domain::stream::{AlbumRef, ProviderId};
use chorus_services::discover::{Canned, Discover, RemoteAlbum};
use chorus_services::metadata::Metadata;
use chorus_services::metadata::fixed::FixedSource;
use chorus_store::testutil::{add_file, file};
use serde_json::{Value, json};

use crate::common::{self, json_of, req};

const PAGE: &str = "ytmusic:MPREb_untrue01";
const MBID: &str = "5b11f4ce-a62d-471e-81fc-a69a8278c7da";

/// A library with one song of Untrue, and a provider whose album page has two.
struct World {
    app: axum::Router,
    key: String,
    _dir: tempfile::TempDir,
}

impl World {
    async fn new(source: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = common::store(dir.path()).await;
        add_file(&store, &file("Sync/Burial/Untrue/02.opus", "Archangel", 2, Codec::Opus)).await;
        let mut tx = store.write().await.unwrap();
        let alice = tx.create_user(&chorus_domain::user::UserName::parse("alice").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        let key = common::session(&store, alice).await;
        let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
        let page = AlbumRef::parse(ProviderId::YtMusic, "MPREb_untrue01").unwrap();
        let songs = [("4IJI6soiQhI", "Archangel", "Burial", 200), ("tIOBLlehkpA", "Raver", "Burial", 310)];
        let mut canned = Canned::ytmusic(&songs);
        canned.album = Some(RemoteAlbum {
            target: page,
            title: "Untrue".into(),
            artists: vec!["Burial".into()],
            year: None,
            album_type: Some("Album".into()),
            thumbnail: Some("https://lh3.googleusercontent.com/abc=w60-h60".into()),
            tracks: canned.rows.clone(),
        });
        state.discover = Discover::new(vec![Arc::new(canned)], None);
        if source {
            let songs = [("Archangel", 200_000), ("Raver", 310_000), ("Nobody Has This", 1_000)];
            let fixed = FixedSource::release(MBID, "Untrue", "Burial", &songs).unwrap();
            state.ports = Ports::none().with_metadata(Metadata::new(store, vec![Arc::new(fixed)]));
        }
        Self { app: router(Arc::new(state)), key, _dir: dir }
    }

    async fn try_call(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, String) {
        common::call(&self.app, req(method, uri, &self.key, body.as_ref())).await
    }

    async fn call(&self, method: &str, uri: &str, body: Option<Value>) -> Value {
        let (status, text) = self.try_call(method, uri, body).await;
        assert!(status.is_success(), "{method} {uri}: {status} {text}");
        json_of(&text)
    }
}

/// `title: how it plays` of every row.
fn rows(album: &Value) -> Vec<String> {
    let tracks = album["tracks"].as_array().unwrap().iter();
    tracks.map(|t| format!("{}: {}", t["title"].as_str().unwrap(), t["play"]["kind"].as_str().unwrap())).collect()
}

#[tokio::test]
async fn an_album_of_ours_opens_whole_and_is_saved_whole() {
    let w = World::new(false).await;
    let albums = w.call("GET", "/api/library/albums", None).await;
    let id = albums["items"][0]["id"].as_str().unwrap().to_owned();
    let at = format!("/api/discover/album?at=chorus:{id}");
    let album = w.call("GET", &at, None).await;
    assert_eq!(rows(&album), ["Archangel: ours", "Raver: hit"], "{album}");
    assert_eq!((&album["list_from"], &album["complete"]), (&json!("ytmusic"), &json!(true)));

    let saved = w.call("POST", "/api/discover/save", Some(json!({"at": format!("chorus:{id}")}))).await;
    assert_eq!(saved, json!({"album": id, "songs": 1, "left": 0}));
    assert_eq!(rows(&w.call("GET", &at, None).await), ["Archangel: ours", "Raver: ours"], "its stream is here now");
    let again = w.call("POST", "/api/discover/save", Some(json!({"at": format!("chorus:{id}")}))).await;
    assert_eq!(again, json!({"album": id, "songs": 0, "left": 0}), "twice changes nothing");
    let stars = w.call("GET", "/api/stars", None).await.to_string();
    assert!(stars.contains("Untrue"), "loved: {stars}");
}

#[tokio::test]
async fn a_providers_album_opens_whole_and_bad_addresses_are_refused() {
    let w = World::new(false).await;
    let album = w.call("GET", &format!("/api/discover/album?at={PAGE}"), None).await;
    assert_eq!(album["tracks"].as_array().unwrap().len(), 2, "{album}");
    assert!(album["cover_url"].as_str().unwrap().starts_with("/cover/found/"), "through chorusd: {album}");
    assert_eq!(
        (&album["at"], &album["title"], &album["album_type"]),
        (&json!(PAGE), &json!("Untrue"), &json!("album"))
    );
    for (uri, want) in [
        ("/api/discover/album?at=nonsense", StatusCode::BAD_REQUEST),
        ("/api/discover/album?at=lastfm:1", StatusCode::BAD_REQUEST),
        ("/api/discover/album?at=ytmusic:MPREb_other001", StatusCode::NOT_FOUND),
        ("/api/discover/album?at=catalogue:1", StatusCode::NOT_FOUND),
        ("/api/discover/artist?at=musicbrainz:1", StatusCode::NOT_FOUND),
    ] {
        assert_eq!(w.try_call("GET", uri, None).await.0, want, "{uri}");
    }
}

#[tokio::test]
async fn a_song_only_a_source_lists_is_looked_for_and_never_chosen() {
    let w = World::new(true).await;
    let at = format!("musicbrainz:{MBID}");
    let album = w.call("GET", &format!("/api/discover/album?at={at}"), None).await;
    assert_eq!(rows(&album), ["Archangel: find", "Raver: find", "Nobody Has This: find"], "{album}");
    assert_eq!((&album["list_from"], &album["complete"]), (&json!("musicbrainz"), &json!(true)));

    let find = async |row: usize| {
        let id = &album["tracks"][row]["play"]["id"];
        w.call("POST", "/api/discover/find", Some(json!({ "id": id }))).await
    };
    let raver = find(1).await;
    assert_eq!((&raver["outcome"], &raver["offers"][0]["title"]), (&json!("found"), &json!("Raver")), "{raver}");
    assert!(raver["offers"][0]["hit"].is_string(), "it can be played");
    assert_eq!(find(2).await, json!({"outcome": "no_result", "offers": []}));
    let (status, _) = w.try_call("POST", "/api/discover/find", Some(json!({"id": "bm9wZQ.00"}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "only songs this server listed");

    let saved = w.call("POST", "/api/discover/save", Some(json!({ "at": at }))).await;
    assert_eq!(saved, json!({"album": null, "songs": 0, "left": 3}), "no stream is known");
}

#[tokio::test]
async fn an_artist_of_ours_shows_what_is_held() {
    let w = World::new(false).await;
    let artists = w.call("GET", "/api/library/artists", None).await;
    let id = artists["items"][0]["id"].as_str().unwrap();
    let artist = w.call("GET", &format!("/api/discover/artist?at=chorus:{id}"), None).await;
    assert_eq!((&artist["name"], &artist["complete"]), (&json!("Burial"), &json!(false)));
    assert_eq!((&artist["albums"][0]["title"], &artist["albums"][0]["held"]), (&json!("Untrue"), &json!(1)));
    let cover = artist["albums"][0]["cover_url"].as_str().unwrap();
    assert!(cover.starts_with("/cover/") && !cover.starts_with("/cover/found/"), "our own: {cover}");
}
