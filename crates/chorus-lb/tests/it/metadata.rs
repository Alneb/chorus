//! ListenBrainz's metadata questions, answered from the library.

use axum::http::StatusCode;
use chorus_auth::register_device;
use chorus_domain::device::DeviceKind;
use serde_json::json;

use crate::http::{Fixture, TS, fixture, get, json_of, send, submit};
use crate::pano::{FERNS, PEBBLE, TIDE, ferns, known_song};

/// The key of an app that may read the library and edit playlists.
pub(crate) async fn app_key(f: &Fixture) -> String {
    let app = register_device(f.scrobbles.store(), f.user, "App", DeviceKind::ChorusApp).await.unwrap();
    app.api_key.expose().to_owned()
}

#[tokio::test]
async fn the_library_answers_by_id_and_by_name() {
    let f = fixture().await;
    known_song(&f).await;
    let key = app_key(&f).await;
    let ask = async |path: &str| {
        let (s, b) = send(&f.app, get(path, Some(&key))).await;
        assert_eq!(s, StatusCode::OK, "{path}: {b}");
        json_of(&b)
    };
    let path = format!("/1/metadata/recording/?recording_mbids={PEBBLE},{TIDE}&inc=artist+release+tag");
    let songs = ask(&path).await;
    assert_eq!(songs.as_object().unwrap().len(), 1);
    let song = &songs[PEBBLE];
    assert_eq!((&song["recording"]["name"], &song["artist"]["name"]), (&json!("Pebble"), &json!("The Ferns")));
    assert_eq!(song["artist"]["artists"][0]["artist_mbid"], json!(FERNS));
    assert_eq!((&song["release"]["mbid"], &song["release"]["name"]), (&json!(TIDE), &json!("Tide")));
    let body = json!({ "recording_mbids": [PEBBLE, TIDE], "inc": "artist release tag" });
    let (_, posted) = send(&f.app, submit("/1/metadata/recording/", Some(&key), &body)).await;
    assert_eq!(json_of(&posted), songs);
    assert_eq!(ask(&format!("/1/metadata/artist/?artist_mbids={FERNS}")).await[0]["name"], json!("The Ferns"));
    assert_eq!(ask(&format!("/1/metadata/release_group/?release_group_mbids={TIDE}")).await, json!({}));

    let found = ask("/1/metadata/lookup/?artist_name=The+Ferns&recording_name=Pebble&metadata=true").await;
    assert_eq!((&found["recording_mbid"], &found["release_name"]), (&json!(PEBBLE), &json!("Tide")));
    assert_eq!(found["metadata"]["recording"]["name"], json!("Pebble"));
    let names = |title| json!({ "artist_name": "The Ferns", "recording_name": title });
    let body = json!({ "recordings": [names("Boulder"), names("Pebble")] });
    let (_, b) = send(&f.app, submit("/1/metadata/lookup/", Some(&key), &body)).await;
    let both = json_of(&b);
    assert_eq!((&both[0], &both[1]["recording_mbid"]), (&json!({}), &json!(PEBBLE)));

    for bad in ["recording/", "recording/?recording_mbids=x", "lookup/?artist_name=The+Ferns"] {
        let (s, b) = send(&f.app, get(&format!("/1/metadata/{bad}"), Some(&key))).await;
        assert_eq!((s, &json_of(&b)["code"]), (StatusCode::BAD_REQUEST, &json!(400)), "{bad}");
    }
    // A scrobbler's key may not read the library.
    assert_eq!(send(&f.app, get(&path, Some(&f.key))).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_listen_is_mapped_by_hand() {
    let f = fixture().await;
    known_song(&f).await;
    let listen = json!({ "listen_type": "single", "payload": [{ "listened_at": TS, "track_metadata": {
        "artist_name": "Someone", "track_name": "Untitled 4" } }] });
    assert_eq!(send(&f.app, submit("/1/submit-listens", Some(&f.key), &listen)).await.0, StatusCode::OK);
    let (_, b) = send(&f.app, get("/1/user/owner/listens", Some(&f.key))).await;
    let msid = json_of(&b)["payload"]["listens"][0]["recording_msid"].as_str().unwrap().to_owned();
    let mapping = format!("/1/metadata/get_manual_mapping/?recording_msid={msid}");
    assert_eq!(send(&f.app, get(&mapping, Some(&f.key))).await.0, StatusCode::NOT_FOUND);
    let to = |mbid: &str| json!({ "recording_msid": msid, "recording_mbid": mbid });
    let path = "/1/metadata/submit_manual_mapping/";
    assert_eq!(send(&f.app, submit(path, Some(&f.key), &to(TIDE))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(send(&f.app, submit(path, Some(&f.key), &to(PEBBLE))).await.0, StatusCode::OK);
    let (s, b) = send(&f.app, get(&mapping, Some(&f.key))).await;
    assert_eq!((s, &json_of(&b)["mapping"]["recording_mbid"]), (StatusCode::OK, &json!(PEBBLE)));

    // One the library linked by itself is no manual mapping.
    assert_eq!(send(&f.app, submit("/1/submit-listens", Some(&f.key), &ferns(TS + 500))).await.0, StatusCode::OK);
    let (_, b) = send(&f.app, get("/1/user/owner/listens?count=1", Some(&f.key))).await;
    let own = json_of(&b)["payload"]["listens"][0]["recording_msid"].as_str().unwrap().to_owned();
    let mapping = format!("/1/metadata/get_manual_mapping/?recording_msid={own}");
    assert_eq!(send(&f.app, get(&mapping, Some(&f.key))).await.0, StatusCode::NOT_FOUND);
}

/// A guest's scrobbler sends what they hear, and is told nothing of what only the server's library has.
#[tokio::test]
async fn a_guests_scrobbler_works_and_learns_nothing_of_the_library() {
    let f = fixture().await;
    known_song(&f).await;
    let store = f.scrobbles.store();
    let mut tx = store.write().await.unwrap();
    let guest = tx.create_user(&chorus_domain::user::UserName::parse("guest").unwrap(), false).await.unwrap();
    tx.set_guest(guest, true).await.unwrap();
    tx.commit().await.unwrap();
    let key = async |name, kind| register_device(store, guest, name, kind).await.unwrap().api_key.expose().to_owned();
    let (pano, app) = (key("Pano", DeviceKind::Scrobbler).await, key("App", DeviceKind::ChorusApp).await);

    let (s, b) = send(&f.app, get("/1/validate-token", Some(&pano))).await;
    assert_eq!((s, &json_of(&b)["valid"]), (StatusCode::OK, &json!(true)), "{b}");
    let heard = json!({ "listen_type": "single", "payload": [{ "listened_at": TS,
        "track_metadata": { "artist_name": "Somebody", "track_name": "Something" } }] });
    let (s, b) = send(&f.app, submit("/1/submit-listens", Some(&pano), &heard)).await;
    assert_eq!(s, StatusCode::OK, "{b}");

    for path in [
        "/1/metadata/lookup/?artist_name=The+Ferns&recording_name=Pebble&metadata=true".to_owned(),
        format!("/1/metadata/recording/?recording_mbids={PEBBLE}&inc=artist+release"),
        format!("/1/metadata/artist/?artist_mbids={FERNS}"),
    ] {
        let (s, b) = send(&f.app, get(&path, Some(&app))).await;
        assert_eq!(s, StatusCode::OK, "{path}: {b}");
        assert!(!b.contains("Ferns") && !b.contains("Pebble"), "{path} tells of the library: {b}");
    }
}
