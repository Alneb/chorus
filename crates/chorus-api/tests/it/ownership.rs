//! Router-wide data-ownership sweep, driven by the OpenAPI document: alice makes private things
//! (a playlist, a folder, a listen, a like, a star, a rating, an exclusion, a device); bob, with
//! every scope a user can hold, then calls every route:
//!
//! * a route naming one of alice's private ids answers bob 404, with a body that would work for
//!   alice (not 403: whether alice's thing exists is not bob's business);
//! * no list bob reads carries alice's private names;
//! * afterwards alice's things are exactly as they were.
//!
//! A new route is covered the moment it is described.

use crate::common;
use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_auth::register_device;
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_store::testutil::{add_file, file};
use common::req;
use serde_json::{Value, json};

/// Names only alice's private things carry.
const MARKERS: &[&str] = &["Alice Secret Mix", "Alice Folder", "alice-phone"];

/// The routes that show alice's things to alice: compared before and after bob's sweep.
const ALICE_VIEWS: &[&str] = &[
    "/api/playlists",
    "/api/listens",
    "/api/listens/songs",
    "/api/discover/home",
    "/api/discover/map",
    "/api/listens/artists",
    "/api/listens/stats",
    "/api/likes",
    "/api/stars",
    "/api/ratings",
    "/api/exclusions",
];

