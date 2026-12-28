//! Two people with a library each on one server [G-041]: what is in one appears in nothing the other is shown,
//! found by walking the OpenAPI document, so a new operation is looked at the moment it is described.

use std::collections::BTreeSet;
use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_domain::audio::Codec;
use chorus_domain::id::UserId;
use chorus_domain::scope::Scope;
use chorus_domain::user::UserName;
use chorus_services::search::Search;
use chorus_store::testutil::{add_file, artist, file, store_with_lib};
use chorus_store::{NewLocalFile, Store};
use http_body_util::BodyExt as _;
use serde_json::{Value, json};
use tower::ServiceExt as _;

use crate::common::{self, json_of, req};
use crate::scopes;

/// Names nothing else in the answers has.
pub const HERS: &str = "Zephyrine";
pub const BY: &str = "Wexcombe";

pub struct Two {
    app: Router,
    store: Store,
    ben: UserId,
    /// Their device keys.
    pub anns: String,
    pub bens: String,
    /// Cat's, who is a guest: a library that holds nothing.
    pub cats: String,
    dir: tempfile::TempDir,
}

fn song(title: &str, by: &str) -> NewLocalFile {
    let mut f = file(&format!("{by}/{title}.flac"), title, 1, Codec::Flac);
    (f.tags.album, f.tags.artists, f.tags.album_artists) = (format!("{title} LP"), vec![artist(by)], vec![artist(by)]);
    f
}

impl Two {
    /// Ann has [`HERS`] and "Common", Ben "Common" and "Marrow".
    pub async fn new() -> Self {
        let (store, dir) = store_with_lib().await;
        add_file(&store, &song(HERS, BY)).await;
        add_file(&store, &song("Common", "Both")).await;
        let library = store.add_library("Ben's").await.unwrap();
        let mut tx = store.write().await.unwrap();
        let ann = tx.create_user(&UserName::parse("ann").unwrap(), true).await.unwrap();
        let ben = tx.create_user(&UserName::parse("ben").unwrap(), false).await.unwrap();
        assert!(tx.use_library(ben, library).await.unwrap());
        let cat = tx.create_user(&UserName::parse("cat").unwrap(), false).await.unwrap();
        assert!(tx.set_guest(cat, true).await.unwrap());
        let folder = tx.add_dir_of(Some(library), "/libraries/ben", "Ben").await.unwrap();
        tx.commit().await.unwrap();
        let scan = store.begin_scan(folder).await.unwrap();
        let mut tx = store.write().await.unwrap();
        for f in [song("Common", "Both"), song("Marrow", "Dov")] {
            tx.upsert_local_file(&f, scan).await.unwrap();
        }
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();

        let anns = scopes::key(&store, ann, "Ann's phone", Scope::ALL).await;
        let bens = scopes::key(&store, ben, "Ben's phone", Scope::ALL).await;
        let cats = scopes::key(&store, cat, "Cat's phone", Scope::ALL).await;
        let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
        state.search = Search::once(store.clone()).await.unwrap();
        Self { app: router(Arc::new(state)), store, ben, anns, bens, cats, dir }
    }

    pub async fn ask(&self, who: &str, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, String) {
        common::call(&self.app, req(method, uri, who, body.as_ref())).await
    }

    /// Ann's song as she sees it.
    async fn hers(&self) -> Value {
        let (status, text) = self.ask(&self.anns, "GET", "/api/library/tracks", None).await;
        assert_eq!(status, StatusCode::OK, "{text}");
        let all = json_of(&text)["items"].as_array().unwrap().clone();
        all.into_iter().find(|t| t["title"] == HERS).unwrap()
    }
}

pub fn silent(what: &str, text: &str) {
    let text = text.to_lowercase();
    for name in [HERS, BY] {
        assert!(!text.contains(&name.to_lowercase()), "{what} names what only Ann has: {text}");
    }
}

#[tokio::test]
async fn nothing_that_lists_names_what_another_library_has() {
    let t = Two::new().await;
    let spec = serde_json::to_value(chorus_api::openapi_spec()).unwrap();
    for who in [&t.bens, &t.cats] {
        let mut answered = 0;
        for op in scopes::operations(&spec).iter().filter(|op| op.method == "GET" && op.path != "/api/events") {
            let (status, body) = common::call_bytes(&t.app, req("GET", &op.path, who, None)).await;
            silent(&op.path, &String::from_utf8_lossy(&body));
            answered += u32::from(status.is_success());
        }
        assert!(answered > 40, "only {answered} operations answered: does the walk still ask rightly?");
    }
}

