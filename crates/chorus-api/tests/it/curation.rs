//! Curation over the native API: every route, seen by an admin (who curates), a plain user (who
//! doesn't, until an admin grants it) and a scrobbler key (which lacks the scope).

use crate::common;
use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_auth::register_device;
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::time::DurationMs;
use chorus_store::testutil::{add_file, artist, file, store};
use chorus_store::{NewLocalFile, Store};
use common::req;
use serde_json::{Value, json};

struct World {
    app: Router,
    store: Store,
    admin: String,
    friend: String,
    scrobbler: String,
    dir: tempfile::TempDir,
}

/// The same song on two albums, a little apart in length: identify isn't sure, so it asks.
fn doubtful(dir: &str, album: &str, title: &str, ms: u64) -> NewLocalFile {
    let mut f = file(&format!("Sync/{dir}/03.opus"), title, 3, Codec::Opus);
    f.tags.album = album.into();
    f.tags.artists = vec![artist("Kate Bush")];
    f.tags.album_artists = vec![artist("Kate Bush")];
    f.duration = Some(DurationMs(ms));
    f
}

impl World {
    async fn new() -> Self {
        let (store, dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let admin = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let friend = tx.create_user(&chorus_domain::user::UserName::parse("friend").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        let key = async |user, name, kind| {
            register_device(&store, user, name, kind).await.unwrap().api_key.expose().to_owned()
        };
        // Admin is browser-only: the admin works from a session.
        let (admin_key, friend_key) =
            (common::session(&store, admin).await, key(friend, "phone", DeviceKind::ChorusApp).await);
        let scrobbler = key(admin, "pano", DeviceKind::Scrobbler).await;
        let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
        Self { app, store, admin: admin_key, friend: friend_key, scrobbler, dir }
    }

    async fn call(&self, method: &str, uri: &str, key: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (status, text) = common::call(&self.app, req(method, uri, key, body.as_ref())).await;
        (status, if text.is_empty() { Value::Null } else { serde_json::from_str(&text).unwrap_or(Value::String(text)) })
    }

    /// Two doubtful pairs (four recordings, two open review items).
    async fn two_pairs(&self) {
        for (title, a, b) in [("Cloudbusting", 309_000, 313_500), ("Running Up That Hill", 300_000, 304_500)] {
            add_file(&self.store, &doubtful(&format!("{title}/A"), "Hounds of Love", title, a)).await;
            add_file(&self.store, &doubtful(&format!("{title}/B"), "The Whole Story", title, b)).await;
        }
        let mut tx = self.store.write().await.unwrap();
        assert_eq!(tx.identify().await.unwrap().reviews_opened, 2);
        tx.commit().await.unwrap();
    }

    async fn recordings(&self) -> u64 {
        self.store.counts().await.unwrap().recordings
    }

    async fn open_items(&self) -> Vec<Value> {
        let (status, page) = self.call("GET", "/api/reviews?state=open", &self.admin, None).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        page["items"].as_array().unwrap().clone()
    }

    /// The uuids of the library's recordings (via the browse API).
    async fn recording_uids(&self) -> Vec<String> {
        let (status, page) = self.call("GET", "/api/library/tracks?limit=50", &self.admin, None).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        page["items"].as_array().unwrap().iter().map(|t| t["recording"].as_str().unwrap().to_owned()).collect()
    }
}

/// Every curate route, with a placeholder id (a non-curator must be stopped before any lookup).
const CURATE_ROUTES: &[(&str, &str)] = &[
    ("GET", "/api/reviews"),
    ("GET", "/api/reviews/0190f3a4-7b2c-7d3e-8f40-123456789abc"),
    ("POST", "/api/reviews/0190f3a4-7b2c-7d3e-8f40-123456789abc"),
    ("POST", "/api/reviews/batch"),
    ("GET", "/api/history"),
    ("GET", "/api/library/recording/0190f3a4-7b2c-7d3e-8f40-123456789abc/history"),
    ("POST", "/api/history/0190f3a4-7b2c-7d3e-8f40-123456789abc/undo"),
    ("POST", "/api/merges"),
    ("POST", "/api/admin/scans"),
    ("GET", "/api/admin/scans"),
    ("DELETE", "/api/admin/scans"),
];

fn body_for(method: &str, path: &str) -> Option<Value> {
    match (method, path) {
        ("POST", "/api/reviews/batch") => Some(json!({"decisions": []})),
        ("POST", "/api/merges") => Some(json!({
            "from": {"kind": "recording", "id": "0190f3a4-7b2c-7d3e-8f40-123456789abc"},
            "into": {"kind": "recording", "id": "0190f3a4-7b2c-7d3e-8f40-123456789abd"}})),
        ("POST", p) if p.starts_with("/api/reviews/") => Some(json!({"verdict": "accept"})),
        _ => None,
    }
}

#[tokio::test]
async fn only_curators_curate_and_admins_grant_it() {
    let w = World::new().await;
    for &(method, path) in CURATE_ROUTES {
        for key in [&w.friend, &w.scrobbler] {
            let (status, body) = w.call(method, path, key, body_for(method, path)).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}: {body}");
        }
    }
    let (_, me) = w.call("GET", "/api/me", &w.friend, None).await;
    assert_eq!((&me["admin"], &me["curate"]), (&json!(false), &json!(false)), "{me}");
    let (_, me) = w.call("GET", "/api/me", &w.admin, None).await;
    assert_eq!(me["version"], env!("CARGO_PKG_VERSION"), "an app compares its own with it");
    assert_eq!(me["curate"], json!(true), "admins curate: {me}");

    // Admin routes: an admin only.
    let friend = w.store.user_by_name("friend").await.unwrap().unwrap().uid;
    let curate = format!("/api/admin/users/{friend}/curate");
    for (method, path, body) in
        [("GET", "/api/admin/jobs", None), ("PUT", curate.as_str(), Some(json!({"curator": true})))]
    {
        let (status, refused) = w.call(method, path, &w.friend, body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {refused}");
    }
    let grant = |on: bool| w.call("PUT", &curate, &w.admin, Some(json!({"curator": on})));
    let (status, granted) = grant(true).await;
    assert_eq!(status, StatusCode::OK, "{granted}");
    assert_eq!(granted, json!({"id": friend.to_string(), "user": "friend", "curator": true, "curates": true}));
    let (status, page) = w.call("GET", "/api/reviews", &w.friend, None).await;
    assert_eq!(status, StatusCode::OK, "granted: {page}");
    let (_, me) = w.call("GET", "/api/me", &w.friend, None).await;
    assert_eq!(me["curate"], json!(true), "{me}");
    let (status, _) = w.call("GET", "/api/admin/jobs", &w.friend, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "curating doesn't make an admin");

    let (status, revoked) = grant(false).await;
    assert_eq!((status, &revoked["curates"]), (StatusCode::OK, &json!(false)), "{revoked}");
    let (status, _) = w.call("GET", "/api/reviews", &w.friend, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "revoked at once");
    let nobody = format!("/api/admin/users/{}/curate", chorus_domain::id::UserUid::from_u128(0x7e57_0004));
    let (status, _) = w.call("PUT", &nobody, &w.admin, Some(json!({"curator": true}))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn accepting_a_review_merges_and_undo_restores_it() {
    let w = World::new().await;
    w.two_pairs().await;
    let items = w.open_items().await;
    assert_eq!(items.len(), 2);
    let item = &items[0];
    assert_eq!((&item["kind"], &item["decidable"]), (&json!("merge_recordings"), &json!(true)), "{item}");
    let sides = item["sides"].as_array().unwrap();
    assert_eq!(sides.len(), 2, "{item}");
    assert_eq!(sides[0]["now"]["artist"], json!("Kate Bush"), "{item}");
    assert_eq!(sides[0]["now"]["count"], json!(1), "one file: {item}");
    let url = format!("/api/reviews/{}", item["id"].as_str().unwrap());
    let (status, one) = w.call("GET", &url, &w.admin, None).await;
    assert_eq!((status, &one["id"]), (StatusCode::OK, &item["id"]));

    let (status, decided) = w.call("POST", &url, &w.admin, Some(json!({"verdict": "accept"}))).await;
    assert_eq!((status, &decided["outcome"]), (StatusCode::OK, &json!("merged")), "{decided}");
    assert_eq!(w.recordings().await, 3);
    let (status, again) = w.call("POST", &url, &w.admin, Some(json!({"verdict": "reject"}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "decided once: {again}");
    let (_, page) = w.call("GET", "/api/reviews", &w.admin, None).await;
    assert_eq!((&page["open"], &page["total"]), (&json!(1), &json!(2)), "{page}");

    // The journal shows the merge, by the owner, as undoable.
    let (status, history) = w.call("GET", "/api/history?actor=user&kind=merge", &w.admin, None).await;
    assert_eq!(status, StatusCode::OK, "{history}");
    let merge = &history["items"][0];
    assert_eq!(
        (&merge["id"], &merge["actor_name"], &merge["undoable"]),
        (&decided["event"], &json!("owner"), &json!(true))
    );
    let gone = merge["from"]["id"].as_str().unwrap();
    assert_eq!(merge["from"]["kind"], json!("recording"));
    let (status, own) = w.call("GET", &format!("/api/library/recording/{gone}/history"), &w.admin, None).await;
    assert_eq!((status, own["items"].as_array().unwrap().len()), (StatusCode::OK, 1), "{own}");
    let (_, scans) = w.call("GET", "/api/history?actor=scan", &w.admin, None).await;
    assert_eq!(scans["items"], json!([]), "nothing by the scanner here");

    // Undo puts the merged-away recording back, under its own uuid.
    let undo = format!("/api/history/{}/undo", decided["event"].as_str().unwrap());
    let (status, split) = w.call("POST", &undo, &w.admin, None).await;
    assert_eq!(
        (status, &split["kind"], &split["undoes"]),
        (StatusCode::OK, &json!("split"), &decided["event"]),
        "{split}"
    );
    assert_eq!(w.recordings().await, 4);
    assert!(w.recording_uids().await.iter().any(|u| u == gone), "the old uuid is live again");
    let (status, twice) = w.call("POST", &undo, &w.admin, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "already undone: {twice}");
    let (_, own) = w.call("GET", &format!("/api/library/recording/{gone}/history"), &w.admin, None).await;
    assert_eq!(own["items"].as_array().unwrap().len(), 2, "the merge and its split: {own}");
}

#[tokio::test]
async fn a_batch_is_all_or_nothing() {
    let w = World::new().await;
    w.two_pairs().await;
    let ids: Vec<Value> = w.open_items().await.iter().map(|i| i["id"].clone()).collect();
    let bad = json!({"decisions": [
        {"id": ids[0], "verdict": "accept"}, {"id": ids[1], "verdict": "accept"}, {"id": ids[0], "verdict": "reject"}]});
    let (status, refused) = w.call("POST", "/api/reviews/batch", &w.admin, Some(bad)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    assert_eq!((w.open_items().await.len(), w.recordings().await), (2, 4), "nothing was decided");

    let good = json!({"decisions": [{"id": ids[0], "verdict": "accept"}, {"id": ids[1], "verdict": "reject"}]});
    let (status, done) = w.call("POST", "/api/reviews/batch", &w.admin, Some(good)).await;
    assert_eq!(status, StatusCode::OK, "{done}");
    let outcomes: Vec<&Value> = done["decided"].as_array().unwrap().iter().map(|d| &d["outcome"]).collect();
    assert_eq!(outcomes, [&json!("merged"), &json!("kept_apart")]);
    assert_eq!((w.open_items().await.len(), w.recordings().await), (0, 3));
}

#[tokio::test]
async fn merges_by_hand_undo_in_order() {
    let w = World::new().await;
    w.two_pairs().await;
    let recs = w.recording_uids().await;
    let merge = async |from: &str, into: &str| {
        let body = json!({"from": {"kind": "recording", "id": from}, "into": {"kind": "recording", "id": into}});
        w.call("POST", "/api/merges", &w.admin, Some(body)).await
    };
    let (status, first) = merge(&recs[0], &recs[1]).await;
    assert_eq!(
        (status, &first["kind"], &first["actor"]),
        (StatusCode::CREATED, &json!("merge"), &json!("user")),
        "{first}"
    );
    let (status, same) = merge(&recs[0], &recs[1]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "already one (the old uuid follows the merge): {same}");
    let (status, second) = merge(&recs[1], &recs[2]).await;
    assert_eq!(status, StatusCode::CREATED, "{second}");
    assert_eq!(w.recordings().await, 2);

    let undo = |e: &Value| format!("/api/history/{}/undo", e["id"].as_str().unwrap());
    let (status, refused) = w.call("POST", &undo(&first), &w.admin, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "its survivor was merged away since: {refused}");
    assert!(
        refused["error"].as_str().unwrap().contains(second["id"].as_str().unwrap()),
        "names the later merge: {refused}"
    );
    for e in [&second, &first] {
        let (status, split) = w.call("POST", &undo(e), &w.admin, None).await;
        assert_eq!(status, StatusCode::OK, "{split}");
    }
    assert_eq!(w.recordings().await, 4);

    let artist = json!({"kind": "artist", "id": recs[0]});
    let (status, _) = w.call("POST", "/api/merges", &w.admin, Some(json!({"from": artist, "into": artist}))).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "a recording's uuid names no artist");
    let mixed = json!({"from": {"kind": "recording", "id": recs[0]}, "into": {"kind": "release", "id": recs[1]}});
    let (status, _) = w.call("POST", "/api/merges", &w.admin, Some(mixed)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "different kinds");
}

#[tokio::test]
async fn scans_run_in_the_background_and_report() {
    let w = World::new().await;
    std::fs::create_dir_all(w.dir.path().join("lib")).unwrap();
    let (status, started) = w.call("POST", "/api/admin/scans", &w.admin, None).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{started}");
    let mut status_now = started;
    for _ in 0..200 {
        if status_now["running"].is_null() && !status_now["last"].is_null() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        status_now = w.call("GET", "/api/admin/scans", &w.admin, None).await.1;
    }
    let last = &status_now["last"];
    assert_eq!((&last["state"], &last["seen"]), (&json!("finished"), &json!(0)), "{status_now}");
    assert_eq!(last["identify"]["reviews_opened"], json!(0), "{status_now}");

    let (status, none) = w.call("DELETE", "/api/admin/scans", &w.admin, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "nothing to end: {none}");

    let (status, totals) = w.call("GET", "/api/library/stats", &w.scrobbler, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "stats need `library`: {totals}");
    add_file(&w.store, &file("Sync/x.opus", "Archangel", 1, Codec::Opus)).await;
    let (status, totals) = w.call("GET", "/api/library/stats", &w.friend, None).await;
    assert_eq!(status, StatusCode::OK, "{totals}");
    assert_eq!((&totals["recordings"], &totals["by_codec"]), (&json!(1), &json!([{"codec": "opus", "files": 1}])));

    let (status, jobs) = w.call("GET", "/api/admin/jobs", &w.admin, None).await;
    assert_eq!(status, StatusCode::OK, "{jobs}");
    assert_eq!(
        (&jobs["musicbrainz"]["matched"], &jobs["outbox"], &jobs["scan"]),
        (&json!(0), &json!([]), &Value::Null)
    );
}