struct World {
    app: Router,
    alice: String,
    bob: String,
    bob_session: String,
    /// `{param type}` → alice's id of that type.
    ids: Vec<(&'static str, String)>,
    /// A body each write aimed at alice's things would succeed with for alice: so bob's refusal
    /// is the ownership check, not a malformed body.
    bodies: Vec<(&'static str, Value)>,
    playlist: String,
    _dir: tempfile::TempDir,
}

async fn call(app: &Router, method: &str, uri: &str, cred: &str, body: Option<Value>) -> (StatusCode, String) {
    common::call(app, req(method, uri, cred, body.as_ref())).await
}

async fn ok(app: &Router, method: &str, uri: &str, cred: &str, body: Value) -> Value {
    let (status, text) = call(app, method, uri, cred, (!body.is_null()).then_some(body)).await;
    assert!(status.is_success(), "{method} {uri}: {status} {text}");
    if text.is_empty() { Value::Null } else { common::json_of(&text) }
}

impl World {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = common::store(dir.path()).await;
        let (_, track) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
        let track = store.uid_of(track).await.unwrap().unwrap().to_string();
        let mut tx = store.write().await.unwrap();
        let alice = tx.create_user(&chorus_domain::user::UserName::parse("alice").unwrap(), false).await.unwrap();
        let bob = tx.create_user(&chorus_domain::user::UserName::parse("bob").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        let phone = register_device(&store, alice, "alice-phone", DeviceKind::ChorusApp).await.unwrap();
        let bob_key =
            register_device(&store, bob, "bob-phone", DeviceKind::ChorusApp).await.unwrap().api_key.expose().to_owned();
        let bob_session = common::session(&store, bob).await;
        let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
        let a = phone.api_key.expose().to_owned();

        let folder = ok(&app, "POST", "/api/playlist-folders", &a, json!({"name": "Alice Folder"})).await;
        let playlist = ok(&app, "POST", "/api/playlists", &a, json!({"name": "Alice Secret Mix"})).await;
        let pl = playlist["id"].as_str().unwrap().to_owned();
        let (_, t) = call(&app, "GET", &format!("/api/library/tracks/{track}"), &a, None).await;
        let rec = common::json_of(&t)["recording"].as_str().unwrap().to_owned();
        ok(&app, "POST", &format!("/api/playlists/{pl}/entries"), &a, json!({"recordings": [&rec]})).await;
        ok(&app, "PUT", &format!("/api/likes/{rec}"), &a, json!({"feeling": "love"})).await;
        let release = store_release(&app, &a).await;
        ok(&app, "PUT", &format!("/api/stars/release/{release}"), &a, Value::Null).await;
        ok(&app, "PUT", &format!("/api/ratings/recording/{rec}"), &a, json!({"stars": 4})).await;
        ok(&app, "PUT", &format!("/api/exclusions/recording/{rec}"), &a, Value::Null).await;
        let play = "0b6b1f4e-2f0e-4d7e-b8f7-2b1f0a4f5c11";
        let ev = |seq: u32, at: i64, event: Value| json!({"play": play, "track": &track, "seq": seq, "at": at, "event": event});
        let t = 1_700_000_000_000_i64;
        let events = json!({"events": [
            ev(0, t, json!({"kind": "started", "at": 0})),
            ev(1, t + 200_000, json!({"kind": "ended", "at": 200_000, "reason": "completed"})),
        ]});
        ok(&app, "POST", "/api/plays", &a, events).await;
        let (_, listens) = call(&app, "GET", "/api/listens", &a, None).await;
        let listen = common::json_of(&listens)[0]["id"].as_str().unwrap_or("null").to_owned();
        assert_ne!(listen, "null", "alice has a listen: {listens}");

        let (_, detail) = call(&app, "GET", &format!("/api/playlists/{pl}"), &a, None).await;
        let entry = common::json_of(&detail)["entries"][0]["id"].as_str().unwrap().to_owned();
        let bodies = vec![
            ("PATCH /api/playlist-folders/{id}", json!({"name": "Bob was here"})),
            ("PATCH /api/playlists/{id}", json!({"name": "Bob was here"})),
            ("POST /api/playlists/{id}/entries", json!({"recordings": [&rec]})),
            ("POST /api/playlists/{id}/entries/match", json!({"entry": &entry, "recording": &rec})),
            ("POST /api/playlists/{id}/entries/find", json!({"entry": &entry})),
            ("POST /api/playlists/{id}/entries/move", json!({"entry": &entry})),
            ("POST /api/playlists/{id}/like-all", json!({})),
            ("POST /api/library/recordings/{id}/split", json!({"tracks": []})),
            ("POST /api/library/releases/{id}/split", json!({"tracks": []})),
            ("POST /api/library/release-groups/{id}/split", json!({"editions": []})),
            ("POST /api/library/artists/{id}/split", json!({"albums": [], "disambiguation": "another"})),
            ("POST /api/playlists/{id}/entries/remove", json!({"entries": [&entry]})),
            ("PUT /api/playlists/{id}/members", json!({"user": "bob", "role": "editor"})),
            ("PUT /api/playlists/{id}/owner", json!({"user": "bob"})),
            ("PUT /api/playlists/{id}/listenbrainz", json!({"public": true})),
            ("POST /api/playlists/{id}/copy", json!({})),
            ("PUT /api/devices/{id}/stream-quality", json!({"quality": {"wifi": "low", "mobile": "low"}})),
            ("POST /api/devices/{id}/admin", json!({"admin": false})),
            ("POST /api/apps/{device}/command", json!({"kind": "pause"})),
        ];
        let ids = vec![
            ("PlaylistUid", pl.clone()),
            ("PlaylistFolderUid", folder["id"].as_str().unwrap().to_owned()),
            ("ListenUid", listen),
            ("DeviceUid", phone.device.uid.to_string()),
        ];
        Self { app, alice: a, bob: bob_key, bob_session, ids, bodies, playlist: pl, _dir: dir }
    }

    async fn alice_sees(&self) -> Vec<Value> {
        let mut out = Vec::new();
        let detail = format!("/api/playlists/{}", self.playlist);
        for v in ALICE_VIEWS.iter().copied().chain([detail.as_str()]) {
            let (status, text) = call(&self.app, "GET", v, &self.alice, None).await;
            assert_eq!(status, StatusCode::OK, "{v}: {text}");
            out.push(unsigned(common::json_of(&text)));
        }
        out
    }
}

/// `v` without its signed URLs (they carry an expiry, so they differ from one read to the next).
fn unsigned(mut v: Value) -> Value {
    match &mut v {
        Value::Object(m) => {
            m.retain(|k, _| !k.ends_with("_url"));
            for x in m.values_mut() {
                *x = unsigned(x.take());
            }
        }
        Value::Array(a) => {
            for x in a.iter_mut() {
                *x = unsigned(x.take());
            }
        }
        _ => {}
    }
    v
}

/// The release of the library's one track (for a star).
async fn store_release(app: &Router, key: &str) -> String {
    let (_, text) = call(app, "GET", "/api/library/albums", key, None).await;
    common::json_of(&text)["items"][0]["id"].as_str().unwrap().to_owned()
}

/// alice's id for a path parameter of this schema, if the parameter names something private.
fn private_id<'a>(w: &'a World, path: &str, param: &Value) -> Option<&'a str> {
    let schema = param["schema"]["$ref"].as_str().map(|r| r.trim_start_matches("#/components/schemas/"));
    let _ = path;
    let kind = schema?;
    w.ids.iter().find(|(k, _)| *k == kind).map(|(_, id)| id.as_str())
}

