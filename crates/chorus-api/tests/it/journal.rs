//! The per-user journal (`/api/me/journal`, MANUAL-EDITS.md): a user's own like, star, rating
//! and exclusion changes, private to them, each undoable while nothing changed it since.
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
        let mut tx = store.write().await.unwrap();
        let admin = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let friend = tx.create_user(&chorus_domain::user::UserName::parse("friend").unwrap(), false).await.unwrap();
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

    async fn ok(&self, method: &str, uri: &str, body: Option<Value>) -> Value {
        let (status, v) = self.call(&self.friend, method, uri, body).await;
        assert_eq!(status, StatusCode::OK, "{method} {uri}: {v}");
        v
    }

    async fn journal(&self) -> Vec<Value> {
        self.ok("GET", "/api/me/journal", None).await["items"].as_array().unwrap().clone()
    }

    async fn undo(&self, entry: &Value) -> (StatusCode, Value) {
        let uri = format!("/api/me/journal/{}/undo", entry["id"].as_str().unwrap());
        self.call(&self.friend, "POST", &uri, None).await
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)] // one user's story through every kind of mark
async fn own_changes_are_journaled_private_and_undoable() {
    let w = World::new().await;
    let groups = w.ok("GET", "/api/library/release-groups", None).await;
    let group = groups["items"][0]["id"].as_str().unwrap().to_owned();
    let gp = w.ok("GET", &format!("/api/library/release-groups/{group}"), None).await;
    let ep =
        w.ok("GET", &format!("/api/library/releases/{}", gp["default"]["rule_pick"].as_str().unwrap()), None).await;
    let rec = ep["media"][0]["tracks"][0]["recording"].as_str().unwrap().to_owned();

    // One entry per change; an unchanged write journals nothing.
    w.ok("PUT", &format!("/api/likes/{rec}"), Some(json!({"feeling": "love"}))).await;
    w.ok("PUT", &format!("/api/likes/{rec}"), Some(json!({"feeling": "love"}))).await;
    w.ok("PUT", &format!("/api/stars/release_group/{group}"), None).await;
    // Ratings on the album: a song's rating would also set love/hate (G-143), adding like entries.
    w.ok("PUT", &format!("/api/ratings/release_group/{group}"), Some(json!({"stars": 4}))).await;
    w.ok("PUT", &format!("/api/ratings/release_group/{group}"), Some(json!({"stars": 5}))).await;
    w.ok("PUT", &format!("/api/exclusions/recording/{rec}"), None).await;
    let j = w.journal().await;
    let kinds: Vec<&str> = j.iter().map(|e| e["mark"]["mark"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["exclusion", "rating", "rating", "star", "like"], "newest first: {j:#?}");
    assert_eq!(
        j[1]["mark"],
        json!({"mark": "rating", "target": {"kind": "release_group", "id": group}, "before": 4, "after": 5})
    );
    assert_eq!(j[4]["mark"], json!({"mark": "like", "recording": rec, "before": null, "after": "love"}));

    // Undo the newest rating: back to 4, and the undo is itself an entry.
    let (status, back) = w.undo(&j[1]).await;
    assert_eq!(status, StatusCode::OK, "{back}");
    assert_eq!((back["undoes"].as_str(), back["mark"]["after"].as_u64()), (j[1]["id"].as_str(), Some(4)), "{back}");
    let ratings = w.ok("GET", "/api/ratings", None).await;
    assert_eq!(ratings[0]["stars"], 4, "{ratings}");
    let (status, again) = w.undo(&j[1]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "undone once only: {again}");

    // The older rating can't be undone: the rating changed since (it reads 4 now, as it
    // happens, but the entry set 4 from nothing, and its undo would clear a later choice).
    w.ok("PUT", &format!("/api/ratings/release_group/{group}"), Some(json!({"stars": 2}))).await;
    let (status, stale) = w.undo(&j[2]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "changed since: {stale}");

    // Undo the like, then redo it by undoing the undo.
    let (status, unliked) = w.undo(&j[4]).await;
    assert_eq!(status, StatusCode::OK, "{unliked}");
    let likes = w.ok("GET", "/api/likes", None).await;
    assert_eq!(likes.as_array().unwrap().len(), 0, "{likes}");
    let (status, _) = w.undo(&unliked).await;
    assert_eq!(status, StatusCode::OK);
    let likes = w.ok("GET", "/api/likes", None).await;
    assert_eq!(likes.as_array().unwrap().len(), 1, "redone: {likes}");

    // Star and exclusion undo too.
    for e in [&j[3], &j[0]] {
        let (status, v) = w.undo(e).await;
        assert_eq!(status, StatusCode::OK, "{v}");
    }
    assert_eq!(w.ok("GET", "/api/stars", None).await, json!([]));
    assert_eq!(w.ok("GET", "/api/exclusions", None).await, json!([]));

    // Paging.
    let first = w.ok("GET", "/api/me/journal?limit=2", None).await;
    assert_eq!(first["items"].as_array().unwrap().len(), 2);
    let next = first["next"].as_str().unwrap();
    let second = w.ok("GET", &format!("/api/me/journal?limit=2&before={next}"), None).await;
    assert_ne!(second["items"][0]["id"], first["items"][0]["id"]);

    // Private: the owner's journal and the library journal don't show it, and no one else
    // can undo it, by either route.
    let (status, mine) = w.call(&w.admin, "GET", "/api/me/journal", None).await;
    assert_eq!((status, mine["items"].as_array().unwrap().len()), (StatusCode::OK, 0), "{mine}");
    let (status, history) = w.call(&w.admin, "GET", "/api/history", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(history["items"].as_array().unwrap().iter().all(|e| e["kind"] != "mark"), "{history}");
    let id = j[0]["id"].as_str().unwrap();
    let (status, _) = w.call(&w.admin, "POST", &format!("/api/me/journal/{id}/undo"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "someone else's entry");
    let (status, _) = w.call(&w.admin, "POST", &format!("/api/history/{id}/undo"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "not through the library journal either");
}
