//! Playlists over the native API: every route, with an owner, an invited friend (viewer, then
//! editor) and a stranger, so each access rule is seen from both sides.

use crate::common;
use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_auth::register_device;
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::id::UserId;
use chorus_domain::playlist::{EntryHints, EntryMatch};
use chorus_store::testutil::{add_file, file, store};
use chorus_store::{NewEntry, Place, Store};
use common::req;
use serde_json::{Value, json};

struct Keys {
    owner: String,
    friend: String,
    stranger: String,
    scrobbler: String,
}

/// A library of three recordings, three users with app keys, and a scrobbler key for the owner.
struct World {
    app: Router,
    store: Store,
    owner: UserId,
    recs: Vec<String>,
    keys: Keys,
    _dir: tempfile::TempDir,
}

impl World {
    async fn new() -> Self {
        let (store, dir) = store().await;
        let mut recs = Vec::new();
        for (i, title) in ["Archangel", "Raver", "Shell of Light"].iter().enumerate() {
            let track = u32::try_from(i).unwrap() + 1;
            let (rec, _) = add_file(&store, &file(&format!("Sync/{i}.opus"), title, track, Codec::Opus)).await;
            recs.push(store.uid_of(rec).await.unwrap().unwrap().to_string());
        }
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let friend = tx.create_user(&chorus_domain::user::UserName::parse("friend").unwrap(), false).await.unwrap();
        let stranger = tx.create_user(&chorus_domain::user::UserName::parse("stranger").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        let key = async |user, name, kind| {
            register_device(&store, user, name, kind).await.unwrap().api_key.expose().to_owned()
        };
        let keys = Keys {
            owner: key(owner, "phone", DeviceKind::ChorusApp).await,
            friend: key(friend, "phone", DeviceKind::ChorusApp).await,
            stranger: key(stranger, "phone", DeviceKind::ChorusApp).await,
            scrobbler: key(owner, "pano", DeviceKind::Scrobbler).await,
        };
        let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
        Self { app, store, owner, recs, keys, _dir: dir }
    }

    async fn call(&self, method: &str, uri: &str, key: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (status, text) = common::call(&self.app, req(method, uri, key, body.as_ref())).await;
        // A malformed query string is rejected by axum before our handler, in plain text.
        (status, if text.is_empty() { Value::Null } else { serde_json::from_str(&text).unwrap_or(Value::String(text)) })
    }

    /// The owner's playlist "Night" with every recording in library order; returns its url.
    async fn night(&self) -> String {
        let (status, made) =
            self.call("POST", "/api/playlists", &self.keys.owner, Some(json!({"name": "Night"}))).await;
        assert_eq!(status, StatusCode::CREATED, "{made}");
        let url = format!("/api/playlists/{}", made["id"].as_str().unwrap());
        let (status, added) = self
            .call("POST", &format!("{url}/entries"), &self.keys.owner, Some(json!({"recordings": self.recs})))
            .await;
        assert_eq!(status, StatusCode::OK, "{added}");
        url
    }

    async fn share(&self, url: &str, role: &str) {
        let (status, body) = self
            .call("PUT", &format!("{url}/members"), &self.keys.owner, Some(json!({"user": "friend", "role": role})))
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
}

fn titles(detail: &Value) -> Vec<String> {
    detail["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["hints"]["title"].as_str().unwrap_or("?").to_owned())
        .collect()
}

#[tokio::test]
async fn playlists_are_made_in_folders_renamed_and_moved() {
    let w = World::new().await;
    let (status, folder) = w.call("POST", "/api/playlist-folders", &w.keys.owner, Some(json!({"name": "Moods"}))).await;
    assert_eq!(status, StatusCode::CREATED, "{folder}");
    let (status, again) = w.call("POST", "/api/playlist-folders", &w.keys.owner, Some(json!({"name": "Moods"}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "a sibling with that name: {again}");

    let body = json!({"name": "Night", "folder": folder["id"]});
    let (status, made) = w.call("POST", "/api/playlists", &w.keys.owner, Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!((&made["owner"], &made["access"], &made["folder"]), (&json!("owner"), &json!("owner"), &folder["id"]));
    let url = format!("/api/playlists/{}", made["id"].as_str().unwrap());
    let (status, renamed) = w.call("PATCH", &url, &w.keys.owner, Some(json!({"name": "Nights"}))).await;
    assert_eq!(
        (status, &renamed["name"], &renamed["folder"]),
        (StatusCode::OK, &json!("Nights"), &folder["id"]),
        "a rename keeps the folder"
    );
    let (_, moved) = w.call("PATCH", &url, &w.keys.owner, Some(json!({"folder": null}))).await;
    assert_eq!(moved["folder"], Value::Null);
}

#[tokio::test]
async fn entries_are_added_inserted_moved_and_read_with_playable_tracks() {
    let w = World::new().await;
    let (_, made) = w.call("POST", "/api/playlists", &w.keys.owner, Some(json!({"name": "Night"}))).await;
    let url = format!("/api/playlists/{}", made["id"].as_str().unwrap());
    let entries = format!("{url}/entries");

    let (status, added) =
        w.call("POST", &entries, &w.keys.owner, Some(json!({"recordings": [w.recs[0], w.recs[1]]}))).await;
    assert_eq!(status, StatusCode::OK, "{added}");
    assert_eq!(added["playlist"]["entries"], json!(2));
    let ids = added["entries"].as_array().unwrap().clone();
    let (status, _) =
        w.call("POST", &entries, &w.keys.owner, Some(json!({"recordings": [w.recs[2]], "before": ids[1]}))).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) =
        w.call("POST", &format!("{entries}/move"), &w.keys.owner, Some(json!({"entry": ids[0], "before": null}))).await;
    assert_eq!(status, StatusCode::OK);

    let (status, detail) = w.call("GET", &url, &w.keys.owner, None).await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(titles(&detail), ["Shell of Light", "Raver", "Archangel"]);
    let first = &detail["entries"][0];
    assert_eq!(
        (&first["resolution"], &first["recording"], &first["added_by"]),
        (&json!("resolved"), &json!(w.recs[2]), &json!("owner"))
    );
    assert!(first["track"]["stream_url"].as_str().unwrap().starts_with("/stream/"), "{first}");
}

#[tokio::test]
async fn strangers_and_narrow_keys_are_kept_out() {
    let w = World::new().await;
    let url = w.night().await;
    let probes =
        [("GET", url.clone(), None), ("POST", format!("{url}/entries"), Some(json!({"recordings": [w.recs[0]]})))];
    for (method, uri, body) in probes {
        assert_eq!(w.call(method, &uri, &w.keys.stranger, body).await.0, StatusCode::NOT_FOUND, "{method} {uri}");
    }
    let invite = Some(json!({"user": "nobody", "role": "viewer"}));
    let (status, _) = w.call("PUT", &format!("{url}/members"), &w.keys.stranger, invite).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "a stranger learns nothing about user names either");
    assert_eq!(w.call("GET", "/api/playlists", &w.keys.scrobbler, None).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn viewers_read_and_editors_change_only_entries() {
    let w = World::new().await;
    let url = w.night().await;
    let members = format!("{url}/members");
    let (status, shared) =
        w.call("PUT", &members, &w.keys.owner, Some(json!({"user": "friend", "role": "viewer"}))).await;
    assert_eq!(
        (status, &shared["changed"], &shared["members"]),
        (StatusCode::OK, &json!(true), &json!([{"user": "friend", "role": "viewer"}]))
    );
    let (status, _) = w.call("PUT", &members, &w.keys.owner, Some(json!({"user": "nobody", "role": "viewer"}))).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "no such user");

    // A viewer reads but can't add.
    let (_, listing) = w.call("GET", "/api/playlists", &w.keys.friend, None).await;
    let seen = &listing["playlists"][0];
    assert_eq!((&seen["access"], &seen["owner"]), (&json!("viewer"), &json!("owner")));
    assert_eq!(listing["folders"], json!([]), "a member doesn't see the owner's folders");
    let add = Some(json!({"recordings": [w.recs[0]]}));
    assert_eq!(w.call("POST", &format!("{url}/entries"), &w.keys.friend, add.clone()).await.0, StatusCode::FORBIDDEN);

    // An editor changes entries, but not the name, the members or the playlist itself.
    w.share(&url, "editor").await;
    let (status, added) = w.call("POST", &format!("{url}/entries"), &w.keys.friend, add).await;
    assert_eq!(status, StatusCode::OK, "{added}");
    let (_, detail) = w.call("GET", &url, &w.keys.friend, None).await;
    assert_eq!(detail["entries"][3]["added_by"], json!("friend"));
    let refused = [
        ("PATCH", url.clone(), Some(json!({"name": "Mine now"}))),
        ("PUT", members.clone(), Some(json!({"user": "stranger", "role": "editor"}))),
        ("DELETE", url.clone(), None),
    ];
    for (method, uri, body) in refused {
        assert_eq!(w.call(method, &uri, &w.keys.friend, body).await.0, StatusCode::FORBIDDEN, "{method} {uri}");
    }
}

#[tokio::test]
async fn entries_are_removed_and_matched_by_hand() {
    let w = World::new().await;
    let url = w.night().await;
    w.share(&url, "editor").await;
    let (_, detail) = w.call("GET", &url, &w.keys.owner, None).await;
    let unknown = "0190f3a4-7b2c-7d3e-8f40-123456789abc";
    let body = Some(json!({"entries": [detail["entries"][1]["id"], unknown]}));
    let (status, after) = w.call("POST", &format!("{url}/entries/remove"), &w.keys.friend, body).await;
    assert_eq!((status, &after["entries"]), (StatusCode::OK, &json!(2)), "an unknown uuid is skipped");

    // An entry an import couldn't match, then matched by the editor.
    let playlist = w.store.playlists(w.owner).await.unwrap()[0].id;
    let hints = EntryHints { title: Some("Shell of Light".into()), ..EntryHints::default() };
    let mut tx = w.store.write().await.unwrap();
    tx.add_playlist_entries(w.owner, playlist, Place::End, &[NewEntry { matched: EntryMatch::Unresolved, hints }])
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let (_, detail) = w.call("GET", &url, &w.keys.owner, None).await;
    let unmatched = &detail["entries"][2];
    assert_eq!((&unmatched["resolution"], &unmatched["track"]), (&json!("unresolved"), &Value::Null));
    assert_eq!(unmatched["song"], json!({"kind": "unknown"}), "never looked up");
    assert_eq!(detail["entries"][0]["song"]["kind"], json!("sure"));
    assert_eq!(detail["entries"][0]["song"]["track"], detail["entries"][0]["track"]);
    assert_eq!(detail["playlist"]["unresolved"], json!(1));
    let body = Some(json!({"entry": unmatched["id"], "recording": w.recs[2]}));
    let (status, after) = w.call("POST", &format!("{url}/entries/match"), &w.keys.friend, body).await;
    assert_eq!((status, &after["unresolved"]), (StatusCode::OK, &json!(0)));
}

#[tokio::test]
async fn folders_are_renamed_kept_acyclic_and_deleted_keeping_or_deleting_their_contents() {
    let w = World::new().await;
    let url = w.night().await;
    w.share(&url, "editor").await;
    let (_, folder) = w.call("POST", "/api/playlist-folders", &w.keys.owner, Some(json!({"name": "Moods"}))).await;
    let (_, sub) = w
        .call("POST", "/api/playlist-folders", &w.keys.owner, Some(json!({"name": "Late", "parent": folder["id"]})))
        .await;
    let furl = format!("/api/playlist-folders/{}", folder["id"].as_str().unwrap());

    let (status, renamed) = w.call("PATCH", &furl, &w.keys.owner, Some(json!({"name": "Mood"}))).await;
    assert_eq!((status, &renamed["name"]), (StatusCode::OK, &json!("Mood")));
    let (status, _) = w.call("PATCH", &furl, &w.keys.owner, Some(json!({"parent": sub["id"]}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "a folder can't go inside itself");
    assert_eq!(w.call("DELETE", &furl, &w.keys.friend, None).await.0, StatusCode::NOT_FOUND, "not the friend's folder");

    w.call("PATCH", &url, &w.keys.owner, Some(json!({"folder": sub["id"]}))).await;
    assert_eq!(w.call("DELETE", &furl, &w.keys.owner, None).await.0, StatusCode::NO_CONTENT);
    let (_, listing) = w.call("GET", "/api/playlists", &w.keys.owner, None).await;
    assert_eq!(listing["folders"], json!([{"id": sub["id"], "parent": null, "name": "Late"}]));
    assert_eq!(listing["playlists"][0]["folder"], sub["id"]);

    // Or with what's inside: the playlist goes too, for its member as well.
    let surl = format!("/api/playlist-folders/{}", sub["id"].as_str().unwrap());
    assert_eq!(
        w.call("DELETE", &format!("{surl}?contents=nuke"), &w.keys.owner, None).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        w.call("DELETE", &format!("{surl}?contents=delete"), &w.keys.owner, None).await.0,
        StatusCode::NO_CONTENT
    );
    let (_, listing) = w.call("GET", "/api/playlists", &w.keys.owner, None).await;
    assert_eq!((&listing["folders"], &listing["playlists"]), (&json!([]), &json!([])));
    assert_eq!(w.call("GET", &url, &w.keys.friend, None).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_deleted_playlist_is_gone_for_its_members_too() {
    let w = World::new().await;
    let url = w.night().await;
    w.share(&url, "viewer").await;
    assert_eq!(w.call("DELETE", &url, &w.keys.owner, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(w.call("GET", &url, &w.keys.friend, None).await.0, StatusCode::NOT_FOUND);

    // Nothing was imported, so nothing is remembered.
    let (status, gone) = w.call("GET", "/api/playlists/deleted-imports", &w.keys.owner, None).await;
    assert_eq!((status, gone), (StatusCode::OK, json!([])));
    let body = Some(json!({"source": "x.m3u8"}));
    let (_, restored) = w.call("POST", "/api/playlists/deleted-imports/restore", &w.keys.owner, body).await;
    assert_eq!(restored, json!({"restored": false}));
}

/// Audit answer 7 (owner, session 009): a chorus-made playlist's entries are read-only over the
/// API (403); "save a copy" gives the caller an editable static one.
#[tokio::test]
async fn a_generated_playlist_is_read_only_and_saved_as_an_editable_copy() {
    let w = World::new().await;
    let mut tx = w.store.write().await.unwrap();
    let radar = tx
        .create_generated_playlist(w.owner, chorus_domain::playlist::Generator::ReleaseRadar, "Release Radar")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let uid = w.store.uid_of(radar).await.unwrap().unwrap();
    let url = format!("/api/playlists/{uid}");
    let add = Some(json!({"recordings": [w.recs[0]]}));
    let (status, body) = w.call("POST", &format!("{url}/entries"), &w.keys.owner, add.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (_, detail) = w.call("GET", &url, &w.keys.owner, None).await;
    assert_eq!(detail["playlist"]["kind"], json!("generated"));

    let (status, copy) = w.call("POST", &format!("{url}/copy"), &w.keys.owner, Some(json!({}))).await;
    assert_eq!(status, StatusCode::CREATED, "{copy}");
    assert_eq!(
        (&copy["name"], &copy["kind"], &copy["access"]),
        (&json!("Release Radar"), &json!("static"), &json!("owner"))
    );
    let copied = format!("/api/playlists/{}", copy["id"].as_str().unwrap());
    assert_eq!(w.call("POST", &format!("{copied}/entries"), &w.keys.owner, add).await.0, StatusCode::OK);
    // Someone who can't see it gets a 404, as for one that doesn't exist.
    let (status, _) = w.call("POST", &format!("{url}/copy"), &w.keys.stranger, Some(json!({"name": "x"}))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// A playlist's history: an editor's add, removal, move and hand match each show, newest first;
/// each undoes (removed entries come back in their places with their ids), an undo can be undone
/// (redo), and an undo is refused once done or when the entries changed since. Viewers read the
/// history but can't undo; strangers don't see it.
#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn playlist_edits_show_in_its_history_and_undo() {
    let w = World::new().await;
    let url = w.night().await;
    w.share(&url, "editor").await;
    let (_, detail) = w.call("GET", &url, &w.keys.owner, None).await;
    let ids: Vec<Value> = detail["entries"].as_array().unwrap().iter().map(|e| e["id"].clone()).collect();
    let history = async |key: &str| {
        let (status, h) = w.call("GET", &format!("{url}/history"), key, None).await;
        assert_eq!(status, StatusCode::OK, "{h}");
        h["items"].as_array().unwrap().clone()
    };
    let undo = async |key: &str, edit: &Value| {
        w.call("POST", &format!("{url}/history/{}/undo", edit["id"].as_str().unwrap()), key, None).await
    };
    let order = async || titles(&w.call("GET", &url, &w.keys.owner, None).await.1);

    let h = history(&w.keys.owner).await;
    assert_eq!(h[0]["song"], "Archangel", "the first of the three");
    let middle = order().await[1].clone();
    assert_eq!((h.len(), &h[0]["op"], &h[0]["entries"], &h[0]["by"]), (1, &json!("added"), &json!(3), &json!("owner")));

    // The editor removes the middle entry; undo brings it back in its place, with its id.
    let (status, _) =
        w.call("POST", &format!("{url}/entries/remove"), &w.keys.friend, Some(json!({"entries": [ids[1]]}))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(order().await, ["Archangel", "Shell of Light"]);
    let removal = history(&w.keys.owner).await[0].clone();
    assert_eq!(removal["song"], middle, "what is gone from the list has its name still");
    assert_eq!((&removal["op"], &removal["by"]), (&json!("removed"), &json!("friend")));
    let (status, v) = undo(&w.keys.owner, &removal).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(order().await, ["Archangel", "Raver", "Shell of Light"]);
    let (_, d) = w.call("GET", &url, &w.keys.owner, None).await;
    assert_eq!(d["entries"][1]["id"], ids[1], "the same entry, not a copy");
    let (status, _) = undo(&w.keys.owner, &removal).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "already undone");

    // The undo is itself an edit: undoing it removes the entry again (redo).
    let h = history(&w.keys.owner).await;
    assert_eq!((&h[0]["op"], &h[0]["undoes"]), (&json!("added"), &removal["id"]));
    assert_eq!(h[1]["undone_by"], h[0]["id"]);
    let (status, _) = undo(&w.keys.friend, &h[0]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(order().await, ["Archangel", "Shell of Light"]);

    // A move undoes back to its place; refused once the entry moved again.
    let mv = format!("{url}/entries/move");
    w.call("POST", &mv, &w.keys.owner, Some(json!({"entry": ids[2], "before": ids[0]}))).await;
    assert_eq!(order().await, ["Shell of Light", "Archangel"]);
    let first_move = history(&w.keys.owner).await[0].clone();
    assert_eq!(first_move["op"], "moved");
    w.call("POST", &mv, &w.keys.owner, Some(json!({"entry": ids[2]}))).await;
    let (status, v) = undo(&w.keys.owner, &first_move).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "moved again since: {v}");
    let second_move = history(&w.keys.owner).await[0].clone();
    assert!(second_move["song"].is_string(), "{second_move}");
    assert_eq!(undo(&w.keys.owner, &second_move).await.0, StatusCode::OK);
    assert_eq!(order().await, ["Shell of Light", "Archangel"]);

    // An add undoes by removing exactly what it added.
    w.call("POST", &format!("{url}/entries"), &w.keys.friend, Some(json!({"recordings": [w.recs[1]]}))).await;
    let add = history(&w.keys.owner).await[0].clone();
    assert_eq!((&add["op"], &add["entries"]), (&json!("added"), &json!(1)));
    assert_eq!(undo(&w.keys.owner, &add).await.0, StatusCode::OK);
    assert_eq!(order().await, ["Shell of Light", "Archangel"]);

    // Its names and members are told to who asks for them, and only the owner takes those back.
    let all = async || w.call("GET", &format!("{url}/history?all=true"), &w.keys.owner, None).await.1["items"].clone();
    let named = async |name: &str| w.call("PATCH", &url, &w.keys.owner, Some(json!({"name": name}))).await.0;
    let entries_only = history(&w.keys.owner).await.len();
    assert_eq!((named("Late").await, named("Late").await), (StatusCode::OK, StatusCode::OK));
    let renamed = all().await[0].clone();
    assert_eq!(
        (&renamed["op"], &renamed["after"], &renamed["entries"]),
        (&json!("renamed"), &json!("Late"), &json!(0))
    );
    assert_eq!(all().await[1]["op"], "removed", "the same name again is no edit");
    assert_eq!(history(&w.keys.owner).await.len(), entries_only, "an older app hears of entries only");
    assert_eq!(undo(&w.keys.friend, &renamed).await.0, StatusCode::FORBIDDEN);
    let (status, v) = undo(&w.keys.owner, &renamed).await;
    assert_eq!((status, &v["name"]), (StatusCode::OK, &renamed["before"]), "{v}");
    named("Later").await;
    let again = all().await[1].clone();
    assert_eq!(undo(&w.keys.owner, &again).await.0, StatusCode::BAD_REQUEST, "it has another name since");

    // Viewers read, can't undo; strangers see nothing; the library journal never lists these.
    w.share(&url, "viewer").await;
    let role = all().await[0].clone();
    let said = (&role["op"], &role["member"], &role["before"], &role["after"]);
    assert_eq!(said, (&json!("member"), &json!("friend"), &json!("editor"), &json!("viewer")));
    let h = history(&w.keys.friend).await;
    assert!(h.len() >= 7, "{h:?}");
    assert_eq!(undo(&w.keys.friend, &h[0]).await.0, StatusCode::FORBIDDEN);
    assert_eq!(w.call("GET", &format!("{url}/history"), &w.keys.stranger, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(undo(&w.keys.stranger, &h[0]).await.0, StatusCode::NOT_FOUND);
    let (_, journal) = w.call("GET", "/api/history?kind=playlist", &w.keys.owner, None).await;
    assert_eq!(journal["items"].as_array().map_or(0, Vec::len), 0, "{journal}");
}

/// Owner decision, session 012: the owner hands a playlist over and stays on as an editor;
/// nobody else may, and only the owner learns whether a user name exists.
/// Each person's own (owner, 2026-12-26): a viewer may, a stranger learns nothing, and nobody else sees it.
#[tokio::test]
async fn whoever_sees_a_playlist_may_pin_it_for_themselves() {
    let w = World::new().await;
    let url = w.night().await;
    w.share(&url, "viewer").await;
    let pin = |on: bool| Some(json!({"pinned": on}));
    assert_eq!(w.call("PATCH", &url, &w.keys.stranger, pin(true)).await.0, StatusCode::NOT_FOUND);
    let (status, theirs) = w.call("PATCH", &url, &w.keys.friend, pin(true)).await;
    assert_eq!((status, &theirs["pinned"]), (StatusCode::OK, &json!(true)), "{theirs}");
    let named = Some(json!({"pinned": false, "name": "Mine"}));
    assert_eq!(w.call("PATCH", &url, &w.keys.friend, named).await.0, StatusCode::FORBIDDEN);
    let pinned = async |key: &str| w.call("GET", &url, key, None).await.1["playlist"]["pinned"].clone();
    assert_eq!(pinned(&w.keys.owner).await, json!(false), "the owner's list is as it was");
    assert_eq!(pinned(&w.keys.friend).await, json!(true), "a refused change changes nothing");
    let (_, theirs) = w.call("PATCH", &url, &w.keys.friend, pin(false)).await;
    assert_eq!(theirs["pinned"], json!(false));
}

#[tokio::test]
async fn the_owner_hands_a_playlist_over_and_stays_an_editor() {
    let w = World::new().await;
    let url = w.night().await;
    w.share(&url, "viewer").await;
    let owner_url = format!("{url}/owner");
    let to = |name: &str| Some(json!({"user": name}));

    let (status, _) = w.call("PUT", &owner_url, &w.keys.stranger, to("nobody")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "a stranger learns nothing");
    let (status, _) = w.call("PUT", &owner_url, &w.keys.friend, to("friend")).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "a member can't take it");
    let (status, _) = w.call("PUT", &owner_url, &w.keys.owner, to("nobody")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "no such user");
    let (status, _) = w.call("PUT", &owner_url, &w.keys.owner, to("owner")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "to themselves");

    let (status, mine) = w.call("PUT", &owner_url, &w.keys.owner, to("friend")).await;
    assert_eq!(
        (status, &mine["owner"], &mine["access"]),
        (StatusCode::OK, &json!("friend"), &json!("editor")),
        "{mine}"
    );
    let (_, detail) = w.call("GET", &url, &w.keys.friend, None).await;
    assert_eq!(detail["playlist"]["access"], json!("owner"), "{detail}");
    assert_eq!(detail["members"], json!([{"user": "owner", "role": "editor"}]));
    // The old owner edits entries but no longer manages it.
    let add = Some(json!({"recordings": [w.recs[0]]}));
    assert_eq!(w.call("POST", &format!("{url}/entries"), &w.keys.owner, add).await.0, StatusCode::OK);
    assert_eq!(w.call("DELETE", &url, &w.keys.owner, None).await.0, StatusCode::FORBIDDEN);
}

/// Owner decision 2026-12-11: an admin may hand ANY user's playlist over, with a browser session
/// (admin power is browser-only); the previous owner stays on as an editor. With a device key
/// the same admin is just a user.
#[tokio::test]
async fn an_admin_hands_any_playlist_over() {
    let w = World::new().await;
    let url = w.night().await;
    let owner_url = format!("{url}/owner");
    let to = |name: &str| Some(json!({"user": name}));
    // "owner" (an admin) gives Night to friend; now it is friend's.
    assert_eq!(w.call("PUT", &owner_url, &w.keys.owner, to("friend")).await.0, StatusCode::OK);

    // The admin's device key holds no admin power: as an editor, they may not move it.
    let (status, _) = w.call("PUT", &owner_url, &w.keys.owner, to("stranger")).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // Their browser session does: friend's playlist goes to stranger, friend stays an editor.
    let admin = common::session(&w.store, w.owner).await;
    let (status, out) = w.call("PUT", &owner_url, &admin, to("stranger")).await;
    assert_eq!((status, &out["owner"]), (StatusCode::OK, &json!("stranger")), "{out}");
    let (_, detail) = w.call("GET", &url, &w.keys.stranger, None).await;
    assert_eq!(detail["playlist"]["access"], json!("owner"), "{detail}");
    let members = detail["members"].as_array().unwrap();
    assert!(members.contains(&json!({"user": "friend", "role": "editor"})), "{detail}");
    // To its current owner: refused.
    assert_eq!(w.call("PUT", &owner_url, &admin, to("stranger")).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_song_says_which_playlists_have_it_to_who_may_see_them() {
    let w = World::new().await;
    let url = w.night().await;
    w.call("POST", "/api/playlists", &w.keys.owner, Some(json!({"name": "Empty"}))).await;
    let night = json!([url.rsplit('/').next().unwrap()]);
    let of = format!("/api/library/recordings/{}/playlists", w.recs[0]);
    assert_eq!(w.call("GET", &of, &w.keys.owner, None).await, (StatusCode::OK, night.clone()));
    assert_eq!(w.call("GET", &of, &w.keys.friend, None).await.1, json!([]), "not shared yet");
    w.share(&url, "viewer").await;
    assert_eq!(w.call("GET", &of, &w.keys.friend, None).await.1, night);
}

#[tokio::test]
async fn like_all_loves_every_song_once_and_keeps_earlier_feelings() {
    let w = World::new().await;
    let url = w.night().await;
    // A feeling set before is kept, not overwritten.
    let (status, _) =
        w.call("PUT", &format!("/api/likes/{}", w.recs[1]), &w.keys.owner, Some(json!({"feeling": "hate"}))).await;
    assert_eq!(status, StatusCode::OK);
    let like_all = format!("{url}/like-all");
    let (status, done) = w.call("POST", &like_all, &w.keys.owner, Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!(done, json!({"liked": 2, "kept": 1, "skipped": 0}));
    let (_, likes) = w.call("GET", "/api/likes", &w.keys.owner, None).await;
    let feelings: std::collections::BTreeMap<String, String> = likes
        .as_array()
        .unwrap()
        .iter()
        .map(|l| (l["recording"].as_str().unwrap().to_owned(), l["feeling"].as_str().unwrap().to_owned()))
        .collect();
    assert_eq!(feelings[&w.recs[0]], "love");
    assert_eq!(feelings[&w.recs[1]], "hate");
    assert_eq!(feelings[&w.recs[2]], "love");
    // Again: nothing new.
    let (_, again) = w.call("POST", &like_all, &w.keys.owner, Some(json!({}))).await;
    assert_eq!(again, json!({"liked": 0, "kept": 3, "skipped": 0}));
    // A stranger can't see the playlist, so can't like through it.
    assert_eq!(w.call("POST", &like_all, &w.keys.stranger, Some(json!({}))).await.0, StatusCode::NOT_FOUND);
}

/// A song whose last copy left the library is still loved by what the playlist calls it; it used to stop
/// the whole playlist.
#[tokio::test]
async fn like_all_goes_on_past_a_song_the_library_lost() {
    let w = World::new().await;
    let url = w.night().await;
    let dir = w.store.library_dirs().await.unwrap()[0].id;
    let mut tx = w.store.write().await.unwrap();
    tx.remove_library_dir(dir, true).await.unwrap();
    tx.commit().await.unwrap();
    let (status, done) = w.call("POST", &format!("{url}/like-all"), &w.keys.owner, Some(json!({}))).await;
    assert_eq!((status, done), (StatusCode::OK, json!({"liked": 3, "kept": 0, "skipped": 0})));
    let (_, likes) = w.call("GET", "/api/likes", &w.keys.owner, None).await;
    let songs: Vec<&Value> = likes.as_array().unwrap().iter().map(|l| &l["recording"]).collect();
    assert!(w.recs.iter().all(|r| songs.contains(&&json!(r))), "{likes}");
}

/// SQLite counts a text up to its first NUL: such a name passed as one and failed in the database.
#[tokio::test]
async fn a_name_of_nothing_visible_is_refused() {
    let w = World::new().await;
    for path in ["/api/playlists", "/api/playlist-folders"] {
        let (status, why) = w.call("POST", path, &w.keys.owner, Some(json!({"name": "\u{0}"}))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {why}");
    }
}

/// A playlist line no stream is sure of plays its best guess, kept for every later view with the
/// rows it was chosen from (owner, 2026-12-14: the best guess with a "?"); a sure one plays the stream;
/// one nobody has says so. A person's match makes the guess sure.
#[tokio::test]
async fn an_unsure_playlist_song_keeps_its_best_guess_until_a_person_matches_it() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    let playlist = tx.create_playlist(owner, None, "Night").await.unwrap();
    let line = |title: &str, secs: Option<u64>| NewEntry {
        matched: EntryMatch::Unresolved,
        hints: EntryHints {
            title: Some(title.into()),
            artist: Some("Burial".into()),
            duration_ms: secs.map(|s| s * 1000),
            ..EntryHints::default()
        },
    };
    let lines = [line("Archangel", None), line("Raver", Some(310)), line("Nobody Has This", Some(100))];
    tx.add_playlist_entries(owner, playlist, Place::End, &lines).await.unwrap();
    tx.commit().await.unwrap();
    let key = register_device(&store, owner, "phone", DeviceKind::ChorusApp).await.unwrap().api_key.expose().to_owned();
    let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    // Two of one name and unlike lengths: which one is meant can't be told without a length.
    let songs = [
        ("4IJI6soiQhI", "Archangel", "Burial", 200),
        ("5IJI6soiQhI", "Archangel", "Burial", 290),
        ("tIOBLlehkpA", "Raver", "Burial", 310),
    ];
    state.discover = chorus_services::discover::Discover::new(
        vec![Arc::new(chorus_services::discover::Canned::ytmusic(&songs))],
        None,
    );
    let state = Arc::new(state);
    let app = router(state.clone());

    let now = chorus_domain::time::UnixMs(1_800_000_000_000);
    let with = chorus_services::playlists::Finder { discover: &state.discover, key: &state.key, art: &state.art, now };
    let done = chorus_services::Services::new(&store)
        .playlists()
        .look_up_entries(with, common::never_again(), 10, std::time::Duration::ZERO)
        .await
        .unwrap();
    assert_eq!((done.tried, done.found), (3, 1), "{done:?}");

    let (_, list) = common::call(&app, req("GET", "/api/playlists", &key, None)).await;
    let url = format!(
        "/api/playlists/{}",
        serde_json::from_str::<Value>(&list).unwrap()["playlists"][0]["id"].as_str().unwrap()
    );
    let read =
        async || serde_json::from_str::<Value>(&common::call(&app, req("GET", &url, &key, None)).await.1).unwrap();
    let detail = read().await;
    let song = |i: usize| detail["entries"][i]["song"].clone();
    let guess = song(0);
    assert_eq!((&guess["kind"], &guess["track"]["title"]), (&json!("guess"), &json!("Archangel")), "{guess}");
    assert_eq!(guess["track"]["streamed"], json!("ytmusic"));
    assert!(guess["others"][0]["hit"].is_string(), "the rows to choose from, signed: {guess}");
    assert_eq!(detail["entries"][0]["track"], Value::Null, "older clients still see it unmatched");
    assert_eq!((&song(1)["kind"], &song(1)["track"]["title"]), (&json!("sure"), &json!("Raver")));
    assert_eq!(song(2), json!({"kind": "unknown", "lookup": "no_result"}));
    let again = chorus_services::Services::new(&store)
        .playlists()
        .look_up_entries(with, common::never_again(), 10, std::time::Duration::ZERO)
        .await
        .unwrap();
    assert_eq!(again.tried, 0, "every answer was remembered, the guess too");

    let body = json!({"entry": detail["entries"][0]["id"], "recording": guess["track"]["recording"]});
    let (status, _) = common::call(&app, req("POST", &format!("{url}/entries/match"), &key, Some(&body))).await;
    assert_eq!(status, StatusCode::OK);
    let detail = read().await;
    assert_eq!(detail["entries"][0]["song"]["kind"], json!("sure"), "a person's answer wins");
}

/// A list that chorus makes: nobody edits it, and a song of it that is found plays from then on.
#[tokio::test]
async fn a_song_found_for_a_list_that_chorus_fills_is_kept() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    let weekly =
        tx.create_generated_playlist(owner, chorus_domain::playlist::Generator::ReleaseRadar, "Weekly").await.unwrap();
    let hints = EntryHints {
        title: Some("Raver".into()),
        artist: Some("Burial".into()),
        duration_ms: Some(310_000),
        ..EntryHints::default()
    };
    tx.refresh_generated_playlist(weekly, &[NewEntry { matched: EntryMatch::Unresolved, hints }]).await.unwrap();
    tx.commit().await.unwrap();
    let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    let canned = chorus_services::discover::Canned::ytmusic(&[("tIOBLlehkpA", "Raver", "Burial", 310)]);
    state.discover = chorus_services::discover::Discover::new(vec![Arc::new(canned)], None);

    let now = chorus_domain::time::UnixMs(1_800_000_000_000);
    let with = chorus_services::playlists::Finder { discover: &state.discover, key: &state.key, art: &state.art, now };
    let playlists = chorus_services::Services::new(&store).playlists();
    let pass = async || playlists.look_up_entries(with, common::never_again(), 10, std::time::Duration::ZERO).await;
    let done = pass().await.unwrap();
    assert_eq!((done.tried, done.found), (1, 1), "{done:?}");
    assert!(store.playlist_entries(owner, weekly).await.unwrap()[0].matched.recording().is_some());
    assert_eq!(pass().await.unwrap().tried, 0, "it isn't asked for again");
}

#[tokio::test]
async fn rules_fill_a_smart_playlist_and_nobody_edits_it_by_hand() {
    let w = World::new().await;
    let me = &w.keys.owner;
    let named = |text: &str| json!({"rules": [{"about": "title", "how": "contains", "text": text}], "order": "title"});
    let (status, seen) = w.call("POST", "/api/playlists/preview", me, Some(named("a"))).await;
    assert_eq!((status, &seen["songs"], &seen["first"][0]["title"]), (StatusCode::OK, &json!(2), &json!("Archangel")));

    let (status, made) = w.call("POST", "/api/playlists", me, Some(json!({"name": "A", "rules": named("a")}))).await;
    assert_eq!((status, &made["kind"], &made["entries"]), (StatusCode::CREATED, &json!("smart"), &json!(2)), "{made}");
    let url = format!("/api/playlists/{}", made["id"].as_str().unwrap());
    let (_, got) = w.call("GET", &url, me, None).await;
    assert_eq!(got["rules"]["rules"][0]["text"], "a", "{got}");
    assert_eq!(got["entries"][1]["track"]["title"], "Raver");

    // Its songs are its rules' business.
    let add = json!({"recordings": [w.recs[2]]});
    let (status, _) = w.call("POST", &format!("{url}/entries"), me, Some(add)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, now) = w.call("PATCH", &url, me, Some(json!({"name": "Light", "rules": named("light")}))).await;
    assert_eq!((status, &now["name"], &now["entries"]), (StatusCode::OK, &json!("Light"), &json!(1)), "{now}");
    let (status, _) = w.call("PATCH", &url, me, Some(json!({"rules": {"rules": []}}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Its editor may not change the rules; a copy is an ordinary list.
    w.share(&url, "editor").await;
    let (status, _) = w.call("PATCH", &url, &w.keys.friend, Some(json!({"rules": named("a")}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, copy) = w.call("POST", &format!("{url}/copy"), &w.keys.friend, Some(json!({}))).await;
    assert_eq!((status, &copy["kind"], &copy["entries"]), (StatusCode::CREATED, &json!("static"), &json!(1)), "{copy}");
    let night = w.night().await;
    let (status, _) = w.call("PATCH", &night, me, Some(json!({"rules": named("a")}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