#[tokio::test]
async fn nobody_reaches_another_users_things() {
    let w = World::new().await;
    let before = w.alice_sees().await;
    let spec = serde_json::to_value(chorus_api::openapi_spec()).unwrap();
    let mut wrong = Vec::new();
    let mut aimed = 0;
    for (path, item) in spec["paths"].as_object().unwrap() {
        for (method, op) in item.as_object().unwrap() {
            let method = method.to_uppercase();
            let security = op["security"].as_array().unwrap();
            if security.iter().any(|s| s.as_object().is_some_and(serde_json::Map::is_empty)) {
                continue; // public
            }
            // Admin routes are about everyone by design.
            if security.iter().any(|s| s["device_key"] == json!(["admin"])) {
                continue;
            }
            let session_only = security.iter().all(|s| s.get("device_key").is_none());
            let cred = if session_only { &w.bob_session } else { &w.bob };
            let params: Vec<&Value> =
                op["parameters"].as_array().into_iter().flatten().filter(|p| p["in"] == "path").collect();
            let mut uri = path.clone();
            let mut private = false;
            for p in &params {
                let name = p["name"].as_str().unwrap();
                let value = match private_id(&w, path, p) {
                    Some(id) => {
                        private = true;
                        id.to_owned()
                    }
                    None => continue,
                };
                uri = uri.replace(&format!("{{{name}}}"), &value);
            }
            let has_body = op.get("requestBody").is_some();
            if private && !uri.contains('{') {
                aimed += 1;
                let body = has_body.then(|| {
                    let key = format!("{method} {path}");
                    let found = w.bodies.iter().find(|(k, _)| *k == key);
                    found.unwrap_or_else(|| panic!("{key}: add a body alice could send to `bodies`")).1.clone()
                });
                let (status, text) = call(&w.app, &method, &uri, cred, body).await;
                if status != StatusCode::NOT_FOUND {
                    wrong.push(format!("{method} {uri} as bob: {status} {text}"));
                }
            } else if method == "GET" && params.is_empty() && path.starts_with("/api/") && path != "/api/events" {
                let (_, text) = call(&w.app, &method, path, cred, None).await;
                if let Some(m) = MARKERS.iter().find(|m| text.contains(**m)) {
                    wrong.push(format!("GET {path} as bob shows alice's {m:?}: {text}"));
                }
            }
        }
    }
    assert!(aimed >= 12, "only {aimed} routes aimed at alice's ids: is the spec being read?");
    assert!(wrong.is_empty(), "bob reaches alice's things:\n{}", wrong.join("\n"));
    assert_eq!(w.alice_sees().await, before, "bob's attempts changed nothing of alice's");
}