/// One song was found, and it says no more than one that streams.
fn streams_alone(tracks: &Value) {
    assert_eq!(tracks.as_array().unwrap().len(), 1, "{tracks}");
    let is = (&tracks[0]["streamed"], &tracks[0]["codec_known"], &tracks[0]["bitrate_kbps"]);
    assert_eq!(is, (&json!("ytmusic"), &json!(false), &Value::Null), "it tells of a file: {tracks}");
}

/// A guest's library is there, and empty; a search finds what plays.
#[tokio::test]
async fn a_guests_library_is_empty() {
    let t = Two::new().await;
    for uri in ["/api/library/tracks", "/api/library/albums", "/api/library/artists"] {
        let (status, text) = t.ask(&t.cats, "GET", uri, None).await;
        assert_eq!((status, &json_of(&text)["items"]), (StatusCode::OK, &json!([])), "{uri}: {text}");
    }
    for q in ["zephyrine", "common", "marrow"] {
        let (status, text) = t.ask(&t.cats, "GET", &format!("/api/search?q={q}"), None).await;
        assert_eq!(status, StatusCode::OK, "{text}");
        streams_alone(&json_of(&text)["tracks"]);
    }
}

#[tokio::test]
async fn a_search_finds_a_song_of_another_library_as_one_that_streams() {
    let t = Two::new().await;
    let found = async |who: &str, q: &str| {
        let (status, text) = t.ask(who, "GET", &format!("/api/search?q={q}"), None).await;
        assert_eq!(status, StatusCode::OK, "{text}");
        json_of(&text)
    };
    for q in ["zephyrine", "wexcombe", "zephirine"] {
        assert_ne!(found(&t.anns, q).await["tracks"], json!([]), "{q}: Ann has it, or this test shows nothing");
        streams_alone(&found(&t.bens, q).await["tracks"]);
    }
    let (_, text) = t.ask(&t.bens, "GET", "/api/search?q=lp&mine=true", None).await;
    silent("a search of one's own library", &text);
    assert!(text.contains("Marrow"), "{text}");
    // The same songs in the same order for everybody: "LP" is in the name of every album.
    let titles = |v: Value| v["tracks"].as_array().unwrap().iter().map(|t| t["title"].clone()).collect::<Vec<_>>();
    let anns = titles(found(&t.anns, "lp").await);
    assert!(anns.len() > 1 && anns == titles(found(&t.bens, "lp").await), "{anns:?}");
    assert_eq!(found(&t.bens, "common").await["tracks"].as_array().unwrap().len(), 1);
}

/// Ann's song opened by its address, as from a link she sent: its page is there, and it lists none of her files.
#[tokio::test]
async fn a_song_of_another_library_has_no_file_to_play() {
    let t = Two::new().await;
    let hers = t.hers().await;
    let (track, song) = (hers["id"].as_str().unwrap(), hers["recording"].as_str().unwrap());
    let (status, copies) = t.ask(&t.bens, "GET", &format!("/api/library/recordings/{song}/copies"), None).await;
    assert!(status == StatusCode::NOT_FOUND || json_of(&copies)["copies"] == json!([]), "{status} {copies}");
    let (_, page) = t.ask(&t.bens, "GET", &format!("/api/library/tracks/{track}"), None).await;
    if let Some(at) = json_of(&page)["stream_url"].as_str() {
        assert_eq!(common::call_bytes(&t.app, req("GET", at, &t.anns, None)).await.0, StatusCode::NOT_FOUND);
    }
}

/// The words anywhere in `v` that are such.
fn words_in(v: &Value, such: fn(&str) -> bool, out: &mut BTreeSet<String>) {
    match v {
        Value::String(s) if such(s) => _ = out.insert(s.clone()),
        Value::Array(all) => all.iter().for_each(|v| words_in(v, such, out)),
        Value::Object(all) => all.values().for_each(|v| words_in(v, such, out)),
        _ => {}
    }
}

