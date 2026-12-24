//! The admin routes: users, everyone's devices, every account's outbox and the playlist-file
//! sync. An admin's session may; a non-admin's session and a device key (no `admin` scope) get
//! 403 on every one of them.

use crate::common;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_auth::{SESSION_TTL_MS, new_session_token, register_device};
use chorus_domain::device::DeviceKind;
use chorus_domain::id::UserId;
use chorus_domain::outbox::Sink;
use chorus_store::testutil::store_with_lib as store;
use chorus_store::{SessionMethod, Store};
use common::{json_of, req};
use serde_json::{Value, json};

struct World {
    app: Router,
    store: Store,
    root: std::path::PathBuf,
    admin: String,
    guest: String,
    /// The admin's own device key (first-party scopes: no `admin`).
    admin_key: String,
    guest_key: String,
    _dir: tempfile::TempDir,
}

async fn session(store: &Store, user: UserId) -> String {
    let (token, hash) = new_session_token().unwrap();
    let mut tx = store.write().await.unwrap();
    let now =
        i64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis()).unwrap();
    tx.create_session(&hash, user, SessionMethod::Password, now + SESSION_TTL_MS).await.unwrap();
    tx.commit().await.unwrap();
    format!("chorus_session={}", token.expose())
}

impl World {
    async fn new() -> Self {
        let (store, dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let guest = tx.create_user(&chorus_domain::user::UserName::parse("guest").unwrap(), false).await.unwrap();
        chorus_store::sink_test_support::add_account(&mut tx, guest, Sink::ListenBrainz).await;
        tx.commit().await.unwrap();
        let key = async |user, name| {
            register_device(&store, user, name, DeviceKind::ChorusApp).await.unwrap().api_key.expose().to_owned()
        };
        let state = common::state(store.clone(), dir.path(), Deployment::local(), false);
        Self {
            app: router(Arc::new(state)),
            root: dir.path().join("lib"),
            admin: session(&store, owner).await,
            guest: session(&store, guest).await,
            admin_key: key(owner, "laptop").await,
            guest_key: key(guest, "phone").await,
            store,
            _dir: dir,
        }
    }

    async fn web(&self, method: &str, uri: &str, cookie: &str, body: Option<Value>) -> (StatusCode, Value) {
        let r = Request::builder().method(method).uri(uri).header(header::COOKIE, cookie);
        let r = match body {
            Some(b) => r.header(header::CONTENT_TYPE, "application/json").body(Body::from(b.to_string())),
            None => r.body(Body::empty()),
        };
        let (status, text) = common::call(&self.app, r.unwrap()).await;
        (status, if text.is_empty() { Value::Null } else { json_of(&text) })
    }
}

/// Every admin route, with a body where it needs one. `{user}` and `{device}` stand for the
/// guest's uuid and one of their devices'.
fn admin_routes() -> Vec<(&'static str, &'static str, Option<Value>)> {
    vec![
        ("GET", "/api/admin/users", None),
        ("POST", "/api/admin/users", Some(json!({"name": "x"}))),
        ("PUT", "/api/admin/users/{user}/password", Some(json!({"password": "long enough pw"}))),
        ("POST", "/api/admin/users/{user}/logout", None),
        ("PUT", "/api/admin/users/{user}/admin", Some(json!({"admin": true}))),
        ("GET", "/api/admin/devices", None),
        ("DELETE", "/api/admin/devices/{device}", None),
        ("GET", "/api/admin/sinks", None),
        ("GET", "/api/admin/discs", None),
        ("POST", "/api/admin/discs/1/again", None),
        ("POST", "/api/admin/playlist-files/sync", None),
        ("POST", "/api/admin/playlists/imports", Some(json!({"dir": ""}))),
    ]
}

#[tokio::test]
async fn only_admins_reach_the_admin_routes() {
    let w = World::new().await;
    let guest = w.store.user_by_name("guest").await.unwrap().unwrap();
    let device = w.store.devices_of(guest.id).await.unwrap()[0].uid;
    for (method, uri, body) in admin_routes() {
        let uri = &uri.replace("{user}", &guest.uid.to_string()).replace("{device}", &device.to_string());
        assert_eq!(
            w.web(method, uri, &w.guest, body.clone()).await.0,
            StatusCode::FORBIDDEN,
            "guest session: {method} {uri}"
        );
        for key in [&w.guest_key, &w.admin_key] {
            let (status, _) = common::call(&w.app, req(method, uri, key, body.as_ref())).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "device key: {method} {uri}");
        }
        let (status, _) =
            common::call(&w.app, Request::builder().method(method).uri(uri).body(Body::empty()).unwrap()).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "nobody: {method} {uri}");
    }
    assert!(w.store.user_by_name("x").await.unwrap().is_none(), "nothing was created");
}

