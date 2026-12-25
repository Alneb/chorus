//! Guest accounts (docs/design/GUESTS.md): a guest is anybody else with an empty library and no folder. What they may
//! call is what a member may who adds nothing to the library, found by walking the OpenAPI document. That they are
//! told of nothing the library has is in `own_library.rs`.

use std::collections::BTreeSet;
use std::sync::Arc;

use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_domain::audio::Codec;
use chorus_domain::scope::Scope;
use chorus_domain::user::UserName;
use chorus_services::discover::{Canned, Discover};
use chorus_store::testutil::{add_file, file, store};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common::{self, req};
use crate::discover;
use crate::scopes::{self, Cred};

/// An operation written tomorrow is a guest's the same day. What brings files to the server is not: it is refused to
/// them as to a member who may not curate.
#[tokio::test]
async fn a_guest_may_do_what_a_member_may() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let guest = tx.create_user(&UserName::parse("guest").unwrap(), false).await.unwrap();
    assert!(tx.set_guest(guest, true).await.unwrap());
    let member = tx.create_user(&UserName::parse("member").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
    let spec = serde_json::to_value(chorus_api::openapi_spec()).unwrap();
    let mut refused = [BTreeSet::new(), BTreeSet::new()];
    for (who, refused) in [guest, member].into_iter().zip(&mut refused) {
        let cookie = scopes::session(&store, who).await;
        for op in scopes::operations(&spec).iter().filter(|op| op.scope.is_some()) {
            let key = scopes::key(&store, who, &format!("phone for {} {}", op.method, op.path), Scope::ALL).await;
            for (by, cred) in [("cookie", Cred::Cookie(&cookie)), ("key", Cred::Key(&key))] {
                if scopes::call(&app, op, &cred).await.0 == StatusCode::FORBIDDEN {
                    refused.insert(format!("{by} {} {}", op.method, op.path));
                }
            }
        }
    }
    let [guests, members] = refused;
    assert_eq!(guests, members, "what a guest is refused, and what a member is");
    for files in ["POST /api/downloads", "POST /api/uploads"] {
        assert!(guests.contains(&format!("cookie {files}")), "{files} would bring files to the server: {guests:?}");
    }
}