/// What an answer holds, up to where it breaks off: an archive of songs whose files aren't there does.
async fn sent(app: &Router, who: &str, uri: &str) -> (StatusCode, Vec<u8>) {
    let answer = app.clone().oneshot(req("GET", uri, who, None)).await.unwrap();
    let (status, mut body, mut all) = (answer.status(), answer.into_body(), Vec::new());
    while let Some(Ok(frame)) = body.frame().await {
        all.extend(frame.into_data().unwrap_or_default());
    }
    (status, all)
}

/// Every address with the ids of what Ann has, also of what both have: Ben may read what a song is called, never where
/// her file of it is, nor what is in it.
#[tokio::test]
async fn a_page_opened_by_its_address_names_no_file_of_another_library() {
    let t = Two::new().await;
    let (_, text) = t.ask(&t.anns, "GET", "/api/library/tracks", None).await;
    let mut ids = BTreeSet::new();
    words_in(&json_of(&text), |s| uuid::Uuid::parse_str(s).is_ok(), &mut ids);
    assert!(ids.len() >= 6, "two songs, their albums and artists: {text}");
    let folder = t.dir.path().to_string_lossy().into_owned();
    let places = [folder, format!("{BY}/{HERS}.flac")];
    // Only her files are there. Ben's own of what both have isn't, so nothing stands in for it.
    let bytes = "what is in Ann's file";
    for place in [format!("{BY}/{HERS}.flac"), "Both/Common.flac".to_owned()] {
        let file = t.dir.path().join("lib").join(place);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }
    let spec = serde_json::to_value(chorus_api::openapi_spec()).unwrap();
    let ops: Vec<String> = scopes::operations(&spec)
        .into_iter()
        .filter(|op| op.method == "GET" && op.path.contains(scopes::NOWHERE) && !op.path.starts_with("/api/admin/"))
        .map(|op| op.path)
        .collect();
    let (mut bens, mut cats, mut anns, mut heard) = (0, 0, 0, BTreeSet::new());
    // The addresses each is given to play songs at.
    let (mut to_play, mut cats_to_play, mut hers_to_play) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    let playable = |text: &str, out: &mut BTreeSet<String>| {
        words_in(&serde_json::from_str(text).unwrap_or_default(), |s| s.starts_with("/stream/"), out);
    };
    for op in &ops {
        for id in &ids {
            let uri = op.replace(scopes::NOWHERE, id);
            let names = async |who: &str| {
                let (status, body) = sent(&t.app, who, &uri).await;
                let text = String::from_utf8_lossy(&body).into_owned();
                (status.is_success(), places.iter().any(|p| text.contains(p.as_str())), text)
            };
            for (who, answers, urls) in [(&t.bens, &mut bens, &mut to_play), (&t.cats, &mut cats, &mut cats_to_play)] {
                let (answered, leaks, text) = names(who).await;
                assert!(!leaks, "{uri} says where Ann's file is: {text}");
                assert!(!text.contains(bytes), "{uri} sends Ann's file: {text}");
                playable(&text, urls);
                *answers += u32::from(answered);
            }
            let (_, told, text) = names(&t.anns).await;
            playable(&text, &mut hers_to_play);
            anns += u32::from(told);
            if text.contains(bytes) {
                heard.insert(op.replace(scopes::NOWHERE, "…"));
            }
        }
    }
    assert!(bens > 20 && cats > 20, "only {bens} and {cats} pages opened: does the walk still ask rightly?");
    assert!(anns > 0, "Ann is told where hers are, or this shows nothing");
    assert!(heard.contains("/api/library/albums/…/archive"), "Ann is sent her files, or this shows nothing: {heard:?}");
    assert!(!to_play.is_empty(), "Ben has a song that Ann has too");
    for uri in &to_play {
        let text = String::from_utf8_lossy(&sent(&t.app, &t.bens, uri).await.1).into_owned();
        assert!(!text.contains(bytes), "{uri} plays Ann's file for Ben");
    }
    let mut played = 0;
    for uri in &hers_to_play {
        played += u32::from(String::from_utf8_lossy(&sent(&t.app, &t.anns, uri).await.1).contains(bytes));
    }
    assert!(played >= 2, "Ann hears her two songs, or this shows nothing: {played} of {}", hers_to_play.len());
}

