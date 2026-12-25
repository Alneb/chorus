//! A user's own settings (`/api/me/settings`, design/SETTINGS.md): defaults, a patch, the sync
//! change only that user sees, and "show hidden" honoured by the catalogue reads.

use crate::common;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use axum::Router;
use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_auth::register_device;
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_services::background::{Background, Job, WEEKLIES};
use chorus_store::testutil::{add_file, file, store};
use common::req;
use serde_json::{Value, json};

struct World {
    app: Router,
    background: Background,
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
        let admin = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let friend = tx.create_user(&chorus_domain::user::UserName::parse("friend").unwrap(), false).await.unwrap();
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();
        let admin_key = common::session(&store, admin).await;
        let friend_key =
            register_device(&store, friend, "phone", DeviceKind::ChorusApp).await.unwrap().api_key.expose().to_owned();
        let state = common::state(store.clone(), dir.path(), Deployment::local(), false);
        let background = state.background.clone();
        Self { app: router(Arc::new(state)), background, admin: admin_key, friend: friend_key, _dir: dir }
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
    let defaults = json!({"show_hidden": false, "lb_weeklies": false, "like_owns": false, "keep_playing": false, "songs_to_try": "both", "reviewers": [], "shuffle_algorithm": "spread", "stream_quality": {"wifi": "original", "mobile": "normal"}});
    assert_eq!(w.ok(&friend, "GET", path, None).await, defaults, "defaults");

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
    assert_eq!(s["show_hidden"], true);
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

/// Stream quality (owner, session 009): one setting per person, a device of theirs may override
/// it; its owner's sessions and the device's own key can see or change the override.
#[tokio::test]
async fn stream_quality_per_person_and_per_device() {
    let w = World::new().await;
    let quality = |wifi: &str, mobile: &str| json!({"wifi": wifi, "mobile": mobile});
    let s = w.ok(&w.admin, "PATCH", "/api/me/settings", Some(json!({"stream_quality": quality("high", "low")}))).await;
    assert_eq!(s["stream_quality"], quality("high", "low"));
    let other = w.ok(&w.friend, "GET", "/api/me/settings", None).await;
    assert_eq!(other["stream_quality"], quality("original", "normal"), "per person");
    let bad =
        w.call(&w.admin, "PATCH", "/api/me/settings", Some(json!({"stream_quality": quality("flac", "low")}))).await;
    assert_eq!(bad.0.as_u16() / 100, 4, "an unknown preset is refused");

    let (status, made) =
        w.call(&w.admin, "POST", "/api/devices", Some(json!({"name": "car", "kind": "subsonic_app"}))).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["device_id"].as_str().unwrap().to_owned();
    let uri = format!("/api/devices/{id}/stream-quality");
    assert_eq!(w.ok(&w.admin, "GET", &uri, None).await, json!({"quality": null}), "follows the person");
    let before = w.settings_changes(&w.admin).await;
    let opus = json!({"quality": quality("normal", "normal")});
    assert_eq!(w.ok(&w.admin, "PUT", &uri, Some(opus.clone())).await, opus);
    assert_eq!(w.ok(&w.admin, "GET", &uri, None).await, opus);
    assert_eq!(w.settings_changes(&w.admin).await, before + 1, "the user's devices hear of it");
    // Another person's device key can't reach it: not its device, a 404 like a missing one.
    assert_eq!(w.call(&w.friend, "GET", &uri, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.call(&w.friend, "PUT", &uri, Some(opus.clone())).await.0, StatusCode::NOT_FOUND);
    w.ok(&w.admin, "PUT", &uri, Some(json!({"quality": null}))).await;
    assert_eq!(w.ok(&w.admin, "GET", &uri, None).await, json!({"quality": null}), "cleared");
}

/// A device key reads and sets its own device's stream quality, and no other device's, not even
/// one of the same person's (owner, session 012); a key without `stream` is refused first.
#[tokio::test]
async fn a_device_key_manages_its_own_stream_quality_only() {
    let w = World::new().await;
    let new_device = async |name: &str, kind: &str| {
        let (status, made) = w.call(&w.admin, "POST", "/api/devices", Some(json!({"name": name, "kind": kind}))).await;
        assert_eq!(status, StatusCode::CREATED, "{made}");
        let id = made["device_id"].as_str().unwrap().to_owned();
        (format!("/api/devices/{id}/stream-quality"), made["api_key"].as_str().unwrap().to_owned())
    };
    let (tui_uri, tui_key) = new_device("tui", "chorus_app").await;
    let (car_uri, _) = new_device("car", "subsonic_app").await;
    let (_, scrobbler_key) = new_device("scrobbler", "scrobbler").await;
    let low = json!({"quality": {"wifi": "low", "mobile": "low"}});

    // Its own: read, set, read back, clear.
    assert_eq!(w.ok(&tui_key, "GET", &tui_uri, None).await, json!({"quality": null}));
    let before = w.settings_changes(&w.admin).await;
    assert_eq!(w.ok(&tui_key, "PUT", &tui_uri, Some(low.clone())).await, low);
    assert_eq!(w.ok(&tui_key, "GET", &tui_uri, None).await, low);
    assert_eq!(w.settings_changes(&w.admin).await, before + 1, "the user's devices hear of it");
    // The person's session sees what the device set, and still manages it.
    assert_eq!(w.ok(&w.admin, "GET", &tui_uri, None).await, low);
    w.ok(&w.admin, "PUT", &tui_uri, Some(json!({"quality": null}))).await;
    assert_eq!(w.ok(&tui_key, "GET", &tui_uri, None).await, json!({"quality": null}), "cleared by the session");

    // Another device of the same person: a 404, and nothing written.
    assert_eq!(w.call(&tui_key, "GET", &car_uri, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.call(&tui_key, "PUT", &car_uri, Some(low.clone())).await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.ok(&w.admin, "GET", &car_uri, None).await, json!({"quality": null}));

    // A key without `stream` (a scrobbler) is refused before any lookup, its own device or not.
    assert_eq!(w.call(&scrobbler_key, "GET", &tui_uri, None).await.0, StatusCode::FORBIDDEN);
}

/// The settings of a server nobody changed.
fn defaults() -> Value {
    json!({
        "outbox_interval_secs": 30,
        "playlist_files": true,
        "playlist_sync_secs": 60,
        "playlist_dir": null,
        "library_read_only": false,
        "playlist_import_at_scan": true,
        "stream_cache_gb": 25,
        "transcode_cache_mib": 2048,
        "art_cache_mib": 512,
        "scan_every_hours": 0,
        "download_dir": null,
        "download_pattern": null,
        "download_pattern_default": chorus_domain::download::DEFAULT_PATTERN,
        "download_format": "original",
        "lyrics_lookup": true,
        "cover_lookup": true,
        "people_lookup": false,
        "invidious_sites": null,
        "magazine_lookup": true,
        "path_rules": null,
        "path_rule_sets": [],
        "locked": []
    })
}

/// Server settings: admin-only, range-checked, journaled, applied live, undoable once.
#[tokio::test]
async fn server_settings_are_admin_journaled_live_and_undoable() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let admin = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    let friend = tx.create_user(&chorus_domain::user::UserName::parse("friend").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let admin_key = common::session(&store, admin).await;
    let friend_key = common::session(&store, friend).await;
    let state = Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false));
    let live = state.server_settings.subscribe();
    let w = World {
        background: state.background.clone(),
        app: router(state),
        admin: admin_key,
        friend: friend_key,
        _dir: dir,
    };
    let path = "/api/admin/settings";

    assert_eq!(w.call(&w.friend, "GET", path, None).await.0, StatusCode::FORBIDDEN);
    let page = w.ok(&w.admin, "GET", path, None).await;
    assert_eq!(page["settings"], defaults(), "defaults");
    assert_eq!(page["history"], json!([]));

    for bad in [
        json!({"outbox_interval_secs": 0}),
        json!({"playlist_sync_secs": 100_000}),
        json!({"playlist_sync_secs": 0}),
        json!({"scan_every_hours": 9000}),
    ] {
        assert_eq!(w.call(&w.admin, "PATCH", path, Some(bad)).await.0, StatusCode::BAD_REQUEST);
    }
    let page = w.ok(&w.admin, "PATCH", path, Some(json!({"outbox_interval_secs": 5, "playlist_sync_secs": 60}))).await;
    assert_eq!(page["settings"]["outbox_interval_secs"], 5);
    let history = page["history"].as_array().unwrap();
    assert_eq!(history.len(), 1, "one entry, naming only what changed");
    assert_eq!(history[0]["changes"], json!([{"key": "outbox_interval_secs", "before": 30, "after": 5}]));
    assert_eq!(live.borrow().outbox_interval_secs, 5, "applied live");
    let same = w.ok(&w.admin, "PATCH", path, Some(json!({"outbox_interval_secs": 5}))).await;
    assert_eq!(same["history"].as_array().unwrap().len(), 1, "no change, no entry");

    // Private to admins: not in the library journal, and its undo route doesn't take it.
    let id = history[0]["id"].as_str().unwrap().to_owned();
    let lib = w.ok(&w.admin, "GET", "/api/history", None).await;
    assert!(!lib.to_string().contains(&id), "not in the library journal");
    assert_eq!(w.call(&w.admin, "POST", &format!("/api/history/{id}/undo"), None).await.0, StatusCode::NOT_FOUND);

    let undo = format!("{path}/history/{id}/undo");
    assert_eq!(w.call(&w.friend, "POST", &undo, None).await.0, StatusCode::FORBIDDEN);
    let page = w.ok(&w.admin, "POST", &undo, None).await;
    assert_eq!(page["settings"]["outbox_interval_secs"], 30, "the earlier value is back");
    assert_eq!(live.borrow().outbox_interval_secs, 30);
    let h = page["history"].as_array().unwrap();
    assert_eq!((h.len(), h[0]["undoes"].as_str(), h[1]["undone"].as_bool()), (2, Some(id.as_str()), Some(true)));
    assert_eq!(w.call(&w.admin, "POST", &undo, None).await.0, StatusCode::BAD_REQUEST, "undone already");
    assert_eq!(store.server_settings().await.unwrap(), chorus_domain::settings::ServerSettings::default());

    // The playlist folder: a path that must exist; null unsets it.
    for bad in
        [json!({"playlist_dir": "/no/such/folder"}), json!({"playlist_dir": "relative"}), json!({"playlist_dir": 5})]
    {
        let (status, _) = w.call(&w.admin, "PATCH", path, Some(bad.clone())).await;
        assert!(matches!(status, StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY), "{bad}: {status}");
    }
    let folder = tempfile::tempdir().unwrap();
    let at = folder.path().to_string_lossy().into_owned();
    let page = w.ok(&w.admin, "PATCH", path, Some(json!({"playlist_dir": format!("{at}/")}))).await;
    assert_eq!(page["settings"]["playlist_dir"], json!(at), "kept without its trailing slash");
    assert_eq!(page["history"][0]["changes"], json!([{"key": "playlist_dir", "before": null, "after": at}]));
    assert_eq!(live.borrow().playlist_dir.as_deref(), Some(at.as_str()), "applied live");
    let page = w.ok(&w.admin, "PATCH", path, Some(json!({"outbox_interval_secs": 7}))).await;
    assert_eq!(page["settings"]["playlist_dir"], json!(at), "absent: left as it is");
    let page = w.ok(&w.admin, "PATCH", path, Some(json!({"playlist_dir": null}))).await;
    assert_eq!(page["settings"]["playlist_dir"], Value::Null, "null: unset");
    let id = page["history"][0]["id"].as_str().unwrap().to_owned();
    let page = w.ok(&w.admin, "POST", &format!("{path}/history/{id}/undo"), None).await;
    assert_eq!(page["settings"]["playlist_dir"], json!(at), "the undo brings the folder back");

    // The two flags (design/SETTINGS.md §Read-only library): set from the admin page like the
    // rest, one journal entry, applied live (the playlist mirror watches `library_writes`).
    let (status, _) = w.call(&w.admin, "PATCH", path, Some(json!({"library_read_only": "yes"}))).await;
    assert!(matches!(status, StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY), "{status}");
    let both = json!({"library_read_only": true, "playlist_import_at_scan": false});
    let page = w.ok(&w.admin, "PATCH", path, Some(both)).await;
    let s = &page["settings"];
    assert_eq!((s["library_read_only"].as_bool(), s["playlist_import_at_scan"].as_bool()), (Some(true), Some(false)));
    assert_eq!(
        page["history"][0]["changes"],
        json!([
            {"key": "library_read_only", "before": false, "after": true},
            {"key": "playlist_import_at_scan", "before": true, "after": false}
        ])
    );
    assert!(live.borrow().library_writes.is_read_only() && !live.borrow().playlist_import_at_scan, "applied live");
    let id = page["history"][0]["id"].as_str().unwrap().to_owned();
    let page = w.ok(&w.admin, "POST", &format!("{path}/history/{id}/undo"), None).await;
    assert_eq!(page["settings"]["library_read_only"], false, "the undo makes the library writable again");
    assert!(!live.borrow().library_writes.is_read_only());
}

/// `--read-only-library` locks the mode on (owner, session 012): the page names the lock, a
/// PATCH or an undo that would turn it off is a 409 naming the flag (and changes nothing, not
/// even the other keys of that patch), `chorusd settings set` (the store's set by key) refuses
/// too, other settings still change, and a start without the flag lifts the lock.
#[tokio::test]
async fn a_start_flag_locks_read_only_mode_until_a_start_without_it() {
    use chorus_domain::settings::{ServerSettingKey, SettingLock, SettingValue};
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let admin = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let admin_key = common::session(&store, admin).await;
    let state = Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false));
    let w = World {
        background: state.background.clone(),
        app: router(state),
        admin: admin_key.clone(),
        friend: admin_key,
        _dir: dir,
    };
    let path = "/api/admin/settings";

    // Turned on over the API first (an undoable entry), then the start flag locks it.
    let page = w.ok(&w.admin, "PATCH", path, Some(json!({"library_read_only": true}))).await;
    let on = page["history"][0]["id"].as_str().unwrap().to_owned();
    let mut tx = store.write().await.unwrap();
    tx.set_server_setting_locks(&[SettingLock::ReadOnlyLibraryFlag]).await.unwrap();
    tx.commit().await.unwrap();

    let page = w.ok(&w.admin, "GET", path, None).await;
    assert_eq!(
        page["settings"]["locked"],
        json!([{"key": "library_read_only", "by": "read_only_library_flag", "flag": "--read-only-library"}])
    );
    let entries = page["history"].as_array().unwrap().len();

    let off = json!({"library_read_only": false, "outbox_interval_secs": 9});
    let (status, body) = w.call(&w.admin, "PATCH", path, Some(off)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body.to_string().contains("--read-only-library"), "names the flag: {body}");
    let (status, body) = w.call(&w.admin, "POST", &format!("{path}/history/{on}/undo"), None).await;
    assert_eq!(status, StatusCode::CONFLICT, "an undo can't turn it off either: {body}");
    let page = w.ok(&w.admin, "GET", path, None).await;
    let s = &page["settings"];
    assert_eq!((s["library_read_only"].as_bool(), s["outbox_interval_secs"].as_u64()), (Some(true), Some(30)));
    assert_eq!(page["history"].as_array().unwrap().len(), entries, "nothing journaled");
    assert_eq!(page["history"][0]["undone"], false, "the refused undo left no mark");

    // `chorusd settings set library_read_only false` goes through the same store call.
    let mut tx = store.write().await.unwrap();
    let by = chorus_store::Actor::User(admin);
    let cli = tx.set_server_setting(ServerSettingKey::LibraryReadOnly, SettingValue::Flag(false), &by).await;
    assert!(matches!(&cli, Err(chorus_store::StoreError::Conflict(m)) if m.contains("--read-only-library")), "{cli:?}");
    drop(tx);

    // Other settings, and re-stating the locked value, still work.
    let both = json!({"library_read_only": true, "outbox_interval_secs": 9});
    let page = w.ok(&w.admin, "PATCH", path, Some(both)).await;
    assert_eq!(page["settings"]["outbox_interval_secs"], 9);

    // A start without the flag lifts the lock; then the mode turns off like any setting.
    let mut tx = store.write().await.unwrap();
    tx.set_server_setting_locks(&[]).await.unwrap();
    tx.commit().await.unwrap();
    let page = w.ok(&w.admin, "PATCH", path, Some(json!({"library_read_only": false}))).await;
    let s = &page["settings"];
    assert_eq!((s["library_read_only"].as_bool(), &s["locked"]), (Some(false), &json!([])));

    // A lock never sets a value: locking a writable library is refused.
    let mut tx = store.write().await.unwrap();
    assert!(tx.set_server_setting_locks(&[SettingLock::ReadOnlyLibraryFlag]).await.is_err());
}

#[tokio::test]
async fn turning_the_weekly_playlists_on_looks_for_them_at_once() {
    let w = World::new().await;
    let looks = Arc::new(AtomicU32::new(0));
    let seen = looks.clone();
    let job = Job::new(WEEKLIES, Duration::from_secs(3600), move || {
        seen.fetch_add(1, Ordering::SeqCst);
        async { Ok(false) }
    });
    w.background.start(job);
    let after = async |n: u32| {
        for _ in 0..500 {
            if looks.load(Ordering::SeqCst) >= n && w.background.list()[0].next_at.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        // Long enough for one too many to show.
        tokio::time::sleep(Duration::from_millis(100)).await;
        looks.load(Ordering::SeqCst)
    };
    assert_eq!(after(1).await, 1, "at the start");
    let set = async |on: bool| {
        w.ok(&w.friend, "PATCH", "/api/me/settings", Some(json!({"lb_weeklies": on}))).await;
    };
    set(true).await;
    assert_eq!(after(2).await, 2, "turned on");
    set(true).await;
    set(false).await;
    assert_eq!(after(2).await, 2, "it was on already, and off needs no look");
    w.background.stop().await;
}
