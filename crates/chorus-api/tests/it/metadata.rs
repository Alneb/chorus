//! The sources explorer over the native API (METADATA.md §11): an entity's claims and links, a
//! link made by hand and lifted again ("this match is wrong"), the sources' counts, and refusals.

use crate::common;
use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::ports::{BoxFuture, DiscogsPages};
use chorus_api::router;
use chorus_auth::register_device;
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_services::metadata::MetadataError;
use chorus_store::testutil::{add_file, file, store};
use chorus_wire::discogs::{DiscogsList, DiscogsPage, DiscogsRow};
use common::req;
use serde_json::{Value, json};

const MBID: &str = "5b11f4ce-a62d-471e-81fc-a69a8278c7da";

struct World {
    app: Router,
    rec: String,
    /// An admin (curate).
    owner: String,
    /// No curate.
    guest: String,
    _dir: tempfile::TempDir,
}

impl World {
    async fn new() -> Self {
        let (store, dir) = store().await;
        let (rec, _) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let guest = tx.create_user(&chorus_domain::user::UserName::parse("guest").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        let key = async |user| {
            register_device(&store, user, "phone", DeviceKind::ChorusApp).await.unwrap().api_key.expose().to_owned()
        };
        let (owner, guest) = (key(owner).await, key(guest).await);
        let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
        Self { app, rec: store.uid_of(rec).await.unwrap().unwrap().to_string(), owner, guest, _dir: dir }
    }

    async fn call(&self, method: &str, uri: &str, key: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (status, text) = common::call(&self.app, req(method, uri, key, body.as_ref())).await;
        (status, serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    async fn ok(&self, method: &str, uri: &str, key: &str, body: Option<Value>) -> Value {
        let (status, v) = self.call(method, uri, key, body).await;
        assert_eq!(status, StatusCode::OK, "{method} {uri}: {v}");
        v
    }
}

fn mb_recording() -> Value {
    json!({"record": {"source": "musicbrainz", "kind": "recording", "external_id": MBID}})
}

#[tokio::test]
async fn a_songs_sources_a_link_by_hand_and_its_undoing() {
    let w = World::new().await;
    let sources = format!("/api/metadata/recording/{}/sources", w.rec);

    // The scan's file claims are there, each field with its policy.
    let before = w.ok("GET", &sources, &w.guest, None).await;
    assert_eq!((before["kind"].as_str(), before["id"].as_str()), (Some("recording"), Some(w.rec.as_str())));
    let fields = before["fields"].as_array().unwrap();
    assert!(!fields.is_empty(), "{before}");
    assert!(fields.iter().all(|f| f["policy"].is_string() && f["disagreement"] == json!(false)), "{before}");
    // A recording's own claim is its measured length (its printed title and credit are the track's).
    let duration = fields.iter().find(|f| f["field"] == json!("duration")).unwrap();
    assert_eq!(
        (duration["policy"].as_str(), duration["claims"][0]["source"].as_str()),
        (Some("measured"), Some("audio"))
    );
    assert_eq!(before["links"], json!([]));

    // Linking needs curate.
    let links = format!("/api/metadata/recording/{}/links", w.rec);
    let (status, _) = w.call("POST", &links, &w.guest, Some(mb_recording())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let done = w.ok("POST", &links, &w.owner, Some(mb_recording())).await;
    assert_eq!(done, json!({"changed": 1, "taken": 0}));
    let again = w.ok("POST", &links, &w.owner, Some(mb_recording())).await;
    assert_eq!(again["changed"], json!(0), "an existing link is not made twice");
    let linked = w.ok("GET", &sources, &w.guest, None).await;
    assert_eq!(
        linked["links"],
        json!([{"record": {"source": "musicbrainz", "kind": "recording", "external_id": MBID},
                "method": "user", "confidence": 1.0, "blocked": false}])
    );

    // "This match is wrong": lifted, and kept as a refused pair.
    let unlink = format!("/api/metadata/recording/{}/links/musicbrainz", w.rec);
    let (status, _) = w.call("DELETE", &unlink, &w.guest, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(w.ok("DELETE", &unlink, &w.owner, None).await["changed"], json!(1));
    let after = w.ok("GET", &sources, &w.guest, None).await;
    assert_eq!(after["links"][0]["blocked"], json!(true), "{after}");

    // The counts: files and the audio are always on; MusicBrainz isn't wired in this test, but has a refusal.
    let status = w.ok("GET", "/api/metadata/sources", &w.guest, None).await;
    let of = |s: &str| status.as_array().unwrap().iter().find(|r| r["source"] == json!(s)).cloned().unwrap();
    assert_eq!((of("audio")["on"].clone(), of("musicbrainz")["on"].clone()), (json!(true), json!(false)));
    assert!(of("file_tag")["claims"].as_u64().unwrap() > 0, "the album's and the track's: {status}");
    assert_eq!(of("musicbrainz")["refused"], json!(1), "{status}");
}

#[tokio::test]
async fn refusals_name_what_is_wrong() {
    let w = World::new().await;
    let unknown = "0190f3a4-7b2c-7d3e-8f40-123456789abc";
    let (status, _) = w.call("GET", &format!("/api/metadata/artist/{unknown}/sources"), &w.guest, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = w.call("GET", &format!("/api/metadata/song/{}/sources", w.rec), &w.guest, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "an unknown kind");
    let links = format!("/api/metadata/recording/{}/links", w.rec);
    let bad_kind = json!({"record": {"source": "musicbrainz", "kind": "label", "external_id": MBID}});
    let (status, body) = w.call("POST", &links, &w.owner, Some(bad_kind)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let blank = json!({"record": {"source": "musicbrainz", "kind": "recording", "external_id": "  "}});
    let (status, body) = w.call("POST", &links, &w.owner, Some(blank)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

#[tokio::test]
async fn records_and_lookups_ask_the_wired_source() {
    let (store, dir) = store().await;
    let (_, track) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
    let release = store.track(track).await.unwrap().unwrap().album_id;
    let release = store.uid_of::<chorus_domain::entity::Release>(release).await.unwrap().unwrap().to_string();
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let key = register_device(&store, user, "phone", DeviceKind::ChorusApp).await.unwrap().api_key.expose().to_owned();
    let bare = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
    let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    let mb =
        chorus_services::metadata::fixed::FixedSource::release(MBID, "Untrue", "Burial", &[("Archangel", 200_000)])
            .unwrap();
    let metadata = chorus_services::metadata::Metadata::new(store.clone(), vec![Arc::new(mb)]);
    state.ports = chorus_api::ports::Ports::none().with_metadata(metadata);
    let app = router(Arc::new(state));
    let call = async |app: &Router, method: &str, uri: &str, body: Option<Value>| {
        let (status, text) = common::call(app, req(method, uri, &key, body.as_ref())).await;
        (status, serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text)))
    };

    // A source's record, normalised, with a link to its page.
    let uri = format!("/api/metadata/records/musicbrainz/release/{MBID}");
    let (status, rec) = call(&app, "GET", &uri, None).await;
    assert_eq!(status, StatusCode::OK, "{rec}");
    assert_eq!(rec["facts"]["title"], json!("Untrue"));
    assert_eq!(rec["tracks"][0]["length_ms"], json!(200_000));
    assert_eq!(rec["url"], json!(format!("https://musicbrainz.org/release/{MBID}")));
    let (status, _) = call(&app, "GET", "/api/metadata/records/musicbrainz/release/nothing-here", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(&app, "GET", &uri.replace("musicbrainz", "discogs"), None).await;
    assert_eq!(status, StatusCode::CONFLICT, "a source that is off");
    let (status, _) = call(&bare, "GET", &uri, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "no source wired at all");

    // About one of our editions: judged, track by track.
    let ask = json!({"source": "musicbrainz", "release": release});
    let (status, found) = call(&app, "POST", "/api/metadata/lookup", Some(ask)).await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert!(["sure", "review", "none"].contains(&found["decision"].as_str().unwrap()), "{found}");
    let first = &found["candidates"][0];
    assert_eq!((first["tracks_agreeing"].clone(), first["tracks_compared"].clone()), (json!(1), json!(1)), "{found}");
    assert!(first["verdict"].is_string() && first["why"].is_string(), "{found}");

    // A typed query: candidates, not judged.
    let typed = json!({"source": "musicbrainz", "query": {"kind": "release", "title": "Untrue", "artist": "Burial"}});
    let (status, found) = call(&app, "POST", "/api/metadata/lookup", Some(typed)).await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!((found["decision"].clone(), found["candidates"][0]["verdict"].clone()), (Value::Null, Value::Null));

    // Refusals: both or neither, an empty query.
    let both = json!({"source": "musicbrainz", "release": release, "query": {"kind": "release", "title": "x"}});
    assert_eq!(call(&app, "POST", "/api/metadata/lookup", Some(both)).await.0, StatusCode::BAD_REQUEST);
    let empty = json!({"source": "musicbrainz", "query": {"kind": "release"}});
    assert_eq!(call(&app, "POST", "/api/metadata/lookup", Some(empty)).await.0, StatusCode::BAD_REQUEST);
}

/// "Use this value": a source's claim becomes the field's manual edit (shown from `user`, the
/// journal names the claim), undone like any edit; claims that aren't there, fields without an
/// edit and callers without curate are refused.
#[tokio::test]
async fn a_claims_value_is_used_and_undone() {
    let w = World::new().await;
    let groups = w.ok("GET", "/api/library/release-groups", &w.guest, None).await;
    let group = groups["items"][0]["id"].as_str().unwrap().to_owned();
    let gp = w.ok("GET", &format!("/api/library/release-groups/{group}"), &w.guest, None).await;
    let edition = gp["default"]["rule_pick"].as_str().unwrap().to_owned();
    let sources = format!("/api/metadata/release/{edition}/sources");
    let date =
        |v: &Value| v["fields"].as_array().unwrap().iter().find(|f| f["field"] == json!("date")).cloned().unwrap();

    let before = date(&w.ok("GET", &sources, &w.guest, None).await);
    let claim = before["claims"][0].clone();
    let (source, value) = (claim["source"].as_str().unwrap().to_owned(), claim["value"].as_str().unwrap().to_owned());
    let use_ = format!("/api/metadata/release/{edition}/fields/date/use");
    let body = json!({"source": source, "value": value});

    let (status, _) = w.call("POST", &use_, &w.guest, Some(body.clone())).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "using a value is curation");
    let after = w.ok("POST", &use_, &w.owner, Some(body.clone())).await;
    assert_eq!(date(&after)["shown_from"], json!("user"), "{after}");
    let history = w.ok("GET", "/api/history?limit=1", &w.owner, None).await;
    let event = &history["items"][0];
    assert!(
        event["evidence"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e == &json!({"kind": "claim", "source": source, "value": value})),
        "the journal names the claim: {event}"
    );
    w.ok("POST", &format!("/api/history/{}/undo", event["id"].as_str().unwrap()), &w.owner, None).await;
    let undone = date(&w.ok("GET", &sources, &w.guest, None).await);
    assert_eq!(undone["shown_from"], before["shown_from"], "undo brings the consensus back");

    let refused = [
        ("date", json!({"source": source, "value": "1999"}), StatusCode::NOT_FOUND),
        // A claim the release has, on a field the edit can't take: the claim check comes first.
        ("credit", json!({"source": source, "value": "Burial"}), StatusCode::BAD_REQUEST),
        ("nonsense", body.clone(), StatusCode::BAD_REQUEST),
    ];
    for (field, body, want) in refused {
        let (status, v) =
            w.call("POST", &format!("/api/metadata/release/{edition}/fields/{field}/use"), &w.owner, Some(body)).await;
        assert_eq!(status, want, "{field}: {v}");
    }
}

/// Pages as Discogs would answer them.
#[derive(Debug)]
struct Pages;

impl DiscogsPages for Pages {
    fn page<'a>(&'a self, kind: &'a str, id: u64) -> BoxFuture<'a, Result<Option<DiscogsPage>, MetadataError>> {
        let page = DiscogsPage { at: format!("{kind}/{id}"), title: "Low Water".into(), ..DiscogsPage::default() };
        Box::pin(async move { Ok((id == 7).then_some(page)) })
    }
    fn list<'a>(&'a self, _: &'a str, _: u64, page: u32) -> BoxFuture<'a, Result<Option<DiscogsList>, MetadataError>> {
        Box::pin(async move { Ok(Some(DiscogsList { items: vec![], next: Some(page + 1) })) })
    }
    fn search<'a>(&'a self, words: &'a str, _: u32) -> BoxFuture<'a, Result<DiscogsList, MetadataError>> {
        let row = DiscogsRow { at: "master/7".into(), title: words.to_owned(), note: String::new() };
        Box::pin(async move { Ok(DiscogsList { items: vec![row], next: None }) })
    }
}

#[tokio::test]
async fn discogs_is_read_where_the_server_has_it() {
    let w = World::new().await;
    let (status, _) = w.call("GET", "/api/discogs/master/7", &w.owner, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "no token on this server");

    let (store, dir) = store().await;
    add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("reader").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let key = register_device(&store, user, "phone", DeviceKind::ChorusApp).await.unwrap().api_key.expose().to_owned();
    let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    state.ports = state.ports.with_discogs(Some(Arc::new(Pages)));
    let w = World { app: router(Arc::new(state)), rec: String::new(), owner: key.clone(), guest: key, _dir: dir };
    let page = w.ok("GET", "/api/discogs/master/7", &w.owner, None).await;
    assert_eq!((page["at"].as_str(), page["title"].as_str()), (Some("master/7"), Some("Low Water")));
    assert_eq!(w.call("GET", "/api/discogs/master/8", &w.owner, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.ok("GET", "/api/discogs/artist/1/list?page=2", &w.owner, None).await["next"], json!(3));
    assert_eq!(w.ok("GET", "/api/discogs/search?q=Tide", &w.owner, None).await["items"][0]["title"], json!("Tide"));
    assert_eq!(w.call("GET", "/api/discogs/search?q=%20", &w.owner, None).await.0, StatusCode::BAD_REQUEST);

    // The album's own page says it can be looked for there.
    let groups = w.ok("GET", "/api/library/release-groups", &w.owner, None).await;
    let id = groups["items"][0]["id"].as_str().unwrap();
    let info = w.ok("GET", &format!("/api/library/release-groups/{id}/info"), &w.owner, None).await;
    assert_eq!(info["discogs"], json!("search"));
}
