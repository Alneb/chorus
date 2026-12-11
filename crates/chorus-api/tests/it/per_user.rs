//! A user's own marks over the native API (stars, ratings, exclusions): every route, from two
//! users' sides (user B never sees or changes user A's rows), with refused scopes and ids.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;
use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_auth::register_device;
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::entity::{Artist, Release};
use chorus_domain::rating::Target;
use chorus_store::testutil::{add_file, file, store};
use common::req;
use serde_json::{Value, json};

/// One song, its album (release and group) and artist; two users with app keys; a scrobbler key.
struct World {
    app: Router,
    rec: String,
    release: String,
    group: String,
    artist: String,
    alice: String,
    bob: String,
    scrobbler: String,
    _dir: tempfile::TempDir,
}

impl World {
    async fn new() -> Self {
        let (store, dir) = store().await;
        let (rec, track) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
        let row = store.track(track).await.unwrap().unwrap();
        let Some(Target::ReleaseGroup(group)) = store.release_target(row.album_id).await.unwrap() else {
            panic!("a release has a group")
        };
        let group = store.uid_of(group).await.unwrap().unwrap();
        let release = store.uid_of::<Release>(row.album_id).await.unwrap().unwrap();
        let artist = store.uid_of::<Artist>(row.artist_id.unwrap()).await.unwrap().unwrap();
        let mut tx = store.write().await.unwrap();
        let alice = tx.create_user(&chorus_domain::user::UserName::parse("alice").unwrap(), true).await.unwrap();
        let bob = tx.create_user(&chorus_domain::user::UserName::parse("bob").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        let key = async |user, name, kind| {
            register_device(&store, user, name, kind).await.unwrap().api_key.expose().to_owned()
        };
        let (a, b, s) = (
            key(alice, "phone", DeviceKind::ChorusApp).await,
            key(bob, "phone", DeviceKind::ChorusApp).await,
            key(alice, "pano", DeviceKind::Scrobbler).await,
        );
        let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
        Self {
            app,
            rec: store.uid_of(rec).await.unwrap().unwrap().to_string(),
            release: release.to_string(),
            group: group.to_string(),
            artist: artist.to_string(),
            alice: a,
            bob: b,
            scrobbler: s,
            _dir: dir,
        }
    }

    async fn call(&self, method: &str, uri: &str, key: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (status, text) = common::call(&self.app, req(method, uri, key, body.as_ref())).await;
        // axum's own rejections (a bad path or query) answer plain text.
        (status, serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    /// `call` that must answer 200.
    async fn ok(&self, method: &str, uri: &str, key: &str, body: Option<Value>) -> Value {
        let (status, v) = self.call(method, uri, key, body).await;
        assert_eq!(status, StatusCode::OK, "{method} {uri}: {v}");
        v
    }
}

const UNKNOWN: &str = "0190f3a4-7b2c-7d3e-8f40-123456789abc";

#[tokio::test]
async fn stars_on_albums_and_artists_are_the_callers_own() {
    let w = World::new().await;
    // Through a release: the star lands on its group, and the answer names the group.
    let out = w.ok("PUT", &format!("/api/stars/release/{}", w.release), &w.alice, None).await;
    assert_eq!(out, json!({"target": {"kind": "release_group", "id": w.group}, "starred": true, "changed": true}));
    let again = w.ok("PUT", &format!("/api/stars/release_group/{}", w.group), &w.alice, None).await;
    assert_eq!(again["changed"], json!(false), "the same star again changes nothing");
    w.ok("PUT", &format!("/api/stars/artist/{}", w.artist), &w.alice, None).await;
    let listed = w.ok("GET", "/api/stars", &w.alice, None).await;
    assert_eq!(listed.as_array().unwrap().len(), 2, "{listed}");
    assert!(listed[0]["starred_at"].is_i64());

    // Bob sees none of Alice's stars, and his unstar doesn't touch hers.
    assert_eq!(w.ok("GET", "/api/stars", &w.bob, None).await, json!([]));
    let bobs = w.ok("DELETE", &format!("/api/stars/artist/{}", w.artist), &w.bob, None).await;
    assert_eq!(bobs["changed"], json!(false));
    assert_eq!(w.ok("GET", "/api/stars", &w.alice, None).await.as_array().unwrap().len(), 2);

    let gone = w.ok("DELETE", &format!("/api/stars/release_group/{}", w.group), &w.alice, None).await;
    assert_eq!((&gone["starred"], &gone["changed"]), (&json!(false), &json!(true)));
    assert_eq!(w.ok("GET", "/api/stars", &w.alice, None).await.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn ratings_are_set_listed_cleared_and_private() {
    let w = World::new().await;
    for (kind, id) in [("recording", &w.rec), ("release", &w.release), ("artist", &w.artist)] {
        let out = w.ok("PUT", &format!("/api/ratings/{kind}/{id}"), &w.alice, Some(json!({"stars": 4}))).await;
        assert_eq!((&out["stars"], &out["changed"]), (&json!(4), &json!(true)), "{kind}");
    }
    let changed =
        w.ok("PUT", &format!("/api/ratings/release_group/{}", w.group), &w.alice, Some(json!({"stars": 2}))).await;
    assert_eq!(changed["target"], json!({"kind": "release_group", "id": w.group}), "a release rates its group");
    let listed = w.ok("GET", "/api/ratings", &w.alice, None).await;
    assert_eq!(listed.as_array().unwrap().len(), 3, "{listed}");
    let items = listed.as_array().unwrap();
    let group = items.iter().find(|r| r["target"] == json!({"kind": "release_group", "id": w.group})).unwrap();
    assert_eq!(group["stars"], 2);
    // Each says when it was last set; the list is ordered by it.
    let at: Vec<i64> = items.iter().map(|r| r["rated_at"].as_i64().unwrap()).collect();
    assert!(at.iter().all(|t| *t > 0) && at.is_sorted(), "{at:?}");

    let (status, _) =
        w.call("PUT", &format!("/api/ratings/recording/{}", w.rec), &w.alice, Some(json!({"stars": 0}))).await;
    assert!(status.is_client_error(), "zero is not a rating: {status}");

    // Bob: none listed; his clear changes nothing of Alice's.
    assert_eq!(w.ok("GET", "/api/ratings", &w.bob, None).await, json!([]));
    let bobs = w.ok("DELETE", &format!("/api/ratings/recording/{}", w.rec), &w.bob, None).await;
    assert_eq!((&bobs["stars"], &bobs["changed"]), (&Value::Null, &json!(false)));
    assert_eq!(w.ok("GET", "/api/ratings", &w.alice, None).await.as_array().unwrap().len(), 3);

    let cleared = w.ok("DELETE", &format!("/api/ratings/recording/{}", w.rec), &w.alice, None).await;
    assert_eq!(cleared["changed"], json!(true));
    assert_eq!(w.ok("GET", "/api/ratings", &w.alice, None).await.as_array().unwrap().len(), 2);
}

/// G-143 (owner, 2026-12-11): a song's star rating wins over love/hate. 5★ loves, 1★ hates,
/// 2–4★ clear love and hate; clearing the rating leaves the feeling; album and artist ratings
/// never touch feelings. The same rule as Subsonic `setRating` (one service call).
#[tokio::test]
async fn a_songs_rating_wins_over_love_and_hate() {
    let w = World::new().await;
    let feeling = async || {
        let likes = w.ok("GET", "/api/likes", &w.alice, None).await;
        likes.as_array().unwrap().first().map_or(Value::Null, |l| l["feeling"].clone())
    };
    let rate = async |stars: u8| {
        w.ok("PUT", &format!("/api/ratings/recording/{}", w.rec), &w.alice, Some(json!({ "stars": stars }))).await
    };
    rate(5).await;
    assert_eq!(feeling().await, json!("love"), "5★ loves");
    rate(3).await;
    assert_eq!(feeling().await, Value::Null, "2–4★ clear the love");
    w.ok("PUT", &format!("/api/likes/{}", w.rec), &w.alice, Some(json!({ "feeling": "hate" }))).await;
    rate(4).await;
    assert_eq!(feeling().await, Value::Null, "2–4★ clear a hate too");
    rate(1).await;
    assert_eq!(feeling().await, json!("hate"), "1★ hates");
    w.ok("DELETE", &format!("/api/ratings/recording/{}", w.rec), &w.alice, None).await;
    assert_eq!(feeling().await, json!("hate"), "clearing the rating leaves the feeling");

    // Albums and artists: a rating only.
    w.ok("DELETE", &format!("/api/likes/{}", w.rec), &w.alice, None).await;
    for (kind, id) in [("release_group", &w.group), ("artist", &w.artist)] {
        w.ok("PUT", &format!("/api/ratings/{kind}/{id}"), &w.alice, Some(json!({"stars": 5}))).await;
    }
    assert_eq!(feeling().await, Value::Null, "album and artist ratings set no feeling");
}

#[tokio::test]
async fn exclusions_are_added_listed_removed_and_private() {
    let w = World::new().await;
    let url = format!("/api/exclusions/recording/{}", w.rec);
    let out = w.ok("PUT", &url, &w.alice, None).await;
    assert_eq!(
        out,
        json!({"scope": "shuffle_radio", "target": {"kind": "recording", "id": w.rec}, "excluded": true, "changed": true})
    );
    w.ok("PUT", &format!("/api/exclusions/artist/{}?scope=shuffle_radio", w.artist), &w.alice, None).await;
    assert_eq!(w.ok("GET", "/api/exclusions", &w.alice, None).await.as_array().unwrap().len(), 2);
    assert_eq!(w.ok("GET", "/api/exclusions?scope=shuffle_radio", &w.alice, None).await.as_array().unwrap().len(), 2);
    let (status, _) = w.call("GET", "/api/exclusions?scope=everything", &w.alice, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "an unknown scope");

    assert_eq!(w.ok("GET", "/api/exclusions", &w.bob, None).await, json!([]));
    assert_eq!(w.ok("DELETE", &url, &w.bob, None).await["changed"], json!(false));
    assert_eq!(w.ok("GET", "/api/exclusions", &w.alice, None).await.as_array().unwrap().len(), 2);

    let removed = w.ok("DELETE", &url, &w.alice, None).await;
    assert_eq!((&removed["excluded"], &removed["changed"]), (&json!(false), &json!(true)));
    assert_eq!(w.ok("GET", "/api/exclusions", &w.alice, None).await.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn bad_ids_kinds_and_keys_are_refused() {
    let w = World::new().await;
    let routes = [
        ("GET", "/api/stars".to_owned(), None),
        ("PUT", format!("/api/stars/artist/{}", w.artist), None),
        ("GET", "/api/ratings".to_owned(), None),
        ("PUT", format!("/api/ratings/recording/{}", w.rec), Some(json!({"stars": 3}))),
        ("DELETE", format!("/api/ratings/recording/{}", w.rec), None),
        ("GET", "/api/exclusions".to_owned(), None),
        ("PUT", format!("/api/exclusions/recording/{}", w.rec), None),
        ("DELETE", format!("/api/stars/artist/{}", w.artist), None),
        ("DELETE", format!("/api/exclusions/recording/{}", w.rec), None),
    ];
    for (method, uri, body) in routes {
        let (status, _) = w.call(method, &uri, &w.scrobbler, body.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri}: a scrobbler key lacks `playlists`");
        let (status, _) = w.call(method, &uri, "chk_nonsense", body).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {uri}");
    }
    let probes = [
        format!("/api/ratings/recording/{UNKNOWN}"),
        format!("/api/ratings/artist/{}", w.rec),
        format!("/api/stars/release/{UNKNOWN}"),
    ];
    for uri in probes {
        let (status, _) = w.call("DELETE", &uri, &w.alice, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
    }
    let (status, _) = w.call("PUT", &format!("/api/stars/recording/{}", w.rec), &w.alice, None).await;
    assert!(status.is_client_error(), "songs are liked, not starred: {status}");
    let (status, _) = w.call("PUT", "/api/exclusions/recording/42", &w.alice, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "row ids are not ids");
}
