//! Copy pins (`/api/copy-pins`): a user's choice of which copy plays, over the default pick
//! (lossless first), per user, synced, honoured by the stream.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;
use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_domain::audio::Codec;
use chorus_store::testutil::{add_file, file, store};
use common::req;
use serde_json::{Value, json};

struct World {
    app: Router,
    admin: String,
    friend: String,
    store: chorus_store::Store,
    _dir: tempfile::TempDir,
}

impl World {
    async fn new() -> Self {
        let w = Self::empty().await;
        // One song, two copies of the same track (Opus and FLAC), and a second song.
        let store = &w.store;
        add_file(store, &file("Sync/Burial/Untrue/01.opus", "Archangel", 1, Codec::Opus)).await;
        // A real FLAC's bitrate: with testutil's 160 kbps for both, "smallest" would tie.
        let mut flac = file("Sync/Burial/Untrue/01.flac", "Archangel", 1, Codec::Flac);
        flac.bitrate_kbps = Some(900);
        add_file(store, &flac).await;
        add_file(store, &file("Sync/Burial/Untrue/02.opus", "Near Dark", 2, Codec::Opus)).await;
        w
    }

    /// Two users and no music.
    async fn empty() -> Self {
        let (store, dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let admin = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let friend = tx.create_user(&chorus_domain::user::UserName::parse("friend").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        let admin_key = common::session(&store, admin).await;
        let friend_key = common::session(&store, friend).await;
        let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
        Self { app, admin: admin_key, friend: friend_key, store, _dir: dir }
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

    /// (codec, plays_by_default, pinned) of each copy, as `key` sees the list.
    async fn copies(&self, key: &str, rec: &str) -> Vec<(String, bool, bool)> {
        let list = self.ok(key, "GET", &format!("/api/library/recordings/{rec}/copies"), None).await;
        list["copies"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| (c["codec"].as_str().unwrap().to_owned(), c["plays_by_default"] == true, c["pinned"] == true))
            .collect()
    }

    async fn pin_changes(&self, key: &str) -> usize {
        let page = self.ok(key, "GET", "/api/sync?since=0&limit=500", None).await;
        page["changes"].as_array().unwrap().iter().filter(|c| c["entity"] == "copy_pin").count()
    }
}

#[tokio::test]
async fn a_pin_chooses_the_copy_for_its_user_only() {
    let w = World::new().await;
    let groups = w.ok(&w.friend, "GET", "/api/library/release-groups", None).await;
    let group = groups["items"][0]["id"].as_str().unwrap().to_owned();
    let gp = w.ok(&w.friend, "GET", &format!("/api/library/release-groups/{group}"), None).await;
    let ep = w
        .ok(&w.friend, "GET", &format!("/api/library/releases/{}", gp["default"]["rule_pick"].as_str().unwrap()), None)
        .await;
    let tracks = ep["media"][0]["tracks"].as_array().unwrap().clone();
    let (rec, other) =
        (tracks[0]["recording"].as_str().unwrap().to_owned(), tracks[1]["recording"].as_str().unwrap().to_owned());
    let default = vec![("flac".to_owned(), true, false), ("opus".to_owned(), false, false)];
    assert_eq!(w.copies(&w.friend, &rec).await, default, "lossless first, and it plays");

    // The friend pins the Opus: their list says so; the owner's doesn't change.
    let list = w.ok(&w.friend, "GET", &format!("/api/library/recordings/{rec}/copies"), None).await;
    let opus = list["copies"][1]["id"].as_str().unwrap().to_owned();
    let before = w.pin_changes(&w.friend).await;
    let answer = w.ok(&w.friend, "PUT", &format!("/api/copy-pins/{rec}"), Some(json!({"copy": opus}))).await;
    assert_eq!(answer["copies"][1]["pinned"], true, "answers the copy list");
    assert_eq!(
        w.copies(&w.friend, &rec).await,
        vec![("flac".to_owned(), false, false), ("opus".to_owned(), true, true)]
    );
    assert_eq!(w.copies(&w.admin, &rec).await, default, "per user");
    assert_eq!(
        w.ok(&w.friend, "GET", "/api/copy-pins", None).await,
        json!([{"recording": rec, "edition": null, "copy": opus}])
    );
    assert_eq!((w.pin_changes(&w.friend).await, w.pin_changes(&w.admin).await), (before + 1, 0), "synced, privately");

    // The stream plays the pin: the store's pick for the friend is the Opus.
    let friend_id = w.store.user_by_name("friend").await.unwrap().unwrap().id;
    let track = w
        .store
        .resolve_uid(tracks[0]["id"].as_str().unwrap().parse::<chorus_domain::id::TrackUid>().unwrap())
        .await
        .unwrap();
    let chorus_store::Resolved::Live(track) = track else { panic!("{track:?}") };
    let heard = |u| {
        let s = w.store.clone();
        async move { s.best_file(track, u, chorus_domain::copy_rule::Network::Any).await.unwrap().unwrap().codec }
    };
    assert_eq!((heard(Some(friend_id)).await, heard(None).await), (Codec::Opus, Codec::Flac));

    // The same pin again changes nothing; another song's copy is refused.
    w.ok(&w.friend, "PUT", &format!("/api/copy-pins/{rec}"), Some(json!({"copy": opus}))).await;
    assert_eq!(w.pin_changes(&w.friend).await, before + 1);
    let elsewhere = w.ok(&w.friend, "GET", &format!("/api/library/recordings/{other}/copies"), None).await;
    let wrong = elsewhere["copies"][0]["id"].as_str().unwrap();
    let (status, _) = w.call(&w.friend, "PUT", &format!("/api/copy-pins/{rec}"), Some(json!({"copy": wrong}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Unpinned: the default pick plays again.
    w.ok(&w.friend, "DELETE", &format!("/api/copy-pins/{rec}"), None).await;
    assert_eq!(w.copies(&w.friend, &rec).await, default);
    assert_eq!(heard(Some(friend_id)).await, Codec::Flac);
    assert_eq!(w.ok(&w.friend, "GET", "/api/copy-pins", None).await, json!([]));
}

/// Copy rules (`/api/copy-rules`, design/COPY-RULES.md): the narrowest rule that matches wins,
/// a network rule applies on its network only, per user, synced, honoured by the stream.
#[tokio::test]
async fn copy_rules_pick_by_level_and_network() {
    use chorus_domain::copy_rule::Network;
    let w = World::new().await;
    let groups = w.ok(&w.friend, "GET", "/api/library/release-groups", None).await;
    let group = groups["items"][0]["id"].as_str().unwrap().to_owned();
    let gp = w.ok(&w.friend, "GET", &format!("/api/library/release-groups/{group}"), None).await;
    let edition = gp["default"]["rule_pick"].as_str().unwrap().to_owned();
    let ep = w.ok(&w.friend, "GET", &format!("/api/library/releases/{edition}"), None).await;
    let rec = ep["media"][0]["tracks"][0]["recording"].as_str().unwrap().to_owned();
    let track_uid = ep["media"][0]["tracks"][0]["id"].as_str().unwrap().parse::<chorus_domain::id::TrackUid>().unwrap();
    let chorus_store::Resolved::Live(track) = w.store.resolve_uid(track_uid).await.unwrap() else { panic!() };
    let friend = w.store.user_by_name("friend").await.unwrap().unwrap().id;
    let heard = |net| {
        let s = w.store.clone();
        async move { s.best_file(track, Some(friend), net).await.unwrap().unwrap().codec }
    };
    let plays = async |key: &str| w.copies(key, &rec).await.into_iter().find(|c| c.1).map(|c| c.0).unwrap();
    let changes = async |key: &str| {
        let page = w.ok(key, "GET", "/api/sync?since=0&limit=500", None).await;
        page["changes"].as_array().unwrap().iter().filter(|c| c["entity"] == "copy_rules").count()
    };

    // Everything: Opus. The friend hears it; the owner still gets the FLAC.
    let all = w
        .ok(
            &w.friend,
            "PUT",
            "/api/copy-rules",
            Some(json!({"target": {"level": "all"}, "prefer": "codec", "codec": "opus"})),
        )
        .await;
    assert_eq!((all["network"].as_str(), all["prefer"].as_str()), (Some("any"), Some("codec")), "{all}");
    assert_eq!((plays(&w.friend).await, plays(&w.admin).await), ("opus".to_owned(), "flac".to_owned()));
    assert_eq!(heard(Network::Any).await, Codec::Opus);

    // The album, lossless: narrower than "all", so the FLAC.
    w.ok(
        &w.friend,
        "PUT",
        "/api/copy-rules",
        Some(json!({"target": {"level": "album", "album": group}, "prefer": "lossless"})),
    )
    .await;
    assert_eq!(heard(Network::Any).await, Codec::Flac);

    // The edition, on mobile only: the smallest. Narrower still, but only on mobile data.
    let body = json!({"target": {"level": "edition", "edition": edition}, "network": "mobile", "prefer": "smallest"});
    w.ok(&w.friend, "PUT", "/api/copy-rules", Some(body)).await;
    assert_eq!((heard(Network::Mobile).await, heard(Network::Wifi).await), (Codec::Opus, Codec::Flac));
    assert_eq!(plays(&w.friend).await, "flac", "copy lists show the pick for any network");

    // Setting the same target and network again replaces the rule.
    let rules = w.ok(&w.friend, "GET", "/api/copy-rules", None).await;
    assert_eq!(rules.as_array().unwrap().len(), 3, "{rules}");
    let body = json!({"target": {"level": "edition", "edition": edition}, "network": "mobile", "prefer": "codec", "codec": "flac"});
    w.ok(&w.friend, "PUT", "/api/copy-rules", Some(body)).await;
    assert_eq!(w.ok(&w.friend, "GET", "/api/copy-rules", None).await.as_array().unwrap().len(), 3);
    assert_eq!(heard(Network::Mobile).await, Codec::Flac);

    // Rules never name a folder (owner, session 009): the old `folder` preference is refused.
    let body = json!({"target": {"level": "all"}, "prefer": "folder", "folder": "Originals"});
    assert_eq!(w.call(&w.friend, "PUT", "/api/copy-rules", Some(body)).await.0, StatusCode::UNPROCESSABLE_ENTITY);

    // Synced privately; someone else's rule is not found; deleting falls back to the next level.
    assert_eq!((changes(&w.friend).await, changes(&w.admin).await), (4, 0));
    let album_rule = w
        .ok(&w.friend, "GET", "/api/copy-rules", None)
        .await
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["target"]["level"] == "album")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, _) = w.call(&w.admin, "DELETE", &format!("/api/copy-rules/{album_rule}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = w.call(&w.friend, "DELETE", &format!("/api/copy-rules/{album_rule}"), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(heard(Network::Any).await, Codec::Opus, "back to the rule for everything");

    // A song pin beats every rule.
    let list = w.ok(&w.friend, "GET", &format!("/api/library/recordings/{rec}/copies"), None).await;
    let flac = list["copies"][0]["id"].as_str().unwrap().to_owned();
    w.ok(&w.friend, "PUT", &format!("/api/copy-pins/{rec}"), Some(json!({"copy": flac}))).await;
    assert_eq!(heard(Network::Any).await, Codec::Flac);
}

/// Per-edition pins: a pin on one edition beats the every-edition pin there, and only there.
#[tokio::test]
async fn an_edition_pin_beats_the_every_edition_pin_on_its_edition_only() {
    use chorus_domain::copy_rule::Network;
    use chorus_domain::id::Mbid;
    let w = World::empty().await;
    // Archangel on an album and on a compilation, as one recording (one MBID); and another song.
    let mbid = Mbid::parse("9f1b8f9e-6a51-4b4e-9d0a-3f1a2b3c4d5e").unwrap();
    let mut on_untrue = file("Sync/Burial/Untrue/01.flac", "Archangel", 1, Codec::Flac);
    on_untrue.tags.recording_mbid = Some(mbid);
    let (rec, untrue_track) = add_file(&w.store, &on_untrue).await;
    let mut on_best = file("Sync/Burial/Best/03.opus", "Archangel", 3, Codec::Opus);
    on_best.tags.album = "Best Of".into();
    on_best.tags.recording_mbid = Some(mbid);
    let (rec_too, best_track) = add_file(&w.store, &on_best).await;
    assert_eq!(rec, rec_too, "one recording on two editions");
    let mut kindred = file("Sync/Burial/Kindred/01.opus", "Kindred", 1, Codec::Opus);
    kindred.tags.album = "Kindred".into();
    let (kindred, _) = add_file(&w.store, &kindred).await;
    let rec = w.store.uid_of(rec).await.unwrap().unwrap().to_string();
    let kindred = w.store.uid_of(kindred).await.unwrap().unwrap().to_string();

    let copies = async |rec: &str| w.ok(&w.friend, "GET", &format!("/api/library/recordings/{rec}/copies"), None).await;
    let list = copies(&rec).await;
    let copy = |codec: &str| {
        let c = list["copies"].as_array().unwrap().iter().find(|c| c["codec"] == codec).unwrap();
        (c["id"].as_str().unwrap().to_owned(), c["found_on_edition"].as_str().unwrap().to_owned())
    };
    let ((flac, untrue), (opus, best)) = (copy("flac"), copy("opus"));
    assert_ne!(untrue, best);
    let elsewhere = copies(&kindred).await["copies"][0]["found_on_edition"].as_str().unwrap().to_owned();
    let friend = w.store.user_by_name("friend").await.unwrap().unwrap().id;
    let heard = async |track| w.store.best_file(track, Some(friend), Network::Any).await.unwrap().unwrap().codec;
    assert_eq!((heard(untrue_track).await, heard(best_track).await), (Codec::Flac, Codec::Opus), "each its own");

    // Every edition: the FLAC, even where the song plays from the compilation.
    w.ok(&w.friend, "PUT", &format!("/api/copy-pins/{rec}"), Some(json!({"copy": flac}))).await;
    assert_eq!(heard(best_track).await, Codec::Flac);

    // The compilation's own pin beats it there; the album keeps the FLAC.
    let answer =
        w.ok(&w.friend, "PUT", &format!("/api/copy-pins/{rec}"), Some(json!({"copy": opus, "edition": best}))).await;
    let choice = |list: &Value, id: &str| {
        let c = list["copies"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap().clone();
        (c["pinned"].clone(), c["pinned_on"].clone())
    };
    assert_eq!(choice(&answer, &opus), (json!(false), json!([best])), "{answer}");
    assert_eq!(choice(&answer, &flac), (json!(true), json!([])));
    assert_eq!((heard(untrue_track).await, heard(best_track).await), (Codec::Flac, Codec::Opus));
    assert_eq!(
        w.ok(&w.friend, "GET", "/api/copy-pins", None).await,
        json!([{"recording": rec, "edition": null, "copy": flac}, {"recording": rec, "edition": best, "copy": opus}])
    );

    // An edition that doesn't hold the song is refused.
    let body = json!({"copy": flac, "edition": elsewhere});
    assert_eq!(w.call(&w.friend, "PUT", &format!("/api/copy-pins/{rec}"), Some(body)).await.0, StatusCode::BAD_REQUEST);

    // Taking the edition's pin off leaves the every-edition pin.
    w.ok(&w.friend, "DELETE", &format!("/api/copy-pins/{rec}?edition={best}"), None).await;
    assert_eq!(heard(best_track).await, Codec::Flac);
    assert_eq!(w.ok(&w.friend, "GET", "/api/copy-pins", None).await.as_array().unwrap().len(), 1);
}
