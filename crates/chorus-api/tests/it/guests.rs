//! Guest accounts (docs/design/GUESTS.md): closed to them is everything not in [`OPEN`], found by
//! walking the OpenAPI document, so a new operation is closed until somebody lists it here.

use std::collections::BTreeSet;
use std::sync::Arc;

use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_domain::audio::Codec;
use chorus_domain::scope::Scope;
use chorus_domain::user::UserName;
use chorus_services::discover::{Canned, Discover};
use chorus_store::GuestAlbum;
use chorus_store::testutil::{add_file, file, store};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common::{self, req};
use crate::discover;
use crate::scopes::{self, Cred};

/// What a guest may call that others need a right for: their account, their settings and those of
/// their own devices, finding songs, albums and artists at the providers and playing them, their own
/// playlists, loves, queue, history and players, and what changed in those.
const OPEN: [&str; 69] = [
    "DELETE /api/exclusions/recording/00000000-0000-4000-8000-000000000001",
    "DELETE /api/guest/albums",
    "DELETE /api/likes/00000000-0000-4000-8000-000000000001",
    "DELETE /api/listens/00000000-0000-4000-8000-000000000001",
    "DELETE /api/playlist-folders/00000000-0000-4000-8000-000000000001",
    "DELETE /api/playlists/00000000-0000-4000-8000-000000000001",
    "DELETE /api/radio",
    "DELETE /api/taste/artists/00000000-0000-4000-8000-000000000001",
    "GET /api/devices/00000000-0000-4000-8000-000000000001/stream-quality",
    "GET /api/discover/album",
    "GET /api/discover/album/info",
    "GET /api/discover/artist",
    "GET /api/discover/artist/info",
    "GET /api/discover/artist/songs",
    "GET /api/discover/search",
    "GET /api/events",
    "GET /api/exclusions",
    "GET /api/guest/albums",
    "GET /api/library/recordings/00000000-0000-4000-8000-000000000001/lyrics",
    "GET /api/library/tracks/00000000-0000-4000-8000-000000000001",
    "GET /api/library/tracks/00000000-0000-4000-8000-000000000001/look-up",
    "GET /api/library/tracks/00000000-0000-4000-8000-000000000001/skips",
    "GET /api/library/tracks/00000000-0000-4000-8000-000000000001/waveform",
    "GET /api/likes",
    "GET /api/listens",
    "GET /api/listens/now",
    "GET /api/listens/songs",
    "GET /api/me",
    "GET /api/me/settings",
    "GET /api/playlists",
    "GET /api/playlists/00000000-0000-4000-8000-000000000001",
    "GET /api/playlists/00000000-0000-4000-8000-000000000001/history",
    "GET /api/playlists/deleted",
    "GET /api/queue",
    "GET /api/queue/past",
    "GET /api/queue/past/1",
    "GET /api/radio",
    "GET /api/streams",
    "GET /api/sync",
    "GET /api/taste",
    "PATCH /api/me/settings",
    "PATCH /api/playlist-folders/00000000-0000-4000-8000-000000000001",
    "PATCH /api/playlists/00000000-0000-4000-8000-000000000001",
    "POST /api/apps/00000000-0000-4000-8000-000000000001/command",
    "POST /api/apps/00000000-0000-4000-8000-000000000001/hand",
    "POST /api/apps/00000000-0000-4000-8000-000000000001/take",
    "POST /api/batch",
    "POST /api/device/sign-out",
    "POST /api/discover/find",
    "POST /api/discover/materialise",
    "POST /api/guest/albums",
    "POST /api/library/recordings/00000000-0000-4000-8000-000000000001/lyrics/fetch",
    "POST /api/playlist-folders",
    "POST /api/playlists",
    "POST /api/playlists/00000000-0000-4000-8000-000000000001/copy",
    "POST /api/playlists/00000000-0000-4000-8000-000000000001/entries",
    "POST /api/playlists/00000000-0000-4000-8000-000000000001/entries/move",
    "POST /api/playlists/00000000-0000-4000-8000-000000000001/entries/remove",
    "POST /api/playlists/00000000-0000-4000-8000-000000000001/history/00000000-0000-4000-8000-000000000001/undo",
    "POST /api/playlists/deleted/00000000-0000-4000-8000-000000000001/restore",
    "POST /api/plays",
    "POST /api/queue",
    "POST /api/radio",
    "PUT /api/devices/00000000-0000-4000-8000-000000000001/stream-quality",
    "PUT /api/exclusions/recording/00000000-0000-4000-8000-000000000001",
    "PUT /api/likes/00000000-0000-4000-8000-000000000001",
    "PUT /api/radio",
    "PUT /api/taste/artists/00000000-0000-4000-8000-000000000001",
    "PUT /api/taste/genres",
];

