//! Manual edits over the native API (docs/design/MANUAL-EDITS.md): every edit lands, survives a
//! rescan (the lock), shows in the journal and undoes; bad values and missing rights are refused.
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
use chorus_store::Store;
use chorus_store::testutil::{add_file, file, store};
use common::req;
use serde_json::{Value, json};

struct World {
    app: Router,
    store: Store,
    admin: String,
    friend: String,
    _dir: tempfile::TempDir,
}

impl World {
    async fn new() -> Self {
        let (store, dir) = store().await;
        for (n, title) in [(1, "Archangel"), (2, "Near Dark")] {
            add_file(&store, &file(&format!("Sync/Burial/Untrue/0{n}.opus"), title, n, Codec::Opus)).await;
        }
        let mut tx = store.write().await.unwrap();
        let admin = tx.create_user("owner", true).await.unwrap();
        let friend = tx.create_user("friend", false).await.unwrap();
        tx.commit().await.unwrap();
        let admin_key = common::session(&store, admin).await;
        let friend_key =
            register_device(&store, friend, "phone", DeviceKind::ChorusApp).await.unwrap().api_key.expose().to_owned();
        let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
        Self { app, store, admin: admin_key, friend: friend_key, _dir: dir }
    }

    async fn call(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.call_as(&self.admin, method, uri, body).await
    }

    async fn call_as(&self, key: &str, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (status, text) = common::call(&self.app, req(method, uri, key, body.as_ref())).await;
        (status, if text.is_empty() { Value::Null } else { serde_json::from_str(&text).unwrap_or(Value::String(text)) })
    }

    async fn ok(&self, method: &str, uri: &str, body: Option<Value>) -> Value {
        let (status, v) = self.call(method, uri, body).await;
        assert_eq!(status, StatusCode::OK, "{method} {uri}: {v}");
        v
    }

    /// Rescan the two files as they are (what a periodic scan does).
    async fn rescan(&self) {
        let scan = self.store.begin_scan().await.unwrap();
        let mut tx = self.store.write().await.unwrap();
        for (n, title) in [(1, "Archangel"), (2, "Near Dark")] {
            tx.upsert_local_file(&file(&format!("Sync/Burial/Untrue/0{n}.opus"), title, n, Codec::Opus), scan)
                .await
                .unwrap();
        }
        tx.mark_missing(scan).await.unwrap();
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();
    }

    /// The newest journal event of `kind`.
    async fn last_event(&self, kind: &str) -> Value {
        let page = self.ok("GET", &format!("/api/history?kind={kind}&limit=1"), None).await;
        page["items"][0].clone()
    }