/// A phone's copy of the library holds its person's music, and what they loved elsewhere.
#[tokio::test]
async fn a_mirror_is_told_of_ones_own_library_and_of_what_one_loved() {
    let t = Two::new().await;
    let hers = t.hers().await;
    let song = hers["recording"].as_str().unwrap();
    let changes = async |since: i64| {
        let (status, text) = t.ask(&t.bens, "GET", &format!("/api/sync?since={since}"), None).await;
        assert_eq!(status, StatusCode::OK, "{text}");
        json_of(&text)
    };
    let about = |page: &Value| -> Vec<Value> {
        let all = page["changes"].as_array().unwrap();
        all.iter().filter(|c| c["entity"] == "recording" && c["id"] == song).cloned().collect()
    };
    let held = async || {
        let (_, text) = t.ask(&t.bens, "GET", "/api/sync/snapshot/recordings", None).await;
        let page = json_of(&text);
        assert_eq!(page["total"], page["items"].as_array().unwrap().len(), "the total is what comes");
        page["items"].as_array().unwrap().iter().any(|r| r["id"] == song)
    };
    let fetched = async || {
        let r = axum::http::Request::builder()
            .uri(format!("/api/library/recordings/{song}"))
            .header(axum::http::header::AUTHORIZATION, format!("Bearer {}", t.bens))
            .header(chorus_wire::sync::KEEPS, "1");
        common::call(&t.app, r.body(axum::body::Body::empty()).unwrap()).await.0
    };

    let first = changes(0).await;
    assert!(about(&first).iter().all(|c| c["away"] == true), "{first}");
    assert!(!held().await);
    assert_eq!(fetched().await, StatusCode::NOT_FOUND);

    let loved = t.ask(&t.bens, "PUT", &format!("/api/likes/{song}"), Some(json!({"feeling": "love"}))).await;
    assert!(loved.0.is_success(), "{loved:?}");
    let then = changes(first["cursor"].as_i64().unwrap()).await;
    let now = about(&then);
    assert!(!now.is_empty() && now.iter().all(|c| c.get("away").is_none()), "{then}");
    assert!(held().await);
    assert_eq!(fetched().await, StatusCode::OK);
}

/// Somebody given another library copies everything afresh.
#[tokio::test]
async fn another_library_is_another_shape() {
    let t = Two::new().await;
    let sees = async || {
        let (_, text) = t.ask(&t.bens, "GET", "/api/sync?since=0", None).await;
        json_of(&text)["shapes"]["sees"].as_u64().unwrap()
    };
    let before = sees().await;
    let first = t.store.libraries().await.unwrap()[0].id;
    let mut tx = t.store.write().await.unwrap();
    assert!(tx.use_library(t.ben, first).await.unwrap());
    tx.commit().await.unwrap();
    assert_ne!(sees().await, before);
}

