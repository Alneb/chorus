//! Copy pins (`/api/copy-pins`): a user's choice of which copy plays, over the default pick
//! (lossless first), per user, synced, honoured by the stream.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_domain::audio::Codec;
use chorus_store::testutil::{add_file, file, store};
use common::req;
use serde_json::{Value, json};

struct World {
    app: Router,
    admin: String,
    friend: String,
    store: chorus_store::Store,
    _dir: tempfile::TempDir,
}

impl World {
    async fn new() -> Self {
        let (store, dir) = store().await;
        // One song, two copies of the same track (Opus and FLAC), and a second song.
        add_file(&store, &file("Sync/Burial/Untrue/01.opus", "Archangel", 1, Codec::Opus)).await;
        add_file(&store, &file("Sync/Burial/Untrue/01.flac", "Archangel", 1, Codec::Flac)).await;
        add_file(&store, &file("Sync/Burial/Untrue/02.opus", "Near Dark", 2, Codec::Opus)).await;
        let mut tx = store.write().await.unwrap();
        let admin = tx.create_user("owner", true).await.unwrap();
        let friend = tx.create_user("friend", false).await.unwrap();
        tx.commit().await.unwrap();
        let admin_key = common::session(&store, admin).await;
        let friend_key = common::session(&store, friend).await;
        let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
        Self { app, admin: admin_key, friend: friend_key, store, _dir: dir }
    }

    async fn call(&self, key: &str, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (status, text) = common::call(&self.app, req(method, uri, key, body.as_ref())).await;
        (status, if text.is_empty() { Value::Null } else { serde_json::from_str(&text).unwrap_or(Value::String(text)) })
    }

    async fn ok(&self, key: &str, method: &str, uri: &str, body: Option<Value>) -> Value {
        let (status, v) = self.call(key, method, uri, body).await;
        assert_eq!(status, StatusCode::OK, "{method} {uri}: {v}");
        v
    }

    /// (codec, plays_by_default, pinned) of each copy, as `key` sees the list.
    async fn copies(&self, key: &str, rec: &str) -> Vec<(String, bool, bool)> {
        let list = self.ok(key, "GET", &format!("/api/library/recordings/{rec}/copies"), None).await;
        list["copies"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| (c["codec"].as_str().unwrap().to_owned(), c["plays_by_default"] == true, c["pinned"] == true))
            .collect()
    }

    async fn pin_changes(&self, key: &str) -> usize {
        let page = self.ok(key, "GET", "/api/sync?since=0&limit=500", None).await;
        page["changes"].as_array().unwrap().iter().filter(|c| c["entity"] == "copy_pin").count()
    }
}

#[tokio::test]
async fn a_pin_chooses_the_copy_for_its_user_only() {
    let w = World::new().await;
    let groups = w.ok(&w.friend, "GET", "/api/library/release-groups", None).await;
    let group = groups["items"][0]["id"].as_str().unwrap().to_owned();
    let gp = w.ok(&w.friend, "GET", &format!("/api/library/release-groups/{group}"), None).await;
    let ep = w
        .ok(&w.friend, "GET", &format!("/api/library/releases/{}", gp["default"]["rule_pick"].as_str().unwrap()), None)
        .await;
    let tracks = ep["media"][0]["tracks"].as_array().unwrap().clone();
    let (rec, other) =
        (tracks[0]["recording"].as_str().unwrap().to_owned(), tracks[1]["recording"].as_str().unwrap().to_owned());
    let default = vec![("flac".to_owned(), true, false), ("opus".to_owned(), false, false)];
    assert_eq!(w.copies(&w.friend, &rec).await, default, "lossless first, and it plays");

    // The friend pins the Opus: their list says so; the owner's doesn't change.
    let list = w.ok(&w.friend, "GET", &format!("/api/library/recordings/{rec}/copies"), None).await;
    let opus = list["copies"][1]["id"].as_str().unwrap().to_owned();
    let before = w.pin_changes(&w.friend).await;
    let answer = w.ok(&w.friend, "PUT", &format!("/api/copy-pins/{rec}"), Some(json!({"copy": opus}))).await;
    assert_eq!(answer["copies"][1]["pinned"], true, "answers the copy list");
    assert_eq!(
        w.copies(&w.friend, &rec).await,
        vec![("flac".to_owned(), false, false), ("opus".to_owned(), true, true)]
    );
    assert_eq!(w.copies(&w.admin, &rec).await, default, "per user");
    assert_eq!(w.ok(&w.friend, "GET", "/api/copy-pins", None).await, json!([{"recording": rec, "copy": opus}]));
    assert_eq!((w.pin_changes(&w.friend).await, w.pin_changes(&w.admin).await), (before + 1, 0), "synced, privately");

    // The stream plays the pin: the store's pick for the friend is the Opus.
    let friend_id = w.store.user_by_name("friend").await.unwrap().unwrap().id;
    let track = w
        .store
        .resolve_uid(tracks[0]["id"].as_str().unwrap().parse::<chorus_domain::id::TrackUid>().unwrap())
        .await
        .unwrap();
    let chorus_store::Resolved::Live(track) = track else { panic!("{track:?}") };
    let heard = |u| {
        let s = w.store.clone();
        async move { s.best_file(track, u).await.unwrap().unwrap().codec }
    };
    assert_eq!((heard(Some(friend_id)).await, heard(None).await), (Codec::Opus, Codec::Flac));

    // The same pin again changes nothing; another song's copy is refused.
    w.ok(&w.friend, "PUT", &format!("/api/copy-pins/{rec}"), Some(json!({"copy": opus}))).await;
    assert_eq!(w.pin_changes(&w.friend).await, before + 1);
    let elsewhere = w.ok(&w.friend, "GET", &format!("/api/library/recordings/{other}/copies"), None).await;
    let wrong = elsewhere["copies"][0]["id"].as_str().unwrap();
    let (status, _) = w.call(&w.friend, "PUT", &format!("/api/copy-pins/{rec}"), Some(json!({"copy": wrong}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Unpinned: the default pick plays again.
    w.ok(&w.friend, "DELETE", &format!("/api/copy-pins/{rec}"), None).await;
    assert_eq!(w.copies(&w.friend, &rec).await, default);
    assert_eq!(heard(Some(friend_id)).await, Codec::Flac);
    assert_eq!(w.ok(&w.friend, "GET", "/api/copy-pins", None).await, json!([]));
}
