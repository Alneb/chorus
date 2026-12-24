//! ListenBrainz's playlists API over chorus's playlists.

use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::http::{Fixture, fixture, get, json_of, send, submit};
use crate::metadata::app_key;
use crate::pano::{PEBBLE, TIDE, known_song};

fn song(mbid: &str, title: Option<&str>) -> Value {
    json!({ "identifier": [format!("https://musicbrainz.org/recording/{mbid}")], "title": title, "creator": title })
}

/// A JSPF as a client posts it.
fn jspf(title: &str, songs: &[Value]) -> Value {
    json!({ "playlist": { "title": title, "track": songs } })
}

async fn posted(f: &Fixture, key: &str, path: &str, body: &Value) -> (StatusCode, Value) {
    let (s, b) = send(&f.app, submit(&format!("/1/playlist/{path}"), Some(key), body)).await;
    (s, json_of(&b))
}

async fn titles(f: &Fixture, key: &str, id: &str) -> Vec<String> {
    let (s, b) = send(&f.app, get(&format!("/1/playlist/{id}"), Some(key))).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let tracks = json_of(&b)["playlist"]["track"].clone();
    tracks.as_array().unwrap().iter().map(|t| t["title"].as_str().unwrap().to_owned()).collect()
}

#[tokio::test]
async fn a_playlist_is_made_edited_and_deleted() {
    let f = fixture().await;
    known_song(&f).await;
    let key = app_key(&f).await;
    // The library's own song needs only its id; another one its words too.
    let (s, b) = posted(&f, &key, "create", &jspf("Shore", &[song(PEBBLE, None)])).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let id = b["playlist_mbid"].as_str().unwrap().to_owned();
    let unknown = "55555555-5555-4555-8555-555555555555";
    assert_eq!(
        posted(&f, &key, &format!("{id}/item/add"), &jspf("", &[song(unknown, None)])).await.0,
        StatusCode::BAD_REQUEST
    );
    let more = jspf("", &[song(unknown, Some("Gull")), song(TIDE, Some("Kelp"))]);
    assert_eq!(posted(&f, &key, &format!("{id}/item/add"), &more).await.0, StatusCode::OK);
    let first = jspf("", &[song("66666666-6666-4666-8666-666666666666", Some("Foam"))]);
    assert_eq!(posted(&f, &key, &format!("{id}/item/add/0"), &first).await.0, StatusCode::OK);
    assert_eq!(titles(&f, &key, &id).await, ["Foam", "Pebble", "Gull", "Kelp"]);

    // The first two behind what is then the first of the others.
    let step = json!({ "from": 0, "to": 1, "count": 2 });
    assert_eq!(posted(&f, &key, &format!("{id}/item/move"), &step).await.0, StatusCode::OK);
    assert_eq!(titles(&f, &key, &id).await, ["Gull", "Foam", "Pebble", "Kelp"]);
    let stale = json!({ "index": 2, "count": 1, "mbid": unknown });
    assert_eq!(posted(&f, &key, &format!("{id}/item/delete"), &stale).await.0, StatusCode::BAD_REQUEST);
    let gone = json!({ "index": 2, "count": 2 });
    assert_eq!(posted(&f, &key, &format!("{id}/item/delete"), &gone).await.0, StatusCode::OK);
    assert_eq!(posted(&f, &key, &format!("{id}/item/delete"), &gone).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(titles(&f, &key, &id).await, ["Gull", "Foam"]);

    assert_eq!(posted(&f, &key, &format!("edit/{id}"), &jspf("Coast", &[])).await.0, StatusCode::OK);
    let (s, b) = posted(&f, &key, &format!("{id}/copy"), &json!({})).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(titles(&f, &key, b["playlist_mbid"].as_str().unwrap()).await, ["Gull", "Foam"]);
    let (s, b) = send(&f.app, get(&format!("/1/playlist/{id}/xspf"), Some(&key))).await;
    assert!(s == StatusCode::OK && b.contains("Foam"), "{b}");

    let (_, b) = send(&f.app, get("/1/user/owner/playlists?count=1", Some(&key))).await;
    let list = json_of(&b);
    assert_eq!((&list["playlist_count"], &list["count"]), (&json!(2), &json!(1)));
    let shown = &list["playlists"][0]["playlist"];
    assert_eq!((&shown["title"], &shown["creator"], &shown["track"]), (&json!("Coast"), &json!("owner"), &json!([])));
    for (path, count) in [
        ("user/owner/playlists/search?query=copy", 1),
        ("playlist/search?query=coast", 2),
        ("user/owner/playlists?tag=sea&tag=sand", 0),
        ("user/owner/playlists/createdfor", 0),
        ("user/owner/playlists/recommendations", 0),
        ("user/owner/playlists/collaborator", 0),
    ] {
        let (s, b) = send(&f.app, get(&format!("/1/{path}"), Some(&key))).await;
        assert_eq!((s, &json_of(&b)["playlist_count"]), (StatusCode::OK, &json!(count)), "{path}");
    }

    assert_eq!(posted(&f, &key, &format!("{id}/delete"), &json!({})).await.0, StatusCode::OK);
    let (s, b) = send(&f.app, get(&format!("/1/playlist/{id}"), Some(&key))).await;
    assert_eq!((s, &json_of(&b)["code"]), (StatusCode::NOT_FOUND, &json!(404)));
}

#[tokio::test]
async fn playlists_need_their_scope_and_their_user() {
    let f = fixture().await;
    let key = app_key(&f).await;
    let empty = jspf("Shore", &[]);
    // A scrobbler's key reads and changes no playlists.
    assert_eq!(posted(&f, &f.key, "create", &empty).await.0, StatusCode::FORBIDDEN);
    assert_eq!(send(&f.app, get("/1/user/owner/playlists", Some(&f.key))).await.0, StatusCode::FORBIDDEN);
    assert_eq!(send(&f.app, get("/1/user/other/playlists", Some(&key))).await.0, StatusCode::NOT_FOUND);
    assert_eq!(send(&f.app, get("/1/playlist/nonsense", Some(&key))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(send(&f.app, get("/1/playlist/search?query=ab", Some(&key))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(posted(&f, &key, "create", &jspf(" ", &[])).await.0, StatusCode::BAD_REQUEST);
    let mut with = empty;
    with["playlist"]["extension"] = json!({ "https://musicbrainz.org/doc/jspf#playlist": { "created_for": "other" } });
    assert_eq!(posted(&f, &key, "create", &with).await.0, StatusCode::FORBIDDEN);
}