#[tokio::test]
async fn admins_manage_users() {
    let w = World::new().await;
    let (status, made) = w
        .web("POST", "/api/admin/users", &w.admin, Some(json!({"name": " carol ", "password": "a good password"})))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(
        (made["name"].as_str(), made["admin"].as_bool(), made["has_password"].as_bool()),
        (Some("carol"), Some(false), Some(true))
    );
    assert_eq!(
        w.web("POST", "/api/admin/users", &w.admin, Some(json!({"name": "carol"}))).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        w.web("POST", "/api/admin/users", &w.admin, Some(json!({"name": "  "}))).await.0,
        StatusCode::BAD_REQUEST
    );
    let short = json!({"name": "dave", "password": "short"});
    assert_eq!(w.web("POST", "/api/admin/users", &w.admin, Some(short)).await.0, StatusCode::BAD_REQUEST);
    assert!(w.store.user_by_name("dave").await.unwrap().is_none(), "a refused password creates nobody");

    let (status, users) = w.web("GET", "/api/admin/users", &w.admin, None).await;
    assert_eq!(status, StatusCode::OK);
    let rows: Vec<_> = users
        .as_array()
        .unwrap()
        .iter()
        .map(|u| (u["name"].as_str().unwrap(), u["devices"].as_u64().unwrap()))
        .collect();
    assert_eq!(rows, [("carol", 0), ("guest", 1), ("owner", 1)]);
    assert!(!users.to_string().contains("argon2"), "no hashes: {users}");

    // Users are named by their uuids (the list carries them).
    let uid = |name: &str| {
        let u = users.as_array().unwrap().iter().find(|u| u["name"] == name).unwrap();
        u["id"].as_str().unwrap().to_owned()
    };
    let (guest, owner, carol) = (uid("guest"), uid("owner"), uid("carol"));
    assert_eq!(made["id"].as_str(), Some(carol.as_str()), "the created user's id is the listed one");
    let nobody = chorus_domain::id::UserUid::from_u128(0x7e57_0005);

    // Passwords.
    let pw = json!({"password": "guest's new password"});
    assert_eq!(
        w.web("PUT", &format!("/api/admin/users/{guest}/password"), &w.admin, Some(pw.clone())).await.0,
        StatusCode::NO_CONTENT
    );
    let hash = w.store.password_by_name("guest").await.unwrap().unwrap().hash.unwrap();
    assert!(chorus_auth::password::verify_password(Some(&hash), "guest's new password"));
    assert_eq!(
        w.web("PUT", &format!("/api/admin/users/{nobody}/password"), &w.admin, Some(pw.clone())).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        w.web("PUT", "/api/admin/users/guest/password", &w.admin, Some(pw)).await.0,
        StatusCode::BAD_REQUEST,
        "a name is not a user id"
    );

    // Logout everywhere: the guest's session ends, their device doesn't.
    let (status, out) = w.web("POST", &format!("/api/admin/users/{guest}/logout"), &w.admin, None).await;
    assert_eq!((status, out["sessions"].as_u64()), (StatusCode::OK, Some(1)));
    assert_eq!(w.web("GET", "/api/me", &w.guest, None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(common::call(&w.app, req("GET", "/api/me", &w.guest_key, None)).await.0, StatusCode::OK);

    // The admin flag; the last admin stays one.
    let demote = json!({"admin": false});
    assert_eq!(
        w.web("PUT", &format!("/api/admin/users/{owner}/admin"), &w.admin, Some(demote.clone())).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        w.web("PUT", &format!("/api/admin/users/{carol}/admin"), &w.admin, Some(json!({"admin": true}))).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        w.web("PUT", &format!("/api/admin/users/{owner}/admin"), &w.admin, Some(demote)).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(w.web("GET", "/api/admin/users", &w.admin, None).await.0, StatusCode::FORBIDDEN, "no longer an admin");
}

#[tokio::test]
async fn admins_see_and_revoke_every_device_and_read_every_outbox() {
    let w = World::new().await;
    let (status, all) = w.web("GET", "/api/admin/devices", &w.admin, None).await;
    assert_eq!(status, StatusCode::OK);
    let rows: Vec<_> =
        all.as_array().unwrap().iter().map(|d| (d["user"].as_str().unwrap(), d["name"].as_str().unwrap())).collect();
    assert_eq!(rows, [("guest", "phone"), ("owner", "laptop")]);
    let guest_phone = all[0]["id"].as_str().unwrap().to_owned();
    let guest = w.store.user_by_name("guest").await.unwrap().unwrap().uid.to_string();
    assert_eq!(all[0]["user_id"].as_str(), Some(guest.as_str()), "the owner's uuid");
    assert_eq!(
        w.web("DELETE", &format!("/api/admin/devices/{guest_phone}"), &w.admin, None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(common::call(&w.app, req("GET", "/api/me", &w.guest_key, None)).await.0, StatusCode::UNAUTHORIZED);
    let nowhere = format!("/api/admin/devices/{}", chorus_domain::id::DeviceUid::from_u128(0x7e57_0006));
    assert_eq!(w.web("DELETE", &nowhere, &w.admin, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        w.web("DELETE", "/api/admin/devices/1", &w.admin, None).await.0,
        StatusCode::BAD_REQUEST,
        "row ids are private"
    );
    // The guest's own list shows it revoked.
    let (_, own) = w.web("GET", "/api/devices", &w.guest, None).await;
    assert_eq!(own[0]["revoked"], true);

    let (status, sinks) = w.web("GET", "/api/admin/sinks", &w.admin, None).await;
    assert_eq!(status, StatusCode::OK);
    let guest = sinks.as_array().unwrap().iter().find(|s| s["user"] == "guest").expect("the guest's account");
    assert_eq!(guest["account_name"], "me");
    assert_eq!(guest["base_url"], "https://api.listenbrainz.org");
    assert!(sinks.as_array().unwrap().iter().all(|s| s.get("sealed").is_none()));
}

#[tokio::test]
async fn admins_sync_the_playlist_files() {
    let w = World::new().await;
    let made = w.web("POST", "/api/playlists", &w.guest, Some(json!({"name": "Mix"}))).await;
    assert_eq!(made.0, StatusCode::CREATED, "{}", made.1);
    let (status, report) = w.web("POST", "/api/admin/playlist-files/sync", &w.admin, None).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["written"].as_u64(), Some(2), "M3U8 and XSPF: {report}");
    assert!(w.root.join("Playlists/guest/Mix.m3u8").exists());
    let (_, again) = w.web("POST", "/api/admin/playlist-files/sync", &w.admin, None).await;
    assert_eq!((again["written"].as_u64(), again["unchanged"].as_u64()), (Some(0), Some(2)));
}

/// Read-only library mode refuses a forced sync with a 409 that says why (the admin's to
/// change, not a server failure), and writes nothing.
#[tokio::test]
async fn a_sync_in_read_only_mode_is_a_conflict_that_names_the_setting() {
    let w = World::new().await;
    let made = w.web("POST", "/api/playlists", &w.guest, Some(json!({"name": "Mix"}))).await;
    assert_eq!(made.0, StatusCode::CREATED, "{}", made.1);
    let (status, page) =
        w.web("PATCH", "/api/admin/settings", &w.admin, Some(json!({"library_read_only": true}))).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let (status, body) = w.web("POST", "/api/admin/playlist-files/sync", &w.admin, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body.to_string().contains("library_read_only"), "the answer names the setting: {body}");
    assert!(!w.root.join("Playlists").exists(), "nothing written");
}

#[tokio::test]
async fn an_admin_imports_a_library_folder_of_playlists_for_a_user() {
    let w = World::new().await;
    let guest = w.store.user_by_name("guest").await.unwrap().unwrap().uid.to_string();
    let nobody = chorus_domain::id::UserUid::from_u128(0x7e57_0007).to_string();
    std::fs::create_dir_all(w.root.join("Sync/Lists")).unwrap();
    std::fs::write(w.root.join("Sync/Lists/Night.m3u8"), "#EXTM3U\n#EXTINF:200,Burial - Archangel\nnowhere.opus\n")
        .unwrap();
    let body = |dir: &str, owner: Option<&str>| Some(json!({"dir": dir, "owner": owner}));
    let (status, report) =
        w.web("POST", "/api/admin/playlists/imports", &w.admin, body("Sync/Lists", Some(&guest))).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(
        (report["files"].as_u64(), report["created"].as_u64(), report["unresolved"].as_u64()),
        (Some(1), Some(1), Some(1))
    );
    let (_, theirs) = w.web("GET", "/api/playlists", &w.guest, None).await;
    assert!(theirs.to_string().contains("Night"), "imported for guest: {theirs}");
    let (_, mine) = w.web("GET", "/api/playlists", &w.admin, None).await;
    assert!(!mine.to_string().contains("Night"), "not for the admin: {mine}");
    // Again: unchanged.
    let (_, again) = w.web("POST", "/api/admin/playlists/imports", &w.admin, body("Sync/Lists/", Some(&guest))).await;
    assert_eq!(again["unchanged"].as_u64(), Some(1));
    // Out of the library, not there, or no such owner.
    for (dir, owner, want) in [
        ("../", None, StatusCode::BAD_REQUEST),
        ("/etc", None, StatusCode::BAD_REQUEST),
        ("Missing", None, StatusCode::NOT_FOUND),
        ("Sync", Some(nobody.as_str()), StatusCode::NOT_FOUND),
    ] {
        assert_eq!(
            w.web("POST", "/api/admin/playlists/imports", &w.admin, body(dir, owner)).await.0,
            want,
            "{dir} {owner:?}"
        );
    }
}

/// Disable (`true`) or enable a user by uuid, as the admin.
async fn disable(w: &World, user: &str, on: bool) -> (StatusCode, Value) {
    w.web("PUT", &format!("/api/admin/users/{user}/disabled"), &w.admin, Some(json!({"disabled": on}))).await
}

/// A password login: its status.
async fn login(w: &World, user: &str, password: &str) -> StatusCode {
    let body = json!({"username": user, "password": password}).to_string();
    let r = Request::builder()
        .method("POST")
        .uri("/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body))
        .unwrap();
    common::call(&w.app, r).await.0
}

/// Deleted: out at once, all kept until the day it says, and back as it was before then.
#[tokio::test]
async fn a_deleted_account_can_be_brought_back() {
    let w = World::new().await;
    let guest = w.store.user_by_name("guest").await.unwrap().unwrap();
    let owner = w.store.user_by_name("owner").await.unwrap().unwrap();
    let pw = "guest's own password";
    w.web("PUT", &format!("/api/admin/users/{}/password", guest.uid), &w.admin, Some(json!({"password": pw}))).await;
    assert_eq!(w.web("POST", "/api/playlists", &w.guest, Some(json!({"name": "Kept"}))).await.0, StatusCode::CREATED);
    let at = |user: chorus_domain::id::UserUid| format!("/api/admin/users/{user}");
    let restore = format!("/api/admin/users/{}/restore", guest.uid);
    let row = async || {
        let (_, users) = w.web("GET", "/api/admin/users", &w.admin, None).await;
        users.as_array().unwrap().iter().find(|u| u["name"] == "guest").unwrap().clone()
    };
    assert_eq!(row().await["erase_at"], json!(null));
    assert_eq!(w.web("POST", &restore, &w.admin, None).await.0, StatusCode::CONFLICT, "not deleted");

    // Only an administrator, not themselves, and somebody there is.
    assert_eq!(w.web("DELETE", &at(owner.uid), &w.guest, None).await.0, StatusCode::FORBIDDEN);
    assert_eq!(w.web("DELETE", &at(owner.uid), &w.admin, None).await.0, StatusCode::BAD_REQUEST);
    let nobody = chorus_domain::id::UserUid::from_u128(0x7e57_0099);
    assert_eq!(w.web("DELETE", &at(nobody), &w.admin, None).await.0, StatusCode::NOT_FOUND);

    let (status, done) = w.web("DELETE", &at(guest.uid), &w.admin, None).await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!((&done["sessions_ended"], &done["devices_revoked"]), (&json!(1), &json!(1)));
    let days = (done["erase_at"].as_i64().unwrap() - guest_now()) / 86_400_000;
    assert!((29..=30).contains(&days), "{done}");
    let now = row().await;
    assert_eq!((&now["disabled"], &now["erase_at"]), (&json!(true), &done["erase_at"]), "{now}");
    assert_eq!(w.web("GET", "/api/me", &w.guest, None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(common::call(&w.app, req("GET", "/api/me", &w.guest_key, None)).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(login(&w, "guest", pw).await, StatusCode::FORBIDDEN);

    assert_eq!(w.web("POST", &restore, &w.admin, None).await.0, StatusCode::NO_CONTENT);
    let back = row().await;
    assert_eq!((&back["disabled"], &back["erase_at"]), (&json!(false), &json!(null)), "{back}");
    assert_eq!(login(&w, "guest", pw).await, StatusCode::NO_CONTENT);
    assert_eq!(w.store.playlists(guest.id).await.unwrap().len(), 1, "the playlist is there");
}

fn guest_now() -> i64 {
    chorus_domain::time::UnixMs::from(std::time::SystemTime::now()).0
}

#[tokio::test]
async fn a_disabled_user_signs_in_nowhere_and_keeps_their_data() {
    let w = World::new().await;
    let guest = w.store.user_by_name("guest").await.unwrap().unwrap();
    let owner = w.store.user_by_name("owner").await.unwrap().unwrap();
    let pw = "guest's own password";
    let set = json!({"password": pw});
    w.web("PUT", &format!("/api/admin/users/{}/password", guest.uid), &w.admin, Some(set)).await;
    let made = w.web("POST", "/api/playlists", &w.guest, Some(json!({"name": "Kept"}))).await;
    assert_eq!(made.0, StatusCode::CREATED, "{}", made.1);
    // A URL signed for the guest's device before (it must die with the device).
    let device = w.store.devices_of(guest.id).await.unwrap().remove(0);

    let (status, done) = disable(&w, &guest.uid.to_string(), true).await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!(done, json!({"disabled": true, "sessions_ended": 1, "devices_revoked": 1}));

    // Every way in is shut: the session, the device key, a password login.
    assert_eq!(w.web("GET", "/api/me", &w.guest, None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(common::call(&w.app, req("GET", "/api/me", &w.guest_key, None)).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(login(&w, "guest", pw).await, StatusCode::FORBIDDEN, "the right password: told it's disabled");
    assert_eq!(login(&w, "guest", "a wrong password").await, StatusCode::UNAUTHORIZED, "a wrong one: told nothing");
    assert!(w.store.device(device.id).await.unwrap().unwrap().revoked);
    let (_, users) = w.web("GET", "/api/admin/users", &w.admin, None).await;
    let row = users.as_array().unwrap().iter().find(|u| u["name"] == "guest").unwrap().clone();
    assert_eq!((&row["disabled"], &row["devices"]), (&json!(true), &json!(0)), "{row}");

    // Not yourself; an unknown user is a 404.
    assert_eq!(disable(&w, &owner.uid.to_string(), true).await.0, StatusCode::BAD_REQUEST);
    let nobody = chorus_domain::id::UserUid::from_u128(0x7e57_0099).to_string();
    assert_eq!(disable(&w, &nobody, true).await.0, StatusCode::NOT_FOUND);

    // Enabled again: the password works, the data is there, the old device stays revoked.
    let (status, back) = disable(&w, &guest.uid.to_string(), false).await;
    assert_eq!((status, &back["disabled"]), (StatusCode::OK, &json!(false)), "{back}");
    assert_eq!(login(&w, "guest", pw).await, StatusCode::NO_CONTENT);
    assert_eq!(common::call(&w.app, req("GET", "/api/me", &w.guest_key, None)).await.0, StatusCode::UNAUTHORIZED);
    assert!(!w.store.user_by_name("guest").await.unwrap().unwrap().disabled);
    let mine = w.store.playlists(guest.id).await.unwrap();
    assert_eq!(mine.len(), 1, "the playlist survived");
}

/// The CDs the server copied, and one of them asked for again [G-483].
#[tokio::test]
async fn an_admin_sees_the_copied_discs_and_has_one_copied_again() {
    let w = World::new().await;
    let disc = chorus_store::NewDisc {
        disc_id: "49HHV7Eb8UKF3aQiNmu1GR8vKTY-".to_owned(),
        title: "Untrue".to_owned(),
        artist: "Burial".to_owned(),
        release_mbid: None,
        link: Some("https://musicbrainz.org/cdtoc/attach".to_owned()),
        tracks: 2,
    };
    let mut tx = w.store.write().await.unwrap();
    let id = tx.disc_begun(&disc).await.unwrap();
    tx.commit().await.unwrap();
    let again = format!("/api/admin/discs/{id}/again");
    assert_eq!(w.web("POST", &again, &w.admin, None).await.0, StatusCode::NOT_FOUND, "it is being copied now");

    let mut tx = w.store.write().await.unwrap();
    tx.disc_ended(id, None).await.unwrap();
    tx.commit().await.unwrap();
    let (status, seen) = w.web("GET", "/api/admin/discs", &w.admin, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!((&seen["drives"], &seen["discs"][0]["title"]), (&json!([]), &json!("Untrue")));
    assert_eq!(seen["discs"][0]["state"], "done");
    assert_eq!(seen["discs"][0]["tell_url"], "https://musicbrainz.org/cdtoc/attach", "MusicBrainz doesn't know it");

    let (status, seen) = w.web("POST", &again, &w.admin, None).await;
    assert_eq!((status, &seen["discs"][0]["state"]), (StatusCode::OK, &json!("waiting")));
    assert_eq!(w.web("POST", "/api/admin/discs/99/again", &w.admin, None).await.0, StatusCode::NOT_FOUND);
}

/// A disc in a computer's own drive [G-485]: its songs can stand in a queue, no list shows them, and the disc keeps
/// them when it is put in again.
#[tokio::test]
async fn a_disc_in_somebodys_own_drive_becomes_songs_only_that_computer_plays() {
    let w = World::new().await;
    let look = async |body: Value| w.web("POST", "/api/discs/look", &w.admin, Some(body)).await;
    let disc =
        json!({"first": 1, "tracks": [{"start": 0, "audio": true}, {"start": 9000, "audio": true}], "end": 20_000});
    let (status, seen) = look(disc.clone()).await;
    assert_eq!(status, StatusCode::OK, "{seen}");
    assert_eq!(seen["songs"].as_array().unwrap().len(), 2);
    let song = &seen["songs"][1];
    assert_eq!((&song["number"], &song["track"]["title"]), (&json!(2), &json!("Track 2")));
    assert_eq!((&song["track"]["duration_ms"], &song["track"]["stream_url"]), (&json!(146_666), &json!(null)));
    assert!(seen["tell_url"].as_str().unwrap().contains("&tracks=2&id="), "MusicBrainz can be told of it");
    assert_eq!(look(disc).await.1["songs"][1]["track"]["id"], song["track"]["id"], "put in again");

    // Another disc nobody knows is another album.
    let other = json!({"first": 1, "tracks": [{"start": 0, "audio": true}], "end": 9000});
    let other = look(other).await.1;
    assert_ne!(other["songs"][0]["track"]["album_id"], song["track"]["album_id"]);

    let albums = w.web("GET", "/api/library/release-groups", &w.admin, None).await.1;
    assert!(!albums.to_string().contains("Audio CD"), "{albums}");
    let none = json!({"first": 1, "tracks": [{"start": 0, "audio": false}], "end": 9000});
    assert_eq!(look(none).await.0, StatusCode::BAD_REQUEST);
}