#[tokio::test]
async fn a_member_becomes_a_guest_and_back_and_never_with_rights_over_the_library() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let owner = tx.create_user(&UserName::parse("owner").unwrap(), true).await.unwrap();
    let friend = tx.create_user(&UserName::parse("friend").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let (admin, theirs) = (common::session(&store, owner).await, common::session(&store, friend).await);
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
    let call = async |key: &str, method: &str, uri: &str, body: Option<Value>| {
        let (status, text) = common::call(&app, req(method, uri, key, body.as_ref())).await;
        (status, serde_json::from_str::<Value>(&text).unwrap_or_default())
    };
    let uid = store.user_by_id(friend).await.unwrap().unwrap().uid;
    let own = store.user_by_id(owner).await.unwrap().unwrap().uid;
    let at = |right: &str| format!("/api/admin/users/{uid}/{right}");

    assert_eq!(call(&theirs, "GET", "/api/me", None).await.1["standing"], "member");
    assert_eq!(call(&admin, "PUT", &at("guest"), Some(json!({"guest": true}))).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&theirs, "GET", "/api/me", None).await.1["standing"], "guest");
    assert_eq!(call(&admin, "PUT", &at("curate"), Some(json!({"curator": true}))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(call(&admin, "PUT", &at("admin"), Some(json!({"admin": true}))).await.0, StatusCode::BAD_REQUEST);
    let me = format!("/api/admin/users/{own}/guest");
    assert_eq!(call(&admin, "PUT", &me, Some(json!({"guest": true}))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(call(&admin, "PUT", &at("guest"), Some(json!({"guest": false}))).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&theirs, "GET", "/api/me", None).await.1["standing"], "member");

    let new = |name: &str, admin: bool| Some(json!({"name": name, "guest": true, "admin": admin}));
    let (status, made) = call(&admin, "POST", "/api/admin/users", new("visitor", false)).await;
    assert_eq!((status, &made["guest"]), (StatusCode::CREATED, &json!(true)));
    let (_, all) = call(&admin, "GET", "/api/admin/users", None).await;
    let names = |u: &Value| (u["name"].as_str().unwrap().to_owned(), u["guest"].as_bool().unwrap());
    let all: Vec<_> = all.as_array().unwrap().iter().map(names).collect();
    assert!(all.contains(&("visitor".to_owned(), true)), "{all:?}");
    assert_eq!(call(&admin, "POST", "/api/admin/users", new("both", true)).await.0, StatusCode::BAD_REQUEST);
    let (_, all) = call(&admin, "GET", "/api/admin/users", None).await;
    assert!(!all.to_string().contains("both"), "refused, so nobody was made: {all}");
}

/// The owner has the song, under the same names: a guest plays it, loves it, lists it and finds it again like anybody,
/// and it is the stream they found.
#[tokio::test]
async fn a_song_the_owner_has_is_a_stream_to_a_guest() {
    let (store, dir) = store().await;
    add_file(&store, &file("Sync/Burial/Untrue/02.opus", "Archangel", 2, Codec::Opus)).await;
    let mut tx = store.write().await.unwrap();
    let owner = tx.create_user(&UserName::parse("owner").unwrap(), true).await.unwrap();
    let friend = tx.create_user(&UserName::parse("friend").unwrap(), false).await.unwrap();
    tx.set_guest(friend, true).await.unwrap();
    tx.commit().await.unwrap();
    let (owner, friend) = (common::session(&store, owner).await, common::session(&store, friend).await);

    let (url, bytes) = discover::cdn(dir.path()).await;
    let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    let canned = Canned::ytmusic(&[("4IJI6soiQhI", "Archangel", "Burial", 200)]).playing(url, "webm", Vec::new());
    state.discover = Discover::new(vec![Arc::new(canned)], None);
    let app = router(Arc::new(state));
    let call = async |who: &str, method: &str, uri: &str, body: Option<Value>| {
        let (status, text) = common::call(&app, req(method, uri, who, body.as_ref())).await;
        assert!(status.is_success(), "{method} {uri}: {status} {text}");
        if text.is_empty() { Value::Null } else { common::json_of(&text) }
    };
    let found = call(&friend, "GET", "/api/discover/search?q=archangel", None).await;
    let hit = json!({ "hit": found["hits"][0]["hit"] });
    let theirs = call(&friend, "POST", "/api/discover/materialise", Some(hit.clone())).await;
    let ours = call(&owner, "POST", "/api/discover/materialise", Some(hit)).await;
    assert_eq!(ours["owned_song"], json!(true), "the same song, or this test shows nothing");
    assert_eq!(ours["track"]["id"], theirs["track"]["id"]);
    let track = &theirs["track"];
    assert_eq!((&theirs["owned_song"], &track["streamed"]), (&json!(false), &json!("ytmusic")));
    let r = axum::http::Request::builder().uri(track["stream_url"].as_str().unwrap());
    let r = app.clone().oneshot(r.body(axum::body::Body::empty()).unwrap()).await.unwrap();
    assert_eq!((r.status(), r.into_body().collect().await.unwrap().to_bytes().to_vec()), (StatusCode::OK, bytes));

    let song = track["recording"].as_str().unwrap();
    call(&friend, "PUT", &format!("/api/likes/{song}"), Some(json!({"feeling": "love"}))).await;
    let list = call(&friend, "POST", "/api/playlists", Some(json!({"name": "Mine"}))).await;
    let list = format!("/api/playlists/{}", list["id"].as_str().unwrap());
    call(&friend, "POST", &format!("{list}/entries"), Some(json!({"recordings": [song]}))).await;
    let shown = [
        call(&friend, "GET", "/api/likes", None).await[0]["song"]["track"].clone(),
        call(&friend, "GET", &list, None).await["entries"][0]["track"].clone(),
        call(&friend, "GET", &format!("/api/library/tracks/{}", track["id"].as_str().unwrap()), None).await,
    ];
    for t in &shown {
        assert_eq!((&t["title"], &t["streamed"]), (&json!("Archangel"), &json!("ytmusic")), "{t}");
    }
    let copies = call(&friend, "GET", &format!("/api/library/recordings/{song}/copies"), None).await;
    let kinds: Vec<_> = copies["copies"].as_array().unwrap().iter().map(|c| (&c["kind"], &c["path"])).collect();
    assert!(kinds.iter().all(|(kind, path)| **kind != json!("local") && path.is_null()), "{copies}");
    // Nor is a playlist of theirs a file on the owner's disk.
    chorus_services::playlist_files::sync::sync_configured(&store).await.unwrap();
    assert!(!dir.path().join("Playlists/friend").exists());
}

/// A playlist is shared with a guest as with anybody.
#[tokio::test]
async fn a_playlist_is_shared_with_a_guest() {
    let (store, dir) = store().await;
    let song = add_file(&store, &file("Sync/Burial/Untrue/04.opus", "Ghost Hardware", 4, Codec::Opus)).await.0;
    let song = store.uid_of(song).await.unwrap().unwrap();
    let mut tx = store.write().await.unwrap();
    let owner = tx.create_user(&UserName::parse("owner").unwrap(), true).await.unwrap();
    let friend = tx.create_user(&UserName::parse("friend").unwrap(), false).await.unwrap();
    tx.set_guest(friend, true).await.unwrap();
    tx.commit().await.unwrap();
    let (owner, friend) = (common::session(&store, owner).await, common::session(&store, friend).await);
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
    let call = async |who: &str, method: &str, uri: &str, body: Option<Value>| {
        let (status, text) = common::call(&app, req(method, uri, who, body.as_ref())).await;
        assert!(status.is_success(), "{method} {uri}: {status} {text}");
        if text.is_empty() { Value::Null } else { common::json_of(&text) }
    };
    let list = call(&owner, "POST", "/api/playlists", Some(json!({"name": "Shared"}))).await;
    let list = format!("/api/playlists/{}", list["id"].as_str().unwrap());
    call(&owner, "POST", &format!("{list}/entries"), Some(json!({"recordings": [song]}))).await;
    call(&owner, "PUT", &format!("{list}/members"), Some(json!({"user": "friend", "role": "editor"}))).await;
    let shown = call(&friend, "GET", &list, None).await;
    assert_eq!(
        (&shown["playlist"]["name"], shown["entries"].as_array().unwrap().len()),
        (&json!("Shared"), 1),
        "{shown}"
    );
}

/// What asks for a browser's session and no right is open to a guest: all of it is about the person's
/// own sign-in and devices. A new one is looked at before it joins this list.
#[test]
fn what_needs_only_a_session_is_ones_own_account() {
    let spec = serde_json::to_value(chorus_api::openapi_spec()).unwrap();
    let ops: BTreeSet<_> = scopes::operations(&spec)
        .iter()
        .filter(|op| op.scope.is_none())
        .map(|op| format!("{} {}", op.method, op.path.replace("00000000-0000-4000-8000-000000000001", "{id}")))
        .collect();
    let own = [
        "DELETE /api/devices/{id}",
        "GET /api/devices",
        "GET /api/devices/{id}/password",
        "POST /api/auth/device/approve",
        "POST /api/auth/device/deny",
        "POST /api/auth/device/pending",
        "POST /api/devices",
        "POST /api/devices/{id}/admin",
        "POST /api/me/logout",
        "PUT /api/me/password",
    ];
    assert_eq!(ops, own.iter().map(|o| (*o).to_owned()).collect());
}
