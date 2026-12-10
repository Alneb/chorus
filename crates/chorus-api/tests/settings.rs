//! A user's own settings (`/api/me/settings`, design/SETTINGS.md): defaults, a patch, the sync
//! change only that user sees, and "show hidden" honoured by the catalogue reads.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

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

struct World {
    app: Router,
    admin: String,
    friend: String,
    _dir: tempfile::TempDir,
}

impl World {
    async fn new() -> Self {
        let (store, dir) = store().await;
        add_file(&store, &file("Sync/Burial/Untrue/01.opus", "Archangel", 1, Codec::Opus)).await;
        add_file(&store, &file("Sync/Burial/Untrue/02.opus", "Near Dark", 2, Codec::Opus)).await;
        let mut tx = store.write().await.unwrap();
        let admin = tx.create_user("owner", true).await.unwrap();
        let friend = tx.create_user("friend", false).await.unwrap();
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();
        let admin_key = common::session(&store, admin).await;
        let friend_key =
            register_device(&store, friend, "phone", DeviceKind::ChorusApp).await.unwrap().api_key.expose().to_owned();
        let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
        Self { app, admin: admin_key, friend: friend_key, _dir: dir }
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

    /// How many `settings` changes `key`'s user sees in the sync feed.
    async fn settings_changes(&self, key: &str) -> usize {
        let page = self.ok(key, "GET", "/api/sync?since=0&limit=500", None).await;
        page["changes"].as_array().unwrap().iter().filter(|c| c["entity"] == "settings").count()
    }
}

#[tokio::test]
async fn settings_default_patch_sync_and_show_hidden() {
    let w = World::new().await;
    let me = |k: &str| (k.to_owned(), "/api/me/settings");
    let (friend, path) = me(&w.friend);
    assert_eq!(w.ok(&friend, "GET", path, None).await, json!({"show_hidden": false}), "defaults");

    // A curator hides one song: a friend not showing hidden rows gets a 404.
    let groups = w.ok(&friend, "GET", "/api/library/release-groups", None).await;
    let group = groups["items"][0]["id"].as_str().unwrap().to_owned();
    let gp = w.ok(&friend, "GET", &format!("/api/library/release-groups/{group}"), None).await;
    let edition = gp["default"]["rule_pick"].as_str().unwrap().to_owned();
    let ep = w.ok(&friend, "GET", &format!("/api/library/releases/{edition}"), None).await;
    let tracks = ep["media"][0]["tracks"].as_array().unwrap().clone();
    assert_eq!(tracks.len(), 2);
    let rec = tracks[1]["recording"].as_str().unwrap().to_owned();
    assert_eq!(tracks[1]["title"], "Near Dark");
    w.ok(&w.admin, "PATCH", &format!("/api/library/recordings/{rec}"), Some(json!({"hidden": true}))).await;
    let rec_uri = format!("/api/library/recordings/{rec}");
    assert_eq!(w.call(&friend, "GET", &rec_uri, None).await.0, StatusCode::NOT_FOUND);
    let ids = |p: &Value| -> Vec<String> {
        p["items"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_owned()).collect()
    };
    let snap = w.ok(&friend, "GET", "/api/sync/snapshot/recordings", None).await;
    assert!(!ids(&snap).contains(&rec), "the snapshot leaves it out too");

    // Showing hidden rows: one sync change for that user alone; the song reads, flagged.
    let before = (w.settings_changes(&friend).await, w.settings_changes(&w.admin).await);
    let s = w.ok(&friend, "PATCH", path, Some(json!({"show_hidden": true}))).await;
    assert_eq!(s, json!({"show_hidden": true}));
    assert_eq!(w.ok(&friend, "GET", path, None).await, s, "stored");
    assert_eq!((w.settings_changes(&friend).await, w.settings_changes(&w.admin).await), (before.0 + 1, before.1));
    let page = w.ok(&friend, "GET", &rec_uri, None).await;
    assert_eq!((page["title"].as_str(), page["hidden"].as_bool()), (Some("Near Dark"), Some(true)));
    let shown = w.ok(&friend, "GET", &format!("/api/library/recordings/{rec}/copies"), None).await;
    assert_eq!(shown["recording"].as_str(), Some(rec.as_str()));
    let snap = w.ok(&friend, "GET", "/api/sync/snapshot/recordings", None).await;
    assert!(ids(&snap).contains(&rec), "the snapshot holds it now");
    let ep = w.ok(&friend, "GET", &format!("/api/library/releases/{edition}"), None).await;
    assert_eq!(ep["media"][0]["tracks"].as_array().unwrap().len(), 2, "the edition lists it");
    let visible = w
        .ok(&friend, "GET", &format!("/api/library/recordings/{}", tracks[0]["recording"].as_str().unwrap()), None)
        .await;
    assert_eq!(visible["hidden"], false);

    // Per user: the admin still doesn't see it.
    assert_eq!(w.call(&w.admin, "GET", &rec_uri, None).await.0, StatusCode::NOT_FOUND);

    // Setting the value it has changes nothing; an empty patch neither.
    w.ok(&friend, "PATCH", path, Some(json!({"show_hidden": true}))).await;
    w.ok(&friend, "PATCH", path, Some(json!({}))).await;
    assert_eq!(w.settings_changes(&friend).await, before.0 + 1);

    // A wrong type is refused.
    assert_eq!(w.call(&friend, "PATCH", path, Some(json!({"show_hidden": "yes"}))).await.0.as_u16() / 100, 4);
}
