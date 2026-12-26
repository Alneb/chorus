//! Manual edits over the native API (docs/design/MANUAL-EDITS.md): every edit lands, survives a
//! rescan (the lock), shows in the journal and undoes; bad values and missing rights are refused.

use crate::common;
use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_auth::register_device;
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::id::Mbid;
use chorus_store::testutil::{add_file, artist, file, store};
use chorus_store::{NewLocalFile, Store};
use common::req;
use serde_json::{Value, json};

/// Untrue's tracks as the scan reads them (tagged with the album's MusicBrainz group, so a
/// reissue joins it).
fn untrue(n: u32, title: &str) -> NewLocalFile {
    let mut f = file(&format!("Sync/Burial/Untrue/0{n}.opus"), title, n, Codec::Opus);
    f.tags.edition.group_mbid = Some(Mbid::parse("6f0d7d8f-1111-4222-8333-944455566677").unwrap());
    f
}

struct World {
    app: Router,
    store: Store,
    admin: String,
    friend: String,
    /// Files a test added beside Untrue (rescans read them too).
    extra: std::sync::Mutex<Vec<NewLocalFile>>,
    dir: tempfile::TempDir,
}

impl World {
    async fn new() -> Self {
        let (store, dir) = store().await;
        for (n, title) in [(1, "Archangel"), (2, "Near Dark")] {
            add_file(&store, &untrue(n, title)).await;
        }
        let mut tx = store.write().await.unwrap();
        let admin = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let friend = tx.create_user(&chorus_domain::user::UserName::parse("friend").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        let admin_key = common::session(&store, admin).await;
        let friend_key =
            register_device(&store, friend, "phone", DeviceKind::ChorusApp).await.unwrap().api_key.expose().to_owned();
        let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
        Self { app, store, admin: admin_key, friend: friend_key, extra: std::sync::Mutex::default(), dir }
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
        let scan = self.store.begin_scan(chorus_store::testutil::DIR).await.unwrap();
        let mut tx = self.store.write().await.unwrap();
        for (n, title) in [(1, "Archangel"), (2, "Near Dark")] {
            tx.upsert_local_file(&untrue(n, title), scan).await.unwrap();
        }
        let extra = self.extra.lock().unwrap().clone();
        for f in &extra {
            tx.upsert_local_file(f, scan).await.unwrap();
        }
        tx.mark_missing(scan).await.unwrap();
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();
    }

    /// Add a file to the library, as a scan finding it would.
    async fn add(&self, f: NewLocalFile) {
        self.extra.lock().unwrap().push(f);
        self.rescan().await;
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
    // The service it came from too, and `null` takes it back.
    let path = format!("/api/library/copies/{copy}");
    let list = w.ok("PATCH", &path, Some(json!({"service": "qobuz"}))).await;
    assert_eq!(list["copies"][0]["service"], "qobuz");
    w.rescan().await;
    let list = w.ok("GET", &format!("/api/library/recordings/{rec}/copies"), None).await;
    assert_eq!(list["copies"][0]["service"], "qobuz");
    let list = w.ok("PATCH", &path, Some(json!({"service": null}))).await;
    assert_eq!(list["copies"][0]["service"], Value::Null);

    // Clients hear about it: the edits are in the change log.
    let page = w.ok("GET", "/api/sync?since=0&limit=5000", None).await;
    let entities: Vec<&str> = page["changes"].as_array().unwrap().iter().filter_map(|c| c["entity"].as_str()).collect();
    for e in ["artist", "release", "recording", "assets"] {
        assert!(entities.contains(&e), "{e} missing from {entities:?}");
    }
}

/// Two editions of one album and a second album: pin, keep through a rescan, refuse a foreign
/// edition, undo, unpin.
#[tokio::test]
async fn the_default_edition_pins_and_unpins() {
    let w = World::new().await;
    let mut deluxe = untrue(1, "Archangel");
    deluxe.path = chorus_domain::path::LibPath::existing("Sync/Burial/Untrue Deluxe/01.opus").unwrap();
    // A deluxe reissue: another edition of the same group (the MusicBrainz group joins them).
    deluxe.tags.album = "Untrue (Deluxe)".into();
    w.add(deluxe).await;
    let mut other = file("Sync/Burial/Kindred/01.opus", "Kindred", 1, Codec::Opus);
    other.tags.album = "Kindred".into();
    w.add(other).await;

    let groups = w.ok("GET", "/api/library/release-groups", None).await;
    let id_of = |title: &str| {
        let g = groups["items"].as_array().unwrap().iter().find(|g| g["title"] == title).unwrap();
        g["id"].as_str().unwrap().to_owned()
    };
    let (untrue, kindred) = (id_of("Untrue"), id_of("Kindred"));
    let gp = w.ok("GET", &format!("/api/library/release-groups/{untrue}"), None).await;
    assert_eq!(gp["editions"].as_array().unwrap().len(), 2, "{gp}");
    let pick = gp["default"]["rule_pick"].as_str().unwrap().to_owned();
    let other_ed = gp["editions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap())
        .find(|e| *e != pick)
        .unwrap()
        .to_owned();

    let gp = w
        .ok("PATCH", &format!("/api/library/release-groups/{untrue}"), Some(json!({"default_edition": other_ed})))
        .await;
    assert_eq!(
        (gp["default"]["edition"].as_str(), gp["default"]["reason"].as_str()),
        (Some(other_ed.as_str()), Some("pinned"))
    );
    w.rescan().await;
    let gp = w.ok("GET", &format!("/api/library/release-groups/{untrue}"), None).await;
    assert_eq!(gp["default"]["edition"].as_str(), Some(other_ed.as_str()), "a rescan keeps the pin");

    let kp = w.ok("GET", &format!("/api/library/release-groups/{kindred}"), None).await;
    let foreign = kp["default"]["rule_pick"].as_str().unwrap();
    let (status, v) = w
        .call("PATCH", &format!("/api/library/release-groups/{untrue}"), Some(json!({"default_edition": foreign})))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "another album's edition: {v}");

    let pin = w.last_event("set_override").await;
    w.undo(&pin).await;
    let gp = w.ok("GET", &format!("/api/library/release-groups/{untrue}"), None).await;
    assert_eq!(gp["default"]["edition"].as_str(), Some(pick.as_str()), "undo: the rule picks again");
    assert_ne!(gp["default"]["reason"], "pinned");

    w.ok("PATCH", &format!("/api/library/release-groups/{untrue}"), Some(json!({"default_edition": other_ed}))).await;
    let gp =
        w.ok("PATCH", &format!("/api/library/release-groups/{untrue}"), Some(json!({"default_edition": null}))).await;
    assert_eq!(gp["default"]["edition"].as_str(), Some(pick.as_str()), "unpinned: the rule picks again");
}

/// A misspelt artist merged into the right one by hand: its songs follow, its old id leads to
/// the survivor, the journal names both, a rescan keeps them one, and undo splits them again.
#[tokio::test]
async fn artists_merge_by_hand_and_split_again() {
    let w = World::new().await;
    let mut typo = file("Sync/Bvrial/Kindred/01.opus", "Kindred", 1, Codec::Opus);
    typo.tags.album = "Kindred".into();
    (typo.tags.artists, typo.tags.album_artists) = (vec![artist("Bvrial")], vec![artist("Bvrial")]);
    w.add(typo).await;
    let artists = w.ok("GET", "/api/library/artists?limit=10", None).await;
    let id_of = |name: &str| {
        let a = artists["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["name"] == name)
            .unwrap_or_else(|| panic!("{name}: {artists}"));
        a["id"].as_str().unwrap().to_owned()
    };
    let (burial, misspelt) = (id_of("Burial"), id_of("Bvrial"));

    let body = json!({"from": {"kind": "artist", "id": misspelt}, "into": {"kind": "artist", "id": burial}});
    let (status, event) = w.call("POST", "/api/merges", Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{event}");
    assert_eq!(
        (event["from"]["id"].as_str(), event["into"]["id"].as_str()),
        (Some(misspelt.as_str()), Some(burial.as_str())),
        "{event}"
    );
    let (status, _) = w.call("GET", &format!("/api/library/artists/{misspelt}/profile"), None).await;
    assert_eq!(status, StatusCode::PERMANENT_REDIRECT, "the old id leads to the survivor");
    let prof = w.ok("GET", &format!("/api/library/artists/{burial}/profile"), None).await;
    let names: Vec<&str> = prof["aliases"].as_array().unwrap().iter().filter_map(|a| a["text"].as_str()).collect();
    assert!(names.contains(&"Bvrial"), "the misspelling stays a name of the survivor: {names:?}");
    w.rescan().await;
    let artists = w.ok("GET", "/api/library/artists?limit=10", None).await;
    assert_eq!(artists["items"].as_array().unwrap().len(), 1, "a rescan finds the survivor by the old name: {artists}");

    w.undo(&event).await;
    w.ok("GET", &format!("/api/library/artists/{misspelt}/profile"), None).await;
}

/// A track filed under the wrong album moved by hand: it lands at the end of the disc, a
/// rescan keeps it there, a new disc is made and cleaned up, and undo puts everything back.
#[tokio::test]
async fn a_track_moves_to_another_edition_and_back() {
    let w = World::new().await;
    let mut kindred = file("Sync/Burial/Kindred/01.opus", "Kindred", 1, Codec::Opus);
    kindred.tags.album = "Kindred".into();
    w.add(kindred).await;
    let groups = w.ok("GET", "/api/library/release-groups", None).await;
    let edition_of = async |title: &str| {
        let g = groups["items"].as_array().unwrap().iter().find(|g| g["title"] == title).unwrap();
        let gp = w.ok("GET", &format!("/api/library/release-groups/{}", g["id"].as_str().unwrap()), None).await;
        gp["default"]["rule_pick"].as_str().unwrap().to_owned()
    };
    let (untrue, kindred) = (edition_of("Untrue").await, edition_of("Kindred").await);
    let titles = async |edition: &str| -> Vec<(u64, String)> {
        let ep = w.ok("GET", &format!("/api/library/releases/{edition}"), None).await;
        ep["media"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|m| {
                let disc = m["position"].as_u64().unwrap();
                m["tracks"].as_array().unwrap().iter().map(move |t| (disc, t["title"].as_str().unwrap().to_owned()))
            })
            .collect()
    };
    let ep = w.ok("GET", &format!("/api/library/releases/{untrue}"), None).await;
    let near_dark = ep["media"][0]["tracks"].as_array().unwrap().iter().find(|t| t["title"] == "Near Dark").unwrap();
    let track = near_dark["id"].as_str().unwrap().to_owned();
    let mv = format!("/api/library/tracks/{track}/move");

    let page = w.ok("POST", &mv, Some(json!({"release": kindred}))).await;
    let moved =
        page["media"][0]["tracks"].as_array().unwrap().iter().find(|t| t["title"] == "Near Dark").unwrap().clone();
    assert_eq!((moved["position"].as_u64(), moved["id"].as_str()), (Some(2), Some(track.as_str())), "{page}");
    assert_eq!(titles(&untrue).await, [(1, "Archangel".to_owned())]);
    w.rescan().await;
    assert_eq!(
        titles(&kindred).await,
        [(1, "Kindred".to_owned()), (1, "Near Dark".to_owned())],
        "a rescan keeps the move"
    );
    assert_eq!(titles(&untrue).await, [(1, "Archangel".to_owned())]);

    // To a disc the edition doesn't have yet: made, then gone again with the undo.
    w.ok("POST", &mv, Some(json!({"release": kindred, "disc": 2, "position": 1}))).await;
    assert_eq!(titles(&kindred).await, [(1, "Kindred".to_owned()), (2, "Near Dark".to_owned())]);
    let second = w.last_event("set_override").await;
    w.undo(&second).await;
    assert_eq!(
        titles(&kindred).await,
        [(1, "Kindred".to_owned()), (1, "Near Dark".to_owned())],
        "back on disc 1, disc 2 gone"
    );

    for (bad, want) in [
        (json!({"release": kindred, "disc": 0}), StatusCode::BAD_REQUEST),
        (json!({"release": uuid::Uuid::now_v7()}), StatusCode::NOT_FOUND),
    ] {
        let (status, v) = w.call("POST", &mv, Some(bad.clone())).await;
        assert_eq!(status, want, "{bad}: {v}");
    }
    let (status, _) = w.call_as(&w.friend, "POST", &mv, Some(json!({"release": untrue}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let first = w.ok("GET", "/api/history?kind=set_override&limit=5", None).await;
    let first = first["items"].as_array().unwrap().iter().find(|e| e["undoable"] == true).unwrap().clone();
    w.undo(&first).await;
    assert_eq!(titles(&untrue).await, [(1, "Archangel".to_owned()), (1, "Near Dark".to_owned())], "undo: home again");
    w.rescan().await;
    assert_eq!(titles(&untrue).await, [(1, "Archangel".to_owned()), (1, "Near Dark".to_owned())], "and the tags agree");
    assert_eq!(titles(&kindred).await, [(1, "Kindred".to_owned())]);
}

/// Credit rules: a duo printed as one name split into its two artists (one already known), kept
/// through a rescan and undone; a band name the scan cut at " / " joined back into one.
#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn credit_rules_split_and_join_printed_credits() {
    let w = World::new().await;
    let by = |path: &str, title: &str, album: &str, who: Vec<chorus_store::TagArtist>| {
        let mut f = file(path, title, 1, Codec::Opus);
        f.tags.album = album.into();
        (f.tags.artists, f.tags.album_artists) = (who.clone(), who);
        f
    };
    w.add(by("Sync/Duo/Moth/01.opus", "Moth", "Moth", vec![artist("Burial & Four Tet")])).await;
    let names = async || -> Vec<String> {
        let page = w.ok("GET", "/api/library/artists?limit=50", None).await;
        let mut n: Vec<String> =
            page["items"].as_array().unwrap().iter().map(|a| a["name"].as_str().unwrap().to_owned()).collect();
        n.sort();
        n
    };
    let credit_of = async |title: &str| -> Vec<(String, String)> {
        let groups = w.ok("GET", "/api/library/release-groups", None).await;
        let g = groups["items"].as_array().unwrap().iter().find(|g| g["title"] == title).unwrap().clone();
        let gp = w.ok("GET", &format!("/api/library/release-groups/{}", g["id"].as_str().unwrap()), None).await;
        let ep =
            w.ok("GET", &format!("/api/library/releases/{}", gp["default"]["rule_pick"].as_str().unwrap()), None).await;
        let rec = ep["media"][0]["tracks"][0]["recording"].as_str().unwrap().to_owned();
        let rp = w.ok("GET", &format!("/api/library/recordings/{rec}"), None).await;
        rp["credit"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (p["credited_as"].as_str().unwrap().to_owned(), p["join"].as_str().unwrap().to_owned()))
            .collect()
    };
    assert_eq!(names().await, ["Burial", "Burial & Four Tet"]);

    let rule = json!({"text": "Burial & Four Tet", "parts": [{"name": "Burial", "join": " & "}, {"name": "Four Tet"}]});
    let out = w.ok("PUT", "/api/library/credit-rules", Some(rule)).await;
    assert!(out["credits_changed"].as_u64().unwrap() >= 1, "{out}");
    let split = [("Burial".to_owned(), " & ".to_owned()), ("Four Tet".to_owned(), String::new())];
    assert_eq!(credit_of("Moth").await, split);
    assert_eq!(names().await, ["Burial", "Four Tet"], "the duo's one-name artist is hidden, Four Tet is new");
    w.rescan().await;
    assert_eq!(credit_of("Moth").await, split, "a rescan reads the tags through the rule");
    assert_eq!(names().await, ["Burial", "Four Tet"]);
    let rules = w.ok("GET", "/api/library/credit-rules", None).await;
    assert_eq!(rules.as_array().unwrap().len(), 1, "{rules}");

    for bad in [
        json!({"text": "Burial & Four Tet", "parts": [{"name": "Burial", "join": " and "}, {"name": "Four Tet"}]}),
        json!({"text": "Burial & Four Tet", "parts": []}),
        json!({"text": "Burial", "parts": [{"name": "Burial", "join": " "}]}),
    ] {
        let (status, v) = w.call("PUT", "/api/library/credit-rules", Some(bad.clone())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {v}");
    }
    let (status, _) = w.call_as(&w.friend, "GET", "/api/library/credit-rules", None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let event = json!({"id": out["event"]});
    w.undo(&event).await;
    assert_eq!(credit_of("Moth").await, [("Burial & Four Tet".to_owned(), String::new())], "undo: one name again");
    assert_eq!(names().await, ["Burial", "Burial & Four Tet"], "the artist the rule made is gone");
    w.rescan().await;
    assert_eq!(credit_of("Moth").await, [("Burial & Four Tet".to_owned(), String::new())], "and the rule with it");

    // A join: " / " always splits in the scan; this band's name has one.
    let band = vec![chorus_store::TagArtist { join: " / ".into(), ..artist("Bob") }, artist("Alice")];
    w.add(by("Sync/Band/Ep/01.opus", "Song", "Ep", band)).await;
    assert_eq!(credit_of("Ep").await, [("Bob".to_owned(), " / ".to_owned()), ("Alice".to_owned(), String::new())]);
    let rule = json!({"text": "Bob / Alice", "parts": [{"name": "Bob / Alice"}]});
    w.ok("PUT", "/api/library/credit-rules", Some(rule)).await;
    assert_eq!(credit_of("Ep").await, [("Bob / Alice".to_owned(), String::new())]);
    w.rescan().await;
    assert_eq!(credit_of("Ep").await, [("Bob / Alice".to_owned(), String::new())]);
    assert!(names().await.contains(&"Bob / Alice".to_owned()));
}

/// The group page of the album titled `title`, by its uuid.
async fn group_id(w: &World, title: &str) -> String {
    let groups = w.ok("GET", "/api/library/release-groups?limit=50", None).await;
    let g = groups["items"].as_array().unwrap().iter().find(|g| g["title"] == title);
    g.unwrap_or_else(|| panic!("{title}: {groups}"))["id"].as_str().unwrap().to_owned()
}

/// The (track, recording) uuids of the edition's tracks, by title.
async fn tracks_of(w: &World, edition: &str) -> Vec<(String, String, String)> {
    let ep = w.ok("GET", &format!("/api/library/releases/{edition}"), None).await;
    ep["media"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|m| m["tracks"].as_array().unwrap().clone())
        .map(|t| {
            (
                t["title"].as_str().unwrap().to_owned(),
                t["id"].as_str().unwrap().to_owned(),
                t["recording"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

async fn default_edition(w: &World, group: &str) -> String {
    let gp = w.ok("GET", &format!("/api/library/release-groups/{group}"), None).await;
    gp["default"]["rule_pick"].as_str().unwrap().to_owned()
}

/// Two different songs that share an ISRC by mistake are joined into one recording by the scan;
/// splitting one track off makes it its own, a rescan and the identify rules keep them apart,
/// the journal shows it, and undo joins them again (refused while the new one is liked).
#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn a_recording_that_is_two_songs_splits() {
    let w = World::new().await;
    let isrc = chorus_domain::id::Isrc::parse("GBAAA0700001").unwrap();
    for (dir, title) in [("Kindred", "Kindred"), ("Rival Dealer", "Rival Dealer")] {
        let mut f = file(&format!("Sync/Burial/{dir}/01.opus"), title, 1, Codec::Opus);
        f.tags.album = dir.into();
        f.tags.isrcs = vec![isrc.clone()];
        w.extra.lock().unwrap().push(f);
    }
    w.rescan().await;
    let kindred = default_edition(&w, &group_id(&w, "Kindred").await).await;
    let rival = default_edition(&w, &group_id(&w, "Rival Dealer").await).await;
    let (k, r) = (tracks_of(&w, &kindred).await, tracks_of(&w, &rival).await);
    assert_eq!(k[0].2, r[0].2, "the shared ISRC joined the two songs");
    let joined = k[0].2.clone();

    let split = format!("/api/library/recordings/{joined}/split");
    let (status, page) = w.call("POST", &split, Some(json!({"tracks": [r[0].1]}))).await;
    assert_eq!(status, StatusCode::CREATED, "{page}");
    assert_eq!(page["title"], "Rival Dealer", "named as its track prints it: {page}");
    let new = page["id"].as_str().unwrap().to_owned();
    assert_ne!(new, joined);
    assert_eq!(page["appearances"].as_array().unwrap().len(), 1, "{page}");
    w.rescan().await;
    assert_eq!(tracks_of(&w, &rival).await[0].2, new, "a rescan keeps the file on the new recording");
    assert_eq!(tracks_of(&w, &kindred).await[0].2, joined);
    let mut tx = w.store.write().await.unwrap();
    tx.identify().await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(tracks_of(&w, &rival).await[0].2, new, "the identify rules don't merge them back");

    let event = w.last_event("separate").await;
    assert_eq!(event["kind"], "separate", "{event}");
    for (bad, want) in [
        (json!({"tracks": []}), StatusCode::BAD_REQUEST),
        (json!({"tracks": [k[0].1]}), StatusCode::BAD_REQUEST), // the last track stays
        (json!({"tracks": [uuid::Uuid::now_v7()]}), StatusCode::NOT_FOUND),
    ] {
        let (status, v) = w.call("POST", &format!("/api/library/recordings/{joined}/split"), Some(bad.clone())).await;
        assert_eq!(status, want, "{bad}: {v}");
    }
    let (status, _) = w.call_as(&w.friend, "POST", &split, Some(json!({"tracks": [k[0].1]}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Liked since: the undo would delete the like with the recording, so it's refused.
    w.ok("PUT", &format!("/api/likes/{new}"), Some(json!({"feeling": "love"}))).await;
    let id = event["id"].as_str().unwrap();
    let (status, v) = w.call("POST", &format!("/api/history/{id}/undo"), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    let (status, _) = w.call("DELETE", &format!("/api/likes/{new}"), None).await;
    assert!(status.is_success());
    w.undo(&event).await;
    assert_eq!(tracks_of(&w, &rival).await[0].2, joined, "undo: one recording again");
    w.rescan().await;
    assert_eq!(tracks_of(&w, &rival).await[0].2, joined, "and the lock is gone");
}

/// An edition that is really two: tracks split off into a new edition of the same album, kept
/// through a rescan, undone.
#[tokio::test]
async fn an_edition_splits_and_joins_again() {
    let w = World::new().await;
    let group = group_id(&w, "Untrue").await;
    let untrue = default_edition(&w, &group).await;
    let t = tracks_of(&w, &untrue).await;
    let near_dark = t.iter().find(|x| x.0 == "Near Dark").unwrap().1.clone();
    let (status, page) =
        w.call("POST", &format!("/api/library/releases/{untrue}/split"), Some(json!({"tracks": [near_dark]}))).await;
    assert_eq!(status, StatusCode::CREATED, "{page}");
    let new = page["edition"]["id"].as_str().unwrap().to_owned();
    assert_eq!(page["edition"]["group"].as_str(), Some(group.as_str()), "same album: {page}");
    let editions = |gp: &Value| gp["editions"].as_array().unwrap().len();
    assert_eq!(editions(&w.ok("GET", &format!("/api/library/release-groups/{group}"), None).await), 2);
    w.rescan().await;
    let names = |v: Vec<(String, String, String)>| v.into_iter().map(|x| x.0).collect::<Vec<_>>();
    assert_eq!(names(tracks_of(&w, &new).await), ["Near Dark"], "a rescan keeps the split");
    assert_eq!(names(tracks_of(&w, &untrue).await), ["Archangel"]);
    w.undo(&w.last_event("separate").await).await;
    assert_eq!(names(tracks_of(&w, &untrue).await), ["Archangel", "Near Dark"]);
    assert_eq!(editions(&w.ok("GET", &format!("/api/library/release-groups/{group}"), None).await), 1);
    let (status, _) = w.call("GET", &format!("/api/library/releases/{new}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "the split-off edition is gone");
}

/// A file that plays another song than the one it shares its track with becomes that song, under the name the
/// person gives it: both are on the album, the likes stay, and undo joins them again.
#[tokio::test]
async fn copies_that_share_a_track_split() {
    let w = World::new().await;
    w.add(file("Sync/Burial/Untrue/01.flac", "Archangel", 1, Codec::Flac)).await;
    let untrue = default_edition(&w, &group_id(&w, "Untrue").await).await;
    let song = tracks_of(&w, &untrue).await.into_iter().find(|t| t.0 == "Archangel").unwrap().2;
    let copies = async |song: &str| {
        let list = w.ok("GET", &format!("/api/library/recordings/{song}/copies"), None).await;
        list["copies"].as_array().unwrap().clone()
    };
    let all = copies(&song).await;
    assert_eq!(all.len(), 2, "one song, two files: {all:?}");
    let flac = all.iter().find(|c| c["codec"] == "flac").unwrap()["id"].as_str().unwrap().to_owned();
    w.ok("PUT", &format!("/api/likes/{song}"), Some(json!({"feeling": "love"}))).await;

    let split = format!("/api/library/recordings/{song}/copies/split");
    let body = json!({"copies": [flac], "title": "Etched Headplate"});
    let (status, _) = w.call_as(&w.friend, "POST", &split, Some(body.clone())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    for (bad, want) in [
        (json!({"copies": [], "title": "x"}), StatusCode::BAD_REQUEST),
        (json!({"copies": [flac], "title": " "}), StatusCode::BAD_REQUEST),
        (json!({"copies": [flac]}), StatusCode::UNPROCESSABLE_ENTITY),
        (json!({"copies": [uuid::Uuid::now_v7()], "title": "x"}), StatusCode::NOT_FOUND),
    ] {
        let (status, v) = w.call("POST", &split, Some(bad.clone())).await;
        assert_eq!(status, want, "{bad}: {v}");
    }
    let (status, page) = w.call("POST", &split, Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{page}");
    assert_eq!(page["title"], "Etched Headplate");
    let new = page["id"].as_str().unwrap().to_owned();
    assert_eq!((copies(&song).await.len(), copies(&new).await.len()), (1, 1));
    let titles = async || {
        let mut t: Vec<String> = tracks_of(&w, &untrue).await.into_iter().map(|t| t.0).collect();
        t.sort();
        t
    };
    assert_eq!(titles().await, ["Archangel", "Etched Headplate", "Near Dark"]);
    w.rescan().await;
    assert_eq!(copies(&new).await.len(), 1, "a rescan keeps the file there");
    let likes = w.ok("GET", "/api/likes", None).await;
    assert!(likes.to_string().contains(&song) && !likes.to_string().contains(&new), "{likes}");

    w.undo(&w.last_event("separate").await).await;
    assert_eq!(copies(&song).await.len(), 2);
    assert_eq!(titles().await, ["Archangel", "Near Dark"]);
}

/// An album that wrongly groups two editions (a shared group MBID): one splits off into its own
/// album, a rescan keeps it apart, undo regroups them.
#[tokio::test]
async fn an_album_splits_off_an_edition() {
    let w = World::new().await;
    let mut other = file("Sync/Burial/Untrue Remixes/01.opus", "Archangel", 1, Codec::Opus);
    other.tags.edition.group_mbid = untrue(1, "Archangel").tags.edition.group_mbid;
    other.tags.album = "Untrue Remixes".into();
    w.add(other).await;
    let group = group_id(&w, "Untrue").await;
    let gp = w.ok("GET", &format!("/api/library/release-groups/{group}"), None).await;
    let eds = gp["editions"].as_array().unwrap();
    assert_eq!(eds.len(), 2, "the shared MBID grouped them: {gp}");
    let remixes = eds.iter().find(|e| e["title"] == "Untrue Remixes").unwrap()["id"].as_str().unwrap().to_owned();
    let (status, page) = w
        .call("POST", &format!("/api/library/release-groups/{group}/split"), Some(json!({"editions": [remixes]})))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{page}");
    let new = page["group"]["id"].as_str().unwrap().to_owned();
    assert_ne!(new, group);
    w.rescan().await;
    let count = async |g: &str| {
        w.ok("GET", &format!("/api/library/release-groups/{g}"), None).await["editions"].as_array().unwrap().len()
    };
    assert_eq!((count(&group).await, count(&new).await), (1, 1), "a rescan keeps them apart");
    w.undo(&w.last_event("separate").await).await;
    assert_eq!(count(&group).await, 2, "undo: one album again");
}

/// Two bands of one name: an album goes to an artist of its own, a rescan keeps it there, undo makes
/// them one again.
#[tokio::test]
async fn an_artist_that_is_two_splits() {
    let w = World::new().await;
    let mut other = file("Sync/Burial/Swamp/01.opus", "Fen", 1, Codec::Opus);
    other.tags.album = "Swamp".into();
    w.add(other).await;
    let (untrue, swamp) = (group_id(&w, "Untrue").await, group_id(&w, "Swamp").await);
    let by = async |group: &str| {
        let page = w.ok("GET", &format!("/api/library/release-groups/{group}"), None).await;
        page["group"]["credit"][0]["artist"].as_str().unwrap().to_owned()
    };
    let burial = by(&untrue).await;
    assert_eq!(by(&swamp).await, burial);
    let split = format!("/api/library/artists/{burial}/split");
    for bad in [json!({"albums": [], "disambiguation": "metal band"}), json!({"albums": [swamp], "disambiguation": ""})]
    {
        let (status, v) = w.call("POST", &split, Some(bad.clone())).await;
        assert!(status.is_client_error(), "{bad}: {v}");
    }
    let body = json!({"albums": [swamp], "disambiguation": "metal band"});
    let (status, _) = w.call_as(&w.friend, "POST", &split, Some(body.clone())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, page) = w.call("POST", &split, Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{page}");
    assert_eq!((page["name"].as_str(), page["disambiguation"].as_str()), (Some("Burial"), Some("metal band")));
    let metal = page["id"].as_str().unwrap().to_owned();
    w.rescan().await;
    assert_eq!((by(&untrue).await, by(&swamp).await), (burial.clone(), metal), "a rescan keeps them two");
    w.undo(&w.last_event("separate").await).await;
    assert_eq!(by(&swamp).await, burial, "undo: one again");
}

/// Both artists' pages say it, each its own way round; undo takes it off both.
#[tokio::test]
async fn an_artist_is_said_to_be_a_member_of_another() {
    let w = World::new().await;
    let mut other = file("Sync/Radiohead/OK/01.opus", "Airbag", 1, Codec::Opus);
    other.tags.album = "OK".into();
    other.tags.artists = vec![artist("Radiohead")];
    other.tags.album_artists = vec![artist("Radiohead")];
    w.add(other).await;
    let of = async |group: &str| {
        let page = w.ok("GET", &format!("/api/library/release-groups/{}", group_id(&w, group).await), None).await;
        page["group"]["credit"][0]["artist"].as_str().unwrap().to_owned()
    };
    let (person, band) = (of("Untrue").await, of("OK").await);
    let uri = format!("/api/library/artists/{person}");
    let body = json!({"relation": {"kind": "member_of", "outgoing": true, "artist": band, "holds": true}});
    let (status, _) = w.call_as(&w.friend, "PATCH", &uri, Some(body.clone())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let page = w.ok("PATCH", &uri, Some(body)).await;
    assert_eq!(
        (page["relations"][0]["artist"].as_str(), page["relations"][0]["outgoing"].as_bool()),
        (Some(band.as_str()), Some(true))
    );
    let theirs = format!("/api/library/artists/{band}/profile");
    let page = w.ok("GET", &theirs, None).await;
    let tie = &page["relations"][0];
    assert_eq!(
        (tie["artist"].as_str(), tie["outgoing"].as_bool(), tie["source"].as_str()),
        (Some(person.as_str()), Some(false), Some("user"))
    );
    w.undo(&w.last_event("set_override").await).await;
    assert_eq!(w.ok("GET", &theirs, None).await["relations"], json!([]));
}

#[tokio::test]
async fn an_albums_artist_is_corrected_on_every_edition_survives_a_rescan_and_undoes() {
    let w = World::new().await;
    let groups = w.ok("GET", "/api/library/release-groups", None).await;
    let uri = format!("/api/library/release-groups/{}", groups["items"][0]["id"].as_str().unwrap());
    let old = groups["items"][0]["credit"][0]["artist"].as_str().unwrap().to_owned();
    let names = |v: &Value| -> Vec<String> {
        v["credit"].as_array().unwrap().iter().map(|c| c["credited_as"].as_str().unwrap().to_owned()).collect()
    };
    let body = json!({"artists": [{"name": "Hiroaki Tsutsumi", "join": " & "}, {"name": "Tatsuya Kato"}]});
    let page = w.ok("PATCH", &uri, Some(body.clone())).await;
    assert_eq!(names(&page["group"]), ["Hiroaki Tsutsumi", "Tatsuya Kato"]);
    w.rescan().await;
    let page = w.ok("GET", &uri, None).await;
    assert_eq!(names(&page["group"]), ["Hiroaki Tsutsumi", "Tatsuya Kato"], "the files still name the old one");
    let edition = page["default"]["rule_pick"].as_str().unwrap();
    let ep = w.ok("GET", &format!("/api/library/releases/{edition}"), None).await;
    assert_eq!(names(&ep["edition"]), ["Hiroaki Tsutsumi", "Tatsuya Kato"]);
    assert_eq!(names(&ep["media"][0]["tracks"][0]), ["Burial"], "its songs keep theirs");
    let listed = |v: Value| -> Vec<String> {
        v["items"].as_array().unwrap().iter().map(|a| a["name"].as_str().unwrap().to_owned()).collect()
    };
    let artists = listed(w.ok("GET", "/api/library/artists", None).await);
    assert!(artists.contains(&"Tatsuya Kato".to_owned()) && !artists.contains(&"Burial".to_owned()), "{artists:?}");

    // Nothing to change, nobody named, and no right to.
    for bad in [body.clone(), json!({"artists": []}), json!({"artists": [{"name": " "}]})] {
        assert_eq!(w.call("PATCH", &uri, Some(bad)).await.0, StatusCode::BAD_REQUEST);
    }
    assert_eq!(w.call_as(&w.friend, "PATCH", &uri, Some(body)).await.0, StatusCode::FORBIDDEN);

    let event = w.last_event("set_override").await;
    w.undo(&event).await;
    let page = w.ok("GET", &uri, None).await;
    assert_eq!(names(&page["group"]), ["Burial"]);
    assert_eq!(page["group"]["credit"][0]["artist"].as_str(), Some(old.as_str()), "the same artist as before");
    assert_eq!(listed(w.ok("GET", "/api/library/artists", None).await), ["Burial"]);
}

/// The writing itself is tested where it is done (chorus-services `library_files`): here the files
/// are only rows, so each is refused with its reason.
#[tokio::test]
async fn tags_are_previewed_before_they_are_written() {
    let w = World::new().await;
    let song = w.store.tracks_page(1, 0).await.unwrap().remove(0);
    let of = json!({"of": {"kind": "release", "id": song.album_uid}});
    assert_eq!(w.call_as(&w.friend, "POST", "/api/tag-writes", Some(of.clone())).await.0, StatusCode::FORBIDDEN);
    let (status, plan) = w.call("POST", "/api/tag-writes", Some(of)).await;
    assert_eq!(status, StatusCode::CREATED, "{plan}");
    assert_eq!((plan["state"].as_str(), plan["refused"].as_u64()), (Some("planned"), Some(2)), "{plan}");
    let uri = format!("/api/tag-writes/{}", plan["id"].as_str().unwrap());
    let (_, page) = w.call("GET", &uri, None).await;
    assert_eq!(page["files"].as_array().unwrap().len(), 2);
    assert!(page["files"][0]["note"].is_string(), "{page}");
    assert_eq!((page["files"][1]["seq"].as_u64(), page["files"][1]["taken_back"].as_bool()), (Some(1), Some(false)));

    let hash = json!({"plan_hash": "another"});
    assert_eq!(w.call("POST", &format!("{uri}/apply"), Some(hash)).await.0, StatusCode::CONFLICT);
    let hash = json!({"plan_hash": plan["plan_hash"]});
    assert_eq!(w.call("POST", &format!("{uri}/apply"), Some(hash)).await.0, StatusCode::ACCEPTED);
    assert_eq!(w.call("POST", &format!("{uri}/undo"), None).await.0, StatusCode::CONFLICT, "nothing was written");
    let some = json!({"files": [0]});
    assert_eq!(w.call("POST", &format!("{uri}/undo-files"), Some(some)).await.0, StatusCode::CONFLICT);
    assert_eq!(w.call("GET", "/api/tag-writes/nothing", None).await.0, StatusCode::NOT_FOUND);
    let (_, listed) = w.call("GET", "/api/tag-writes", None).await;
    assert_eq!(listed.as_array().unwrap().len(), 1, "{listed}");
    assert_eq!(w.call("POST", "/api/tag-writes/nothing/undo", None).await.0, StatusCode::NOT_FOUND);
    let artist = json!({"of": {"kind": "artist", "id": song.artist_uid}});
    let (status, plan) = w.call("POST", "/api/tag-writes", Some(artist)).await;
    assert_eq!((status, plan["refused"].as_u64().is_some_and(|n| n > 0)), (StatusCode::CREATED, true), "{plan}");
}

#[tokio::test]
async fn files_are_picked_by_folder_or_all_of_them() {
    let w = World::new().await;
    assert_eq!(w.call_as(&w.friend, "GET", "/api/song-folders", None).await.0, StatusCode::FORBIDDEN);
    let count = async |of: serde_json::Value| {
        let ask = json!({"of": of, "fields": ["title"]});
        let (status, rows) = w.call("POST", "/api/file-tags", Some(ask)).await;
        (status, rows.as_array().map_or(0, Vec::len))
    };
    let (_, all) = count(json!({"kind": "everything"})).await;
    assert!(all > 0);

    // Down the first folder each time, as far as it goes.
    let mut at = String::new();
    loop {
        let under = at.replace(' ', "%20");
        let folders = w.ok("GET", &format!("/api/song-folders?under={under}"), None).await;
        let Some(first) = folders.as_array().unwrap().first() else { break };
        let name = first["name"].as_str().unwrap();
        at = if at.is_empty() { name.to_owned() } else { format!("{at}/{name}") };
        let (status, files) = count(json!({"kind": "folder", "id": at})).await;
        assert_eq!((status, Some(files as u64)), (StatusCode::OK, first["files"].as_u64()), "{at}");
    }
    assert!(!at.is_empty(), "no folder at the top");
    let half = &at[..at.len() - 1];
    assert_eq!(count(json!({"kind": "folder", "id": half})).await.0, StatusCode::CONFLICT, "half a name is no folder");
    assert_eq!(count(json!({"kind": "folder", "id": "/"})).await.0, StatusCode::BAD_REQUEST);
}

/// A table of each file's own tags: the files are only rows here, so each says why it can't be read.
#[tokio::test]
async fn the_tags_of_each_file_are_read_and_typed() {
    let w = World::new().await;
    let song = w.store.tracks_page(1, 0).await.unwrap().remove(0);
    let of = json!({"kind": "release", "id": song.album_uid});
    let ask = json!({"of": of, "fields": ["title", "date"]});
    assert_eq!(w.call_as(&w.friend, "POST", "/api/file-tags", Some(ask.clone())).await.0, StatusCode::FORBIDDEN);
    let (status, rows) = w.call("POST", "/api/file-tags", Some(ask)).await;
    assert_eq!((status, rows.as_array().map(Vec::len)), (StatusCode::OK, Some(2)), "{rows}");
    assert!(rows[0]["note"].is_string(), "{rows}");

    let set = json!([{"field": "title", "values": ["New"]}]);
    let one = json!({"file": rows[0]["file"], "set": set});
    let (status, plan) = w.call("POST", "/api/tag-writes", Some(json!({"of": of, "each": [one]}))).await;
    assert_eq!((status, plan["refused"].as_u64()), (StatusCode::CREATED, Some(1)), "the other is left out: {plan}");
    for (bad, says) in [
        (json!({"of": of, "each": [one, one]}), StatusCode::BAD_REQUEST),
        (json!({"of": of, "each": []}), StatusCode::BAD_REQUEST),
        (json!({"of": of, "each": [one], "set": set}), StatusCode::BAD_REQUEST),
        (json!({"of": of, "fields": ["title"], "replace_cover": true}), StatusCode::BAD_REQUEST),
        (json!({"of": of, "fields": ["cover"], "replace_cover": true}), StatusCode::CREATED),
        (json!({"of": of, "each": [{"file": 999_999, "set": set}]}), StatusCode::CONFLICT),
    ] {
        assert_eq!(w.call("POST", "/api/tag-writes", Some(bad.clone())).await.0, says, "{bad}");
    }
}

/// The moving itself is tested where it is done (chorus-services `library_files`): here the files are
/// only rows, so none can be moved.
#[tokio::test]
async fn moves_are_previewed_before_they_are_done() {
    let w = World::new().await;
    let song = w.store.tracks_page(1, 0).await.unwrap().remove(0);
    let of = json!({"of": [{"kind": "release", "id": song.album_uid}]});
    assert_eq!(w.call_as(&w.friend, "POST", "/api/moves", Some(of.clone())).await.0, StatusCode::FORBIDDEN);

    let rules = w.ok("GET", "/api/moves/rules", None).await;
    assert_eq!(rules["rules"], rules["default"], "none saved yet");
    let checked = w.ok("POST", "/api/moves/rules/check", Some(json!({"rules": rules["default"]}))).await;
    assert!(checked["problem"].is_null(), "{checked}");
    let bad = json!({"rules": "{nothing of the kind}"});
    let checked = w.ok("POST", "/api/moves/rules/check", Some(bad.clone())).await;
    assert_eq!(checked["line"], 1, "{checked}");
    assert_eq!(w.call("POST", "/api/moves", Some(bad)).await.0, StatusCode::BAD_REQUEST);

    // Rules kept under a name are there for whoever may move files, and don't change the ones in force.
    assert_eq!(rules["sets"], json!([]));
    let kept = json!([{"name": "Rips", "rules": "when always:\n  keep\n"}]);
    let at = "/api/admin/settings";
    let page = w.ok("PATCH", at, Some(json!({"path_rule_sets": kept}))).await;
    let now = w.ok("GET", "/api/moves/rules", None).await;
    assert_eq!((&now["sets"], &now["rules"]), (&kept, &rules["default"]));
    let unreadable = json!({"path_rule_sets": [{"name": "Rips", "rules": "when never:"}]});
    assert_eq!(w.call("PATCH", at, Some(unreadable)).await.0, StatusCode::BAD_REQUEST);
    let change = page["history"][0]["id"].as_str().unwrap();
    w.ok("POST", &format!("{at}/history/{change}/undo"), None).await;
    assert_eq!(w.ok("GET", "/api/moves/rules", None).await["sets"], json!([]), "taken back");

    let (status, plan) = w.call("POST", "/api/moves", Some(of)).await;
    assert_eq!((status, plan["state"].as_str()), (StatusCode::CREATED, Some("planned")), "{plan}");
    let id = plan["id"].as_str().unwrap();
    assert_eq!(w.ok("GET", &format!("/api/moves/{id}"), None).await["files"].as_array().unwrap().len(), 2);
    assert_eq!(w.ok("GET", "/api/moves", None).await, json!([]), "a preview is not a move");

    let (apply, undo) = (format!("/api/moves/{id}/apply"), format!("/api/moves/{id}/undo"));
    assert_eq!(w.call("POST", &apply, Some(json!({"plan_hash": "another"}))).await.0, StatusCode::CONFLICT);
    let hash = json!({"plan_hash": plan["plan_hash"]});
    assert_eq!(w.call("POST", &apply, Some(hash)).await.0, StatusCode::ACCEPTED);
    assert_eq!(w.call("POST", &undo, None).await.0, StatusCode::CONFLICT, "nothing was moved");
    assert_eq!(w.call("GET", "/api/moves/nothing", None).await.0, StatusCode::NOT_FOUND);
    let artist = json!({"of": [{"kind": "artist", "id": song.artist_uid}]});
    assert_eq!(w.call("POST", "/api/moves", Some(artist)).await.0, StatusCode::CREATED);
    let nameless = json!({"of": [{"kind": "folder", "id": "/"}]});
    assert_eq!(w.call("POST", "/api/moves", Some(nameless)).await.0, StatusCode::BAD_REQUEST);
}

/// Files on disk go where the rules say, and all of them come back.
#[tokio::test]
async fn moved_files_are_put_back() {
    let w = World::new().await;
    let root = w.dir.path();
    std::fs::create_dir_all(root.join("Sync/Burial/Untrue")).unwrap();
    for (n, title) in [(1, "Archangel"), (2, "Near Dark")] {
        let mut f = untrue(n, title);
        let at = root.join(f.path.as_path());
        std::fs::write(&at, title).unwrap();
        let on_disk = std::fs::metadata(&at).unwrap();
        (f.size, f.mtime) = (on_disk.len(), on_disk.modified().unwrap().into());
        add_file(&w.store, &f).await;
    }
    let files = || {
        let mut all: Vec<String> = walkdir::WalkDir::new(root.join("Sync"))
            .into_iter()
            .map(|e| e.unwrap())
            .filter(|e| e.file_type().is_file())
            .map(|e| e.path().strip_prefix(root).unwrap().to_str().unwrap().to_owned())
            .collect();
        all.sort();
        all
    };
    // A scan follows each move, and the next one waits for it.
    let settled = async |method: &str, uri: &str, body: Option<Value>| {
        for _ in 0..400 {
            let (status, said) = w.call(method, uri, body.clone()).await;
            if status == StatusCode::ACCEPTED {
                let at = format!("/api/moves/{}", said["id"].as_str().unwrap());
                for _ in 0..400 {
                    let now = w.ok("GET", &at, None).await["move"].take();
                    if now["finished_at"].is_number() {
                        return now;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            }
            assert_eq!(status, StatusCode::CONFLICT, "{said}");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("{method} {uri} never went through")
    };

    let before = files();
    let rules = json!({"rules": "when always:\n  path {root}/{album}/{track:02} {title}\n"});
    let (status, plan) = w.call("POST", "/api/moves", Some(rules)).await;
    assert_eq!((status, &plan["planned"]), (StatusCode::CREATED, &json!(2)), "{plan}");
    assert_eq!(files(), before, "a preview moves nothing");
    let id = plan["id"].as_str().unwrap();
    let hash = json!({"plan_hash": plan["plan_hash"]});
    let done = settled("POST", &format!("/api/moves/{id}/apply"), Some(hash)).await;
    assert_eq!((&done["done"], &done["failed"]), (&json!(2), &json!(0)), "{done}");
    assert_eq!(files(), ["Sync/Untrue/01 Archangel.opus", "Sync/Untrue/02 Near Dark.opus"]);

    // Tags written since don't keep a file there, once the library knows it so; till then it is a stranger's.
    let (undo, moved) = (format!("/api/moves/{id}/undo"), root.join("Sync/Untrue/01 Archangel.opus"));
    std::fs::write(&moved, "Archangel, with other tags").unwrap();
    assert_eq!(w.call("POST", &undo, None).await.0, StatusCode::CONFLICT);
    let mut known = untrue(1, "Archangel");
    known.path = chorus_domain::path::LibPath::existing("Sync/Untrue/01 Archangel.opus").unwrap();
    let on_disk = std::fs::metadata(&moved).unwrap();
    (known.size, known.mtime) = (on_disk.len(), on_disk.modified().unwrap().into());
    add_file(&w.store, &known).await;
    let back = settled("POST", &undo, None).await;
    assert_eq!((&back["undoes"], &back["done"]), (&json!(id), &json!(2)), "{back}");
    assert_eq!(files(), before);
    let listed = w.ok("GET", "/api/moves", None).await;
    assert_eq!(listed.as_array().unwrap().len(), 2, "{listed}");
}

/// A person's picture of an artist: shown before any other, theirs to take back, and a curator's to choose.
#[tokio::test]
async fn an_artists_picture_is_chosen_and_taken_back() {
    let w = World::new().await;
    let artist = w.ok("GET", "/api/library/artists?limit=1", None).await["items"][0]["id"].as_str().unwrap().to_owned();
    let at = format!("/api/library/artists/{artist}/picture");
    let put = async |key: &str, bytes: &'static [u8]| {
        common::call(&w.app, req("PUT", &at, key, None).map(|_| bytes.into())).await.0
    };
    let shown = async || w.ok("GET", &format!("/api/library/artists/{artist}/info"), None).await["picture"].clone();

    assert_eq!(put(&w.admin, b"not a picture").await, StatusCode::BAD_REQUEST);
    assert_eq!(put(&w.friend, b"\xff\xd8\xffmine").await, StatusCode::FORBIDDEN);
    assert_eq!(shown().await, Value::Null);
    assert_eq!(put(&w.admin, b"\xff\xd8\xffmine").await, StatusCode::NO_CONTENT);
    let url = shown().await["url"].as_str().unwrap().to_owned();
    let (status, bytes) = common::call_bytes(&w.app, req("GET", &url, &w.admin, None)).await;
    assert_eq!((status, bytes.as_slice()), (StatusCode::OK, b"\xff\xd8\xffmine".as_slice()));

    assert_eq!(w.call("DELETE", &at, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(shown().await, Value::Null);
    assert_eq!(w.call("DELETE", &at, None).await.0, StatusCode::NOT_FOUND, "none was chosen");
}

/// A person's cover of an album: its address and the album's page say so at once, and it is theirs to take back.
#[tokio::test]
async fn an_albums_cover_is_chosen_and_taken_back() {
    let w = World::new().await;
    // The scan says which edition stands for the album: its cover is the album's.
    w.rescan().await;
    let album = w.ok("GET", "/api/library/release-groups?limit=1", None).await["items"][0]["id"].clone();
    let album = album.as_str().unwrap();
    let page = format!("/api/library/release-groups/{album}");
    let at = format!("/api/library/release-groups/{album}/picture");
    let put = async |key: &str| {
        common::call(&w.app, req("PUT", &at, key, None).map(|_| b"\xff\xd8\xffmine"[..].into())).await.0
    };
    let chosen = async || w.ok("GET", &format!("{page}/info"), None).await["picture"]["source"].clone();

    assert_eq!((put(&w.friend).await, chosen().await), (StatusCode::FORBIDDEN, Value::Null));
    assert_eq!((put(&w.admin).await, chosen().await), (StatusCode::NO_CONTENT, json!("user")));
    let url = w.ok("GET", &page, None).await["group"]["cover_url"].as_str().unwrap().to_owned();
    let (status, bytes) = common::call_bytes(&w.app, req("GET", &url, &w.admin, None)).await;
    assert_eq!((status, bytes.as_slice()), (StatusCode::OK, b"\xff\xd8\xffmine".as_slice()));

    assert_eq!(w.call("DELETE", &at, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(chosen().await, Value::Null);
    assert_eq!(w.call("DELETE", &at, None).await.0, StatusCode::NOT_FOUND, "none was chosen");
}

/// G-331: a genre is renamed, hidden and made one with another; each comes back.
#[tokio::test]
async fn genres_are_corrected_and_each_change_comes_back() {
    let w = World::new().await;
    for (n, genre) in [(3, "Bleep Pop"), (4, "Chiptune")] {
        let mut f = untrue(n, &format!("Extra {n}"));
        f.tags.genres = vec![genre.into()];
        add_file(&w.store, &f).await;
        w.extra.lock().unwrap().push(f);
    }
    let names = async |uri: &str| -> Vec<(String, u64)> {
        let all = w.ok("GET", uri, None).await;
        let one = |g: &Value| (g["name"].as_str().unwrap().to_owned(), g["songs"].as_u64().unwrap());
        all.as_array().unwrap().iter().map(one).collect()
    };
    let list = |all: &[(&str, u64)]| all.iter().map(|(n, s)| ((*n).to_owned(), *s)).collect::<Vec<_>>();
    let genres = w.ok("GET", "/api/genres", None).await;
    let [bleep, chip] = [0, 1].map(|i: usize| genres[i]["id"].as_str().unwrap().to_owned());
    let uri = format!("/api/genres/{bleep}");

    for (body, says) in [(json!({}), "nothing"), (json!({"name": "chip tune"}), "make the two one")] {
        let (status, why) = w.call("PATCH", &uri, Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{why}");
        assert!(why.to_string().contains(says), "{why}");
    }
    let edit = json!({"name": "Bitpop", "hidden": true});
    assert_eq!(w.call_as(&w.friend, "PATCH", &uri, Some(edit.clone())).await.0, StatusCode::FORBIDDEN);
    assert_eq!(w.call_as(&w.friend, "GET", "/api/genres/hidden", None).await.0, StatusCode::FORBIDDEN);
    let events = w.ok("PATCH", &uri, Some(edit)).await;
    let kinds: Vec<&Value> = events.as_array().unwrap().iter().map(|e| &e["kind"]).collect();
    assert_eq!(kinds, [&json!("rename"), &json!("set_override")], "{events}");
    w.rescan().await;
    assert_eq!(names("/api/genres").await, list(&[("Chiptune", 1)]));
    assert_eq!(names("/api/genres/hidden").await, list(&[("Bitpop", 1)]));
    for e in events.as_array().unwrap().iter().rev() {
        w.ok("POST", &format!("/api/history/{}/undo", e["id"].as_str().unwrap()), None).await;
    }
    assert_eq!(names("/api/genres").await, list(&[("Bleep Pop", 1), ("Chiptune", 1)]));

    let pair = json!({"from": {"kind": "genre", "id": bleep}, "into": {"kind": "genre", "id": chip}});
    let (status, merged) = w.call("POST", "/api/merges", Some(pair)).await;
    assert_eq!(status, StatusCode::CREATED, "{merged}");
    assert_eq!(merged["into"], json!({"kind": "genre", "id": chip}));
    w.rescan().await;
    assert_eq!(names("/api/genres").await, list(&[("Chiptune", 2)]));
    let told = w.ok("GET", &format!("/api/library/genre/{chip}/history"), None).await;
    assert_eq!(told["items"].as_array().map(Vec::len), Some(1), "{told}");
    w.ok("POST", &format!("/api/history/{}/undo", merged["id"].as_str().unwrap()), None).await;
    assert_eq!(names("/api/genres").await, list(&[("Bleep Pop", 1), ("Chiptune", 1)]));
}