    async fn undo(&self, event: &Value) {
        let id = event["id"].as_str().unwrap();
        self.ok("POST", &format!("/api/history/{id}/undo"), None).await;
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)] // one story per entity kind, sharing the world
async fn edits_land_survive_rescans_and_undo() {
    let w = World::new().await;
    let groups = w.ok("GET", "/api/library/release-groups", None).await;
    let group = groups["items"][0]["id"].as_str().unwrap().to_owned();
    let artist = groups["items"][0]["credit"][0]["artist"].as_str().unwrap().to_owned();
    let gp = w.ok("GET", &format!("/api/library/release-groups/{group}"), None).await;
    let edition = gp["default"]["rule_pick"].as_str().unwrap().to_owned();
    let ep = w.ok("GET", &format!("/api/library/releases/{edition}"), None).await;
    let rec = ep["media"][0]["tracks"][0]["recording"].as_str().unwrap().to_owned();

    // An edition: several fields, one event each.
    let body = json!({"title": "Untrue (Hyperdub)", "date": "2007-11-05", "country": "GB", "status": "official", "barcode": "5055869540106"});
    let page = w.ok("PATCH", &format!("/api/library/releases/{edition}"), Some(body)).await;
    let e = &page["edition"];
    assert_eq!(
        (e["title"].as_str(), e["date"].as_str(), e["country"].as_str()),
        (Some("Untrue (Hyperdub)"), Some("2007-11-05"), Some("GB"))
    );
    assert_eq!(e["status"], "official");
    w.rescan().await;
    let page = w.ok("GET", &format!("/api/library/releases/{edition}"), None).await;
    assert_eq!(page["edition"]["title"], "Untrue (Hyperdub)", "a rescan keeps the user's title");
    assert_eq!(page["edition"]["date"], "2007-11-05", "a rescan keeps the user's date");
    let rename = w.last_event("rename").await;
    assert_eq!((rename["kind"].as_str(), rename["undoable"].as_bool()), (Some("rename"), Some(true)));
    w.undo(&rename).await;
    let page = w.ok("GET", &format!("/api/library/releases/{edition}"), None).await;
    assert_eq!(page["edition"]["title"], "Untrue", "undo restores the tag's title");
    assert_eq!(page["edition"]["date"], "2007-11-05", "the other fields' events stand");
    w.ok("PATCH", &format!("/api/library/releases/{edition}"), Some(json!({"country": null}))).await;
    let page = w.ok("GET", &format!("/api/library/releases/{edition}"), None).await;
    assert_eq!(page["edition"]["country"], Value::Null, "null clears");

    // Refusals: bad values, nothing to change, no `curate`.
    for bad in [json!({"date": "2007-13"}), json!({"country": "gb"}), json!({}), json!({"barcode": " "})] {
        let (status, v) = w.call("PATCH", &format!("/api/library/releases/{edition}"), Some(bad.clone())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {v}");
    }
    let (status, _) = w
        .call("PATCH", &format!("/api/library/recordings/{}", uuid::Uuid::now_v7()), Some(json!({"title": "x"})))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) =
        w.call_as(&w.friend, "PATCH", &format!("/api/library/releases/{edition}"), Some(json!({"title": "x"}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "a non-curator can't edit");

    // An artist: rename keeps the old name as an alias; kind and sort name.
    let body = json!({"name": "Burial (UK)", "kind": "person", "sort_name": "Burial"});
    let prof = w.ok("PATCH", &format!("/api/library/artists/{artist}"), Some(body)).await;
    assert_eq!(
        (prof["name"].as_str(), prof["kind"].as_str(), prof["sort_name"].as_str()),
        (Some("Burial (UK)"), Some("person"), Some("Burial"))
    );
    let aliases: Vec<&str> = prof["aliases"].as_array().unwrap().iter().filter_map(|a| a["text"].as_str()).collect();
    assert!(aliases.contains(&"Burial"), "{aliases:?}");
    w.rescan().await;
    let prof = w.ok("GET", &format!("/api/library/artists/{artist}/profile"), None).await;
    assert_eq!(prof["name"], "Burial (UK)", "the files still say Burial: the rename stands, the files still match");
    let (status, v) =
        w.call("PATCH", &format!("/api/library/artists/{artist}"), Some(json!({"name": "Burial (UK)"}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "same name again: {v}");

    // An album's primary type, set then cleared.
    let gp = w.ok("PATCH", &format!("/api/library/release-groups/{group}"), Some(json!({"primary_type": "ep"}))).await;
    assert_eq!(gp["group"]["primary_type"], "ep");
    let gp = w.ok("PATCH", &format!("/api/library/release-groups/{group}"), Some(json!({"primary_type": null}))).await;
    assert_eq!(gp["group"]["primary_type"], Value::Null);

    // A recording: version, then hidden (locked through a rescan), then the hide undone.
    let rp = w.ok("PATCH", &format!("/api/library/recordings/{rec}"), Some(json!({"version": "edit"}))).await;
    assert_eq!(rp["version"], "edit");
    let rp = w.ok("PATCH", &format!("/api/library/recordings/{rec}"), Some(json!({"hidden": true}))).await;
    assert_eq!(rp["id"].as_str(), Some(rec.as_str()), "answered although now hidden");
    let (status, _) = w.call("GET", &format!("/api/library/recordings/{rec}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "hidden reads as gone");
    w.rescan().await;
    let (status, _) = w.call("GET", &format!("/api/library/recordings/{rec}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "a rescan finds the file but the lock holds");
    let hide = w.last_event("set_override").await;
    w.undo(&hide).await;
    w.ok("GET", &format!("/api/library/recordings/{rec}"), None).await;
    // And by the edit's own way back: hide, then unhide.
    w.ok("PATCH", &format!("/api/library/recordings/{rec}"), Some(json!({"hidden": true}))).await;
    w.ok("PATCH", &format!("/api/library/recordings/{rec}"), Some(json!({"hidden": false}))).await;
    w.ok("GET", &format!("/api/library/recordings/{rec}"), None).await;

    // A copy's provenance, kept through a rescan.
    let copies = w.ok("GET", &format!("/api/library/recordings/{rec}/copies"), None).await;
    let copy = copies["copies"][0]["id"].as_str().unwrap().to_owned();
    let list = w.ok("PATCH", &format!("/api/library/copies/{copy}"), Some(json!({"provenance": "rip"}))).await;
    assert_eq!(list["copies"][0]["provenance"], "rip");
    w.rescan().await;
    let list = w.ok("GET", &format!("/api/library/recordings/{rec}/copies"), None).await;
    assert_eq!(list["copies"][0]["provenance"], "rip");

    // Clients hear about it: the edits are in the change log.
    let page = w.ok("GET", "/api/sync?since=0&limit=5000", None).await;
    let entities: Vec<&str> = page["changes"].as_array().unwrap().iter().filter_map(|c| c["entity"].as_str()).collect();
    for e in ["artist", "release", "recording", "assets"] {
        assert!(entities.contains(&e), "{e} missing from {entities:?}");
    }
}
