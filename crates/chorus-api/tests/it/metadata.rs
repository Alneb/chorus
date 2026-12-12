//! The sources explorer over the native API (METADATA.md §11): an entity's claims and links, a
//! link made by hand and lifted again ("this match is wrong"), the sources' counts, and refusals.

use crate::common;
use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_auth::register_device;
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_store::testutil::{add_file, file, store};
use common::req;
use serde_json::{Value, json};

const MBID: &str = "5b11f4ce-a62d-471e-81fc-a69a8278c7da";

struct World {
    app: Router,
    rec: String,
    /// An admin (curate).
    owner: String,
    /// No curate.
    guest: String,
    _dir: tempfile::TempDir,
}

impl World {
    async fn new() -> Self {
        let (store, dir) = store().await;
        let (rec, _) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let guest = tx.create_user(&chorus_domain::user::UserName::parse("guest").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        let key = async |user| {
            register_device(&store, user, "phone", DeviceKind::ChorusApp).await.unwrap().api_key.expose().to_owned()
        };
        let (owner, guest) = (key(owner).await, key(guest).await);
        let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
        Self { app, rec: store.uid_of(rec).await.unwrap().unwrap().to_string(), owner, guest, _dir: dir }
    }

    async fn call(&self, method: &str, uri: &str, key: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (status, text) = common::call(&self.app, req(method, uri, key, body.as_ref())).await;
        (status, serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    async fn ok(&self, method: &str, uri: &str, key: &str, body: Option<Value>) -> Value {
        let (status, v) = self.call(method, uri, key, body).await;
        assert_eq!(status, StatusCode::OK, "{method} {uri}: {v}");
        v
    }
}

fn mb_recording() -> Value {
    json!({"record": {"source": "musicbrainz", "kind": "recording", "external_id": MBID}})
}

#[tokio::test]
async fn a_songs_sources_a_link_by_hand_and_its_undoing() {
    let w = World::new().await;
    let sources = format!("/api/metadata/recording/{}/sources", w.rec);

    // The scan's file claims are there, each field with its policy.
    let before = w.ok("GET", &sources, &w.guest, None).await;
    assert_eq!((before["kind"].as_str(), before["id"].as_str()), (Some("recording"), Some(w.rec.as_str())));
    let fields = before["fields"].as_array().unwrap();
    assert!(!fields.is_empty(), "{before}");
    assert!(fields.iter().all(|f| f["policy"].is_string() && f["disagreement"] == json!(false)), "{before}");
    // A recording's own claim is its measured length (its printed title and credit are the track's).
    let duration = fields.iter().find(|f| f["field"] == json!("duration")).unwrap();
    assert_eq!(
        (duration["policy"].as_str(), duration["claims"][0]["source"].as_str()),
        (Some("measured"), Some("audio"))
    );
    assert_eq!(before["links"], json!([]));

    // Linking needs curate.
    let links = format!("/api/metadata/recording/{}/links", w.rec);
    let (status, _) = w.call("POST", &links, &w.guest, Some(mb_recording())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let done = w.ok("POST", &links, &w.owner, Some(mb_recording())).await;
    assert_eq!(done, json!({"changed": 1, "taken": 0}));
    let again = w.ok("POST", &links, &w.owner, Some(mb_recording())).await;
    assert_eq!(again["changed"], json!(0), "an existing link is not made twice");
    let linked = w.ok("GET", &sources, &w.guest, None).await;
    assert_eq!(
        linked["links"],
        json!([{"record": {"source": "musicbrainz", "kind": "recording", "external_id": MBID},
                "method": "user", "confidence": 1.0, "blocked": false}])
    );

    // "This match is wrong": lifted, and kept as a refused pair.
    let unlink = format!("/api/metadata/recording/{}/links/musicbrainz", w.rec);
    let (status, _) = w.call("DELETE", &unlink, &w.guest, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(w.ok("DELETE", &unlink, &w.owner, None).await["changed"], json!(1));
    let after = w.ok("GET", &sources, &w.guest, None).await;
    assert_eq!(after["links"][0]["blocked"], json!(true), "{after}");

    // The counts: files and the audio are always on; MusicBrainz isn't wired in this test, but has a refusal.
    let status = w.ok("GET", "/api/metadata/sources", &w.guest, None).await;
    let of = |s: &str| status.as_array().unwrap().iter().find(|r| r["source"] == json!(s)).cloned().unwrap();
    assert_eq!((of("audio")["on"].clone(), of("musicbrainz")["on"].clone()), (json!(true), json!(false)));
    assert!(of("file_tag")["claims"].as_u64().unwrap() > 0, "the album's and the track's: {status}");
    assert_eq!(of("musicbrainz")["refused"], json!(1), "{status}");
}

#[tokio::test]
async fn refusals_name_what_is_wrong() {
    let w = World::new().await;
    let unknown = "0190f3a4-7b2c-7d3e-8f40-123456789abc";
    let (status, _) = w.call("GET", &format!("/api/metadata/artist/{unknown}/sources"), &w.guest, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = w.call("GET", &format!("/api/metadata/song/{}/sources", w.rec), &w.guest, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "an unknown kind");
    let links = format!("/api/metadata/recording/{}/links", w.rec);
    let bad_kind = json!({"record": {"source": "musicbrainz", "kind": "label", "external_id": MBID}});
    let (status, body) = w.call("POST", &links, &w.owner, Some(bad_kind)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let blank = json!({"record": {"source": "musicbrainz", "kind": "recording", "external_id": "  "}});
    let (status, body) = w.call("POST", &links, &w.owner, Some(blank)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}