#[tokio::test]
async fn a_guest_is_refused_everything_that_was_not_opened() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let friend = tx.create_user(&UserName::parse("friend").unwrap(), false).await.unwrap();
    assert!(tx.set_guest(friend, true).await.unwrap());
    tx.commit().await.unwrap();
    let cookie = scopes::session(&store, friend).await;
    let mut app_key = scopes::key(&store, friend, "phone", Scope::ALL).await;
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));

    let spec = serde_json::to_value(chorus_api::openapi_spec()).unwrap();
    let mut open = BTreeSet::new();
    for op in scopes::operations(&spec).iter().filter(|op| op.scope.is_some()) {
        for cred in [Cred::Cookie(&cookie), Cred::Key(&app_key)] {
            if scopes::call(&app, op, &cred).await.0 != StatusCode::FORBIDDEN {
                open.insert(format!("{} {}", op.method, op.path));
            }
        }
        if op.path == "/api/device/sign-out" {
            app_key = scopes::key(&store, friend, "the next phone", Scope::ALL).await;
        }
    }
    assert_eq!(open, OPEN.iter().map(|o| (*o).to_owned()).collect(), "what answers a guest, and what should");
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

    assert_eq!(call(&theirs, "GET", "/api/library/albums", None).await.0, StatusCode::OK);
    assert_eq!(call(&admin, "PUT", &at("guest"), Some(json!({"guest": true}))).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&theirs, "GET", "/api/library/albums", None).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&theirs, "GET", "/api/me", None).await.1["standing"], "guest");
    assert_eq!(call(&admin, "PUT", &at("curate"), Some(json!({"curator": true}))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(call(&admin, "PUT", &at("admin"), Some(json!({"admin": true}))).await.0, StatusCode::BAD_REQUEST);
    let me = format!("/api/admin/users/{own}/guest");
    assert_eq!(call(&admin, "PUT", &me, Some(json!({"guest": true}))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(call(&admin, "PUT", &at("guest"), Some(json!({"guest": false}))).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&theirs, "GET", "/api/library/albums", None).await.0, StatusCode::OK);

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

#[tokio::test]
async fn two_guests_never_see_each_others_albums() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let mut guests = Vec::new();
    for name in ["ann", "ben"] {
        let guest = tx.create_user(&UserName::parse(name).unwrap(), false).await.unwrap();
        tx.set_guest(guest, true).await.unwrap();
        guests.push(guest);
    }
    let album = |title: &str| GuestAlbum {
        at: "ytmusic:MPREb_1".into(),
        title: title.into(),
        artists: vec!["Burial".into()],
        year: Some(2007),
        picture: None,
    };
    tx.add_guest_album(guests[0], &album("Untrue")).await.unwrap();
    tx.add_guest_album(guests[1], &album("Untrue (Deluxe)")).await.unwrap();
    tx.commit().await.unwrap();
    let (ann, ben) = (common::session(&store, guests[0]).await, common::session(&store, guests[1]).await);
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
    let titles = async |who: &str| {
        let (status, text) = common::call(&app, req("GET", "/api/guest/albums", who, None)).await;
        assert_eq!(status, StatusCode::OK, "{text}");
        let albums = common::json_of(&text);
        albums.as_array().unwrap().iter().map(|a| a["title"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(titles(&ann).await, ["Untrue"]);
    let gone = common::call(&app, req("DELETE", "/api/guest/albums?at=ytmusic:MPREb_1", &ann, None)).await;
    assert_eq!(gone.0, StatusCode::NO_CONTENT);
    assert_eq!(titles(&ann).await, [""; 0]);
    assert_eq!(titles(&ben).await, ["Untrue (Deluxe)"], "each has their own");
}

/// The owner has the song, under the same names: to the guest it is the provider's stream like any
/// other, and the owner's file is never what plays.
#[tokio::test]
async fn a_song_the_owner_has_is_only_a_stream_to_a_guest() {
    let (store, dir) = store().await;
    add_file(&store, &file("Sync/Burial/Untrue/02.opus", "Archangel", 2, Codec::Opus)).await;
    let mut tx = store.write().await.unwrap();
    let owner = tx.create_user(&UserName::parse("owner").unwrap(), true).await.unwrap();
    let friend = tx.create_user(&UserName::parse("friend").unwrap(), false).await.unwrap();
    tx.set_guest(friend, true).await.unwrap();
    let member_id = tx.create_user(&UserName::parse("member").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let member = common::session(&store, member_id).await;
    let (owner, friend) = (common::session(&store, owner).await, common::session(&store, friend).await);

    let (url, bytes) = discover::cdn(dir.path()).await;
    let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    let canned = Canned::ytmusic(&[("4IJI6soiQhI", "Archangel", "Burial", 200)]).playing(url, "webm", Vec::new());
    state.discover = Discover::new(vec![Arc::new(canned)], None);
    let app = router(Arc::new(state));
    let call = async |who: &str, method: &str, uri: &str, body: Option<Value>| {
        let (status, text) = common::call(&app, req(method, uri, who, body.as_ref())).await;
        assert!(status.is_success(), "{method} {uri}: {status} {text}");
        common::json_of(&text)
    };
    let found = call(&friend, "GET", "/api/discover/search?q=archangel", None).await;
    let hit = json!({ "hit": found["hits"][0]["hit"] });
    let theirs = call(&friend, "POST", "/api/discover/materialise", Some(hit.clone())).await;
    let ours = call(&owner, "POST", "/api/discover/materialise", Some(hit.clone())).await;
    assert_eq!(ours["owned_song"], json!(true), "the same song, or this test shows nothing");
    assert_eq!(ours["track"]["id"], theirs["track"]["id"]);

    assert_eq!(theirs["owned_song"], json!(false));
    let track = &theirs["track"];
    for (field, want) in [
        ("title", json!("Archangel")),
        ("streamed", json!("ytmusic")),
        ("artist_id", Value::Null),
        ("number", Value::Null),
        ("bitrate_kbps", Value::Null),
        ("codec_known", json!(false)),
    ] {
        assert_eq!(track[field], want, "{field}");
    }
    let play = async |url: &Value| {
        let r = axum::http::Request::builder().uri(url.as_str().unwrap()).body(axum::body::Body::empty()).unwrap();
        let r = app.clone().oneshot(r).await.unwrap();
        (r.status(), r.into_body().collect().await.unwrap().to_bytes().to_vec())
    };
    assert_eq!(play(&track["stream_url"]).await, (StatusCode::OK, bytes.clone()));

    // What was signed while they were a member opens no more than that once they are a guest.
    let before = call(&member, "POST", "/api/discover/materialise", Some(hit)).await;
    let cover = &before["track"]["cover_url"];
    assert_ne!(play(cover).await.0, StatusCode::UNAUTHORIZED);
    let mut tx = store.write().await.unwrap();
    tx.set_guest(member_id, true).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(play(cover).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(play(&before["track"]["stream_url"]).await, (StatusCode::OK, bytes));
}

/// A guest's lists hold the songs they found, under the names they know, and nothing else.
#[tokio::test]
async fn a_guests_lists_hold_only_what_they_found() {
    let (store, dir) = store().await;
    let theirs_only = add_file(&store, &file("Sync/Burial/Untrue/04.opus", "Ghost Hardware", 4, Codec::Opus)).await;
    let (hidden, hidden_track) =
        (store.uid_of(theirs_only.0).await.unwrap().unwrap(), store.uid_of(theirs_only.1).await.unwrap().unwrap());
    let mut tx = store.write().await.unwrap();
    let owner = tx.create_user(&UserName::parse("owner").unwrap(), true).await.unwrap();
    let friend = tx.create_user(&UserName::parse("friend").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let (owner, guest) = (common::session(&store, owner).await, common::session(&store, friend).await);

    let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    let canned = Canned::ytmusic(&[("4IJI6soiQhI", "Karma Police", "Radiohead", 264)]);
    state.discover = Discover::new(vec![Arc::new(canned)], None);
    let app = router(Arc::new(state));
    let ask = async |who: &str, method: &str, uri: &str, body: Option<Value>| {
        let (status, text) = common::call(&app, req(method, uri, who, body.as_ref())).await;
        (status, if text.is_empty() { Value::Null } else { common::json_of(&text) })
    };
    let ok = async |who: &str, method: &str, uri: &str, body: Option<Value>| {
        let (status, answer) = ask(who, method, uri, body).await;
        assert!(status.is_success(), "{method} {uri}: {status} {answer}");
        answer
    };

    // Shared with them, and with a song of the library of their own, while they were a member.
    let shared = ok(&owner, "POST", "/api/playlists", Some(json!({"name": "Shared"}))).await;
    let members = format!("/api/playlists/{}/members", shared["id"].as_str().unwrap());
    ok(&owner, "PUT", &members, Some(json!({"user": "friend", "role": "editor"}))).await;
    let into = format!("/api/playlists/{}/entries", shared["id"].as_str().unwrap());
    ok(&owner, "POST", &into, Some(json!({"recordings": [hidden]}))).await;
    let mine = ok(&guest, "POST", "/api/playlists", Some(json!({"name": "Mine"}))).await;
    let mine = format!("/api/playlists/{}", mine["id"].as_str().unwrap());
    ok(&guest, "POST", &format!("{mine}/entries"), Some(json!({"recordings": [hidden]}))).await;
    ok(&guest, "PUT", &format!("/api/likes/{hidden}"), Some(json!({"feeling": "love"}))).await;
    let mut tx = store.write().await.unwrap();
    tx.set_guest(friend, true).await.unwrap();
    tx.commit().await.unwrap();

    let lists = ok(&guest, "GET", "/api/playlists", None).await;
    let names: Vec<_> = lists["playlists"].as_array().unwrap().iter().map(|p| p["name"].clone()).collect();
    assert_eq!(names, [json!("Mine")]);
    let shared = format!("/api/playlists/{}", shared["id"].as_str().unwrap());
    assert_eq!(ask(&guest, "GET", &shared, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(ok(&guest, "GET", &mine, None).await["entries"], json!([]), "the library's song is not shown");
    assert_eq!(ok(&guest, "GET", "/api/likes", None).await, json!([]));
    let again = ask(&owner, "PUT", &members, Some(json!({"user": "friend", "role": "viewer"}))).await;
    assert_eq!(again.0, StatusCode::BAD_REQUEST, "{}", again.1);

    // A song they never reached is as one that doesn't exist.
    let add =
        async |id: Value| ask(&guest, "POST", &format!("{mine}/entries"), Some(json!({"recordings": [id]}))).await;
    assert_eq!(add(json!(hidden)).await.0, StatusCode::NOT_FOUND);
    let love = ask(&guest, "PUT", &format!("/api/likes/{hidden}"), Some(json!({"feeling": "love"}))).await;
    assert_eq!(love.0, StatusCode::NOT_FOUND);
    let queue = async |track: Value| {
        let version = ok(&guest, "GET", "/api/queue", None).await["version"].clone();
        let edit = json!({"expect": version, "op": {"op": "replace", "tracks": [track], "start": 0}});
        ask(&guest, "POST", "/api/queue", Some(edit)).await.0
    };
    assert_eq!(queue(json!(hidden_track)).await, StatusCode::UNPROCESSABLE_ENTITY);

    // What they find goes everywhere.
    let found = ok(&guest, "GET", "/api/discover/search?q=karma", None).await;
    let hit = json!({ "hit": found["hits"][0]["hit"] });
    let track = ok(&guest, "POST", "/api/discover/materialise", Some(hit)).await["track"].clone();
    assert_eq!(queue(track["id"].clone()).await, StatusCode::OK);
    assert_eq!(add(track["recording"].clone()).await.0, StatusCode::OK);
    let song = track["recording"].as_str().unwrap();
    ok(&guest, "PUT", &format!("/api/likes/{song}"), Some(json!({"feeling": "love"}))).await;
    let without_urls = |t: &Value| {
        let mut t = t.clone();
        t.as_object_mut().unwrap().remove("stream_url");
        t
    };
    let entries = ok(&guest, "GET", &mine, None).await["entries"].clone();
    assert_eq!(entries.as_array().unwrap().len(), 1);
    assert_eq!(without_urls(&entries[0]["track"]), without_urls(&track));
    assert_eq!(entries[0]["hints"], json!({"title": "Karma Police", "artist": "Radiohead", "duration_ms": 264_000}));
    let likes = ok(&guest, "GET", "/api/likes", None).await;
    assert_eq!((&likes[0]["title"], &likes[0]["recording"]), (&json!("Karma Police"), &track["recording"]));
    assert_eq!(likes.as_array().unwrap().len(), 1);

    // Played, it is in their history; the library's song can't be.
    let play = async |track: &Value, n: u8| {
        let now = chorus_services::scrobble::now().0;
        let event = |seq: u8, at: i64, e: Value| {
            let play = format!("00000000-0000-4000-8000-00000000000{n}");
            json!({"play": play, "track": track, "seq": seq, "at": at, "event": e})
        };
        let events = json!([
            event(0, now - 264_000, json!({"kind": "started", "at": 0})),
            event(1, now, json!({"kind": "ended", "at": 264_000, "reason": "completed"})),
        ]);
        ask(&guest, "POST", "/api/plays", Some(json!({"events": events}))).await
    };
    let (status, why) = play(&json!(hidden_track), 2).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{why}");
    let (status, played) = play(&track["id"], 3).await;
    assert_eq!((status, &played["plays"][0]["listens_total"]), (StatusCode::OK, &json!(1)), "{played}");
    let listens = ok(&guest, "GET", "/api/listens", None).await;
    assert_eq!((&listens[0]["title"], &listens[0]["artist"]), (&json!("Karma Police"), &json!("Radiohead")));
    assert_eq!(listens[0]["recording"], track["recording"]);
    let heard = ok(&guest, "GET", "/api/listens/songs", None).await;
    assert_eq!(without_urls(&heard[0]["track"]), without_urls(&track));

    by_id(&app, &guest, &track, &json!(hidden_track)).await;

    // And none of it stays on the owner's disk.
    chorus_services::playlist_files::sync::sync_configured(&store).await.unwrap();
    let files = dir.path().join("Playlists");
    assert!(files.join("owner/Shared.m3u8").exists(), "the sweep ran");
    assert!(!files.join("friend").exists());
    assert_eq!(store.streams_to_keep().await.unwrap(), Vec::new());
}

/// A song by its id, alone and in a batch: the one they found answers as it did when found, the
/// library's is not there.
async fn by_id(app: &axum::Router, guest: &str, found: &Value, hidden: &Value) {
    let path = |id: &Value| format!("/api/library/tracks/{}", id.as_str().unwrap());
    let (_, text) = common::call(app, req("GET", &path(&found["id"]), guest, None)).await;
    let alone = common::json_of(&text);
    for field in ["id", "recording", "title", "artist", "album", "cover_url", "streamed", "number", "bitrate_kbps"] {
        assert_eq!(alone[field], found[field], "{field}");
    }
    for (id, status) in [(&found["id"], StatusCode::OK), (hidden, StatusCode::NOT_FOUND)] {
        let how = common::call(app, req("GET", &format!("{}/look-up", path(id)), guest, None)).await;
        assert_eq!(how.0, status, "{}", how.1);
    }
    let batch = json!({"get": [path(&found["id"]), path(hidden), "/api/library/artists"]});
    let (_, text) = common::call(app, req("POST", "/api/batch", guest, Some(&batch))).await;
    let mut answers: Vec<Value> = text.lines().map(common::json_of).collect();
    answers.sort_by_key(|a| a["i"].as_u64());
    let statuses: Vec<_> = answers.iter().map(|a| a["status"].as_u64().unwrap()).collect();
    assert_eq!(statuses, [200, 404, 403]);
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