/// An administrator makes a library, gives it to somebody, and can't take it away while they have it.
#[tokio::test]
async fn a_library_is_made_given_and_taken_away() {
    let t = Two::new().await;
    // Beside the server's first folder, not in it.
    let beside = tempfile::tempdir().unwrap();
    let home = beside.path().canonicalize().unwrap();
    let ask = async |method: &str, uri: &str, body: Option<Value>| t.ask(&t.anns, method, uri, body).await;
    let (status, body) = ask("GET", "/api/admin/libraries", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let all = json_of(&body);
    let (anns, bens) = (&all["libraries"][0], &all["libraries"][1]);
    assert_eq!((&anns["files"], &bens["files"]), (&json!(2), &json!(2)), "{all}");
    assert_eq!(bens["people"].as_array().unwrap().len(), 1, "{all}");
    let (first, bens, ben) = (anns["id"].clone(), bens["id"].as_str().unwrap().to_owned(), bens["people"][0].clone());
    let limit = async |id: &str, bytes: u64| {
        ask("PATCH", &format!("/api/admin/libraries/{id}"), Some(json!({"space_limit": bytes}))).await
    };
    let (status, body) = limit(&bens, 5_000_000_000).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(json_of(&body)["libraries"][1]["space_limit"], json!(5_000_000_000_u64), "{body}");
    assert_eq!(json_of(&limit(&bens, 0).await.1)["libraries"][1]["space_limit"], Value::Null, "0 takes it away");
    assert_eq!(limit(first.as_str().unwrap(), 1).await.0, StatusCode::BAD_REQUEST, "the first one has none");

    let (status, body) = ask("DELETE", &format!("/api/admin/libraries/{bens}"), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "Ben has it: {body}");
    let inside = json!({"name": "New", "path": "/libraries/ben/new"});
    assert_eq!(ask("POST", "/api/admin/libraries", Some(inside)).await.0, StatusCode::BAD_REQUEST);
    let new = json!({"name": "New", "path": home.join("new"), "person": ben});
    let (status, body) = ask("POST", "/api/admin/libraries", Some(new)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(json_of(&body)["libraries"][2]["people"], json!([ben]), "{body}");
    assert!(home.join("new").is_dir());
    let nested = json!({"name": "Nested", "path": home.join("new/below")});
    assert_eq!(ask("POST", "/api/admin/libraries", Some(nested)).await.0, StatusCode::BAD_REQUEST);
    assert!(!home.join("new/below").exists(), "a folder made for nothing goes again");

    let (status, body) = ask("DELETE", &format!("/api/admin/libraries/{bens}"), None).await;
    assert_eq!(status, StatusCode::OK, "nobody has it now: {body}");
    assert_eq!(json_of(&body)["libraries"].as_array().unwrap().len(), 2, "{body}");
    let first = json_of(&body)["libraries"][0]["id"].clone();
    let back = format!("/api/admin/users/{}/library", ben.as_str().unwrap());
    assert_eq!(ask("PUT", &back, Some(json!({"library": first}))).await.0, StatusCode::NO_CONTENT);
    assert_eq!(t.ask(&t.bens, "GET", "/api/admin/libraries", None).await.0, StatusCode::FORBIDDEN);
}

/// An administrator gives somebody songs; nobody else chooses a library.
#[tokio::test]
async fn an_administrator_puts_songs_into_anothers_library() {
    let t = Two::new().await;
    let libraries = json_of(&t.ask(&t.anns, "GET", "/api/admin/libraries", None).await.1)["libraries"].clone();
    let (anns, bens) = (&libraries[0]["id"], &libraries[1]["id"]);
    let hers = t.hers().await["recording"].clone();
    let into = |library: &Value| Some(json!({"recordings": [hers], "library": library}));
    let waiting = async |who: &str, library: &Value| {
        let (status, body) = t.ask(who, "POST", "/api/downloads", into(library)).await;
        (status, json_of(&body)["waiting"].clone())
    };
    assert_eq!(waiting(&t.bens, bens).await.0, StatusCode::FORBIDDEN);
    assert_eq!(waiting(&t.anns, anns).await, (StatusCode::OK, json!(0)), "it is there");
    assert_eq!(waiting(&t.anns, bens).await, (StatusCode::OK, json!(1)));
    let list = async |who: &str| json_of(&t.ask(who, "GET", "/api/downloads", None).await.1)["items"].clone();
    assert_eq!(list(&t.bens).await.as_array().unwrap().len(), 1, "it is on its way to his");
    assert_eq!(list(&t.anns).await, json!([]));
}

/// An administrator moves songs into somebody's library and sees the log of it; whose library it went to is told of no
/// other's files, and may not take it back.
#[tokio::test]
async fn an_administrator_alone_moves_songs_between_libraries() {
    let t = Two::new().await;
    let libraries = json_of(&t.ask(&t.anns, "GET", "/api/admin/libraries", None).await.1)["libraries"].clone();
    let hers = t.hers().await["recording"].clone();
    let body = Some(json!({"of": [{"kind": "recording", "id": hers}], "library": libraries[1]["id"]}));
    let mut tx = t.store.write().await.unwrap();
    assert!(tx.set_curator(t.ben, true).await.unwrap());
    tx.commit().await.unwrap();
    assert_eq!(t.ask(&t.bens, "POST", "/api/moves", body.clone()).await.0, StatusCode::FORBIDDEN);
    let (status, plan) = t.ask(&t.anns, "POST", "/api/moves", body).await;
    assert_eq!((status, &json_of(&plan)["into"]), (StatusCode::CREATED, &json!("Ben's")), "{plan}");
    let at = format!("/api/moves/{}", json_of(&plan)["id"].as_str().unwrap());
    let (status, page) = t.ask(&t.anns, "GET", &at, None).await;
    assert_eq!((status, json_of(&page)["files"].as_array().unwrap().len()), (StatusCode::OK, 1), "{page}");
    assert_eq!(t.ask(&t.bens, "GET", &at, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(t.ask(&t.bens, "POST", &format!("{at}/undo"), None).await.0, StatusCode::NOT_FOUND);
}

/// Who has a library of their own adds to it without a right to change what everybody sees.
#[tokio::test]
async fn one_adds_to_ones_own_library_only() {
    let t = Two::new().await;
    let me = json_of(&t.ask(&t.bens, "GET", "/api/me", None).await.1);
    assert_eq!((&me["adds"], &me["curate"]), (&json!(true), &json!(false)), "{me}");
    let hers = json!({"recordings": [t.hers().await["recording"]]});
    let (status, body) = t.ask(&t.bens, "POST", "/api/downloads", Some(hers)).await;
    assert_eq!((status, &json_of(&body)["waiting"]), (StatusCode::OK, &json!(1)), "only Ann has its file: {body}");
    let list = async |who: &str| json_of(&t.ask(who, "GET", "/api/downloads", None).await.1)["items"].clone();
    assert_eq!(list(&t.bens).await.as_array().unwrap().len(), 1);
    assert_eq!(list(&t.anns).await, json!([]), "his list is his");

    let mut tx = t.store.write().await.unwrap();
    assert!(tx.use_library(t.ben, chorus_domain::id::Id::from_raw(1)).await.unwrap());
    tx.commit().await.unwrap();
    assert_eq!(t.ask(&t.bens, "GET", "/api/downloads", None).await.0, StatusCode::FORBIDDEN, "it is Ann's again");
}

/// Whom an administrator adds has a library of their own the moment they come: a folder of their name, nothing of
/// anybody else's in it, and they may save files there. Where the folder can't be made the administrator hears why, and
/// they see no other library meanwhile.
#[tokio::test]
async fn a_new_person_gets_a_library_of_their_own() {
    let t = Two::new().await;
    let home = t.dir.path().canonicalize().unwrap().join("libraries");
    let add = async |name: &str| {
        let (status, text) = t.ask(&t.anns, "POST", "/api/admin/users", Some(json!({"name": name}))).await;
        assert_eq!(status, StatusCode::CREATED, "{text}");
        let id = t.store.user_by_name(name).await.unwrap().unwrap().id;
        common::session(&t.store, id).await
    };
    let problem = async || json_of(&t.ask(&t.anns, "GET", "/api/admin/libraries", None).await.1)["problem"].clone();
    let me = async |who: &str| json_of(&t.ask(who, "GET", "/api/me", None).await.1);

    // A file where the folder should be.
    std::fs::write(&home, "").unwrap();
    let eve = add("eve").await;
    assert_eq!((&me(&eve).await["standing"], &me(&eve).await["adds"]), (&json!("member"), &json!(false)));
    let (_, text) = t.ask(&eve, "GET", "/api/library/tracks", None).await;
    assert_eq!(json_of(&text)["items"], json!([]), "not Ann's");
    assert!(problem().await.as_str().unwrap().starts_with("eve: "), "{}", problem().await);

    std::fs::remove_file(&home).unwrap();
    let dan = add("dan").await;
    assert!(!home.join("dan").exists(), "made when they come");
    assert_eq!(me(&dan).await["adds"], json!(true));
    assert!(home.join("dan").is_dir());
    let (_, text) = t.ask(&dan, "GET", "/api/library/tracks", None).await;
    assert_eq!(json_of(&text)["items"], json!([]));
    let id = t.store.user_by_name("dan").await.unwrap().unwrap().uid;
    let all = json_of(&t.ask(&t.anns, "GET", "/api/admin/libraries", None).await.1);
    let his: Vec<_> = all["libraries"].as_array().unwrap().iter().filter(|l| l["people"] == json!([id])).collect();
    assert_eq!((his.len(), &his[0]["name"]), (1, &json!("dan")), "{all}");
    assert_eq!(his[0]["folders"], json!([home.join("dan")]));
}
