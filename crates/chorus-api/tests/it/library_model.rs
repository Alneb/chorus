//! The library model over the native API (docs/design/API-LIBRARY-MODEL.md): release groups with
//! their editions and the default's reason, an edition's media, a recording with its copies and
//! the copy stream, artist profiles; merged-away uuids answer 308, hidden rows 404, and a key
//! without the `library` scope is refused.

use crate::common;
use std::sync::Arc;

use axum::Router;
use axum::http::{StatusCode, header};
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_auth::register_device;
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::id::{Mbid, Uid};
use chorus_domain::time::DurationMs;
use chorus_store::testutil::{file, store_with_lib as store};
use chorus_store::{Actor, Decision, FilePart, HasUid, MergeKind, NewLocalFile, Store};
use common::req;
use serde_json::Value;
use tower::ServiceExt;

const GROUP_MBID: &str = "6f0d7d8f-1111-4222-8333-944455566677";

/// "Untrue" in two editions (a 3-track lossy deluxe and a 1-track lossless original, one group by
/// MusicBrainz id), plus "Kindred" on its own; an app key and a scrobbler key (no `library`).
struct World {
    app: Router,
    store: Store,
    key: String,
    scrobbler: String,
    dir: tempfile::TempDir,
}

fn deluxe(n: u32) -> NewLocalFile {
    let mut f = file(&format!("Sync/YT/Burial/Untrue Deluxe/{n}.opus"), &format!("Song {n}"), n, Codec::Opus);
    f.tags.album = "Untrue (Deluxe)".into();
    f.tags.edition.group_mbid = Some(Mbid::parse(GROUP_MBID).unwrap());
    f
}

fn original() -> NewLocalFile {
    let mut f = file("ORIGINALS/Burial/Untrue/1.flac", "Song 1", 1, Codec::Flac);
    f.tags.edition.group_mbid = Some(Mbid::parse(GROUP_MBID).unwrap());
    f
}

/// A lossless second copy of the deluxe Song 1, beside its Opus.
fn deluxe_flac() -> NewLocalFile {
    let mut f = deluxe(1);
    f.path = chorus_domain::path::LibPath::existing("Sync/YT/Burial/Untrue Deluxe/1.flac").unwrap();
    f.codec = Codec::Flac;
    f.bitrate_kbps = Some(900);
    f
}

fn kindred() -> NewLocalFile {
    let mut f = file("YTMusic/Burial/Kindred/1.opus", "Kindred", 1, Codec::Opus);
    f.tags.album = "Kindred".into();
    f
}

impl World {
    async fn new() -> Self {
        let (store, dir) = store().await;
        let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
        // The lossless file exists on disk, so its copy streams.
        let flac = dir.path().join("lib").join(deluxe_flac().path.as_path());
        std::fs::create_dir_all(flac.parent().unwrap()).unwrap();
        std::fs::write(&flac, vec![7_u8; 1000]).unwrap();
        let w = Self { app, store, key: String::new(), scrobbler: String::new(), dir };
        w.scan(&[deluxe(1), deluxe(2), deluxe(3), original(), kindred()]).await;
        let mut tx = w.store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        let key =
            async |name, kind| register_device(&w.store, owner, name, kind).await.unwrap().api_key.expose().to_owned();
        let (key, scrobbler) = (key("phone", DeviceKind::ChorusApp).await, key("pano", DeviceKind::Scrobbler).await);
        Self { key, scrobbler, ..w }
    }

    /// A person hides a song.
    async fn hide(&self, recording: &str) {
        let uid = Uid::<chorus_domain::entity::Recording>::parse(recording).unwrap();
        let id = self.store.resolve_uid(uid).await.unwrap().id().unwrap();
        let mut tx = self.store.write().await.unwrap();
        tx.edit(&chorus_store::Edit::HideRecording(id, true), &chorus_store::Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
    }

    /// One full scan of exactly `files`: what isn't listed goes missing, then the library settles.
    async fn scan(&self, files: &[NewLocalFile]) {
        let scan = self.store.begin_scan(chorus_store::testutil::DIR).await.unwrap();
        let mut tx = self.store.write().await.unwrap();
        for f in files {
            tx.upsert_local_file(f, scan).await.unwrap();
        }
        tx.mark_missing(scan).await.unwrap();
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();
    }

    async fn get_as(&self, uri: &str, key: &str) -> (StatusCode, Value) {
        let (status, text) = common::call(&self.app, req("GET", uri, key, None)).await;
        (status, if text.is_empty() { Value::Null } else { serde_json::from_str(&text).unwrap_or(Value::String(text)) })
    }

    async fn get(&self, uri: &str) -> (StatusCode, Value) {
        self.get_as(uri, &self.key).await
    }

    async fn ok(&self, uri: &str) -> Value {
        let (status, body) = self.get(uri).await;
        assert_eq!(status, StatusCode::OK, "{uri}: {body}");
        body
    }

    /// The release group whose title (its default edition's) starts with `title`.
    async fn group(&self, title: &str) -> Value {
        let page = self.ok("/api/library/release-groups").await;
        let starts = |g: &&Value| g["title"].as_str().unwrap().starts_with(title);
        page["items"].as_array().unwrap().iter().find(starts).unwrap().clone()
    }

    async fn merge<T: HasUid>(&self, kind: MergeKind, from: &str, into: &str) {
        let row =
            async |u: &str| self.store.resolve_uid(Uid::<T>::parse(u).unwrap()).await.unwrap().id().unwrap().raw();
        let (from, into) = (row(from).await, row(into).await);
        let why = Decision { actor: Actor::Scan, evidence: vec![], confidence: None, scorer: None, features: None };
        let mut tx = self.store.write().await.unwrap();
        tx.merge(kind, from, into, &why).await.unwrap();
        tx.commit().await.unwrap();
    }

    /// `uri` answers 308 to `to` (query kept), and the survivor answers 200.
    async fn redirects(&self, uri: &str, to: &str) {
        let resp = self.app.clone().oneshot(req("GET", &format!("{uri}?x=1"), &self.key, None)).await.unwrap();
        assert_eq!(resp.status(), StatusCode::PERMANENT_REDIRECT, "{uri}");
        assert_eq!(resp.headers()[header::LOCATION].to_str().unwrap(), format!("{to}?x=1"));
        self.ok(to).await;
    }
}

fn strs<'a>(v: &'a Value, field: &str) -> Vec<&'a str> {
    v.as_array().unwrap().iter().map(|x| x[field].as_str().unwrap()).collect()
}

#[tokio::test]
async fn a_group_shows_its_editions_and_why_the_default_was_picked() {
    let w = World::new().await;
    let list = w.ok("/api/library/release-groups?limit=10").await;
    assert_eq!(strs(&list["items"], "title"), ["Kindred", "Untrue"], "by title");
    let keyset = w.ok("/api/library/release-groups?after=0&limit=1").await;
    assert_eq!((keyset["items"].as_array().unwrap().len(), keyset["next"].is_i64()), (1, true));
    let (status, _) = w.get("/api/library/release-groups?order=name").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "groups have one order");

    let untrue = w.group("Untrue").await;
    assert_eq!((untrue["editions"].as_u64(), untrue["credit"][0]["credited_as"].as_str()), (Some(2), Some("Burial")));
    assert!(untrue["cover_url"].as_str().unwrap().contains("&sig="), "an app key may stream");
    let page = w.ok(&format!("/api/library/release-groups/{}", untrue["id"].as_str().unwrap())).await;
    assert_eq!(strs(&page["editions"], "title"), ["Untrue (Deluxe)", "Untrue"], "oldest first");
    // Lossless beats the bigger deluxe edition; the rule's pick is the stored default.
    assert_eq!(page["default"]["reason"], "owned_lossless");
    assert_eq!(page["default"]["edition"], page["default"]["rule_pick"]);
    let original = page["editions"].as_array().unwrap().iter().find(|e| e["title"] == "Untrue").unwrap();
    assert_eq!(page["default"]["edition"], original["id"]);
    assert_eq!(original["rank"]["owned_lossless"], true);

    let deluxe_id = page["editions"][0]["id"].as_str().unwrap();
    let edition = w.ok(&format!("/api/library/releases/{deluxe_id}")).await;
    assert_eq!(edition["edition"]["group"], untrue["id"]);
    let tracks = &edition["media"][0]["tracks"];
    assert_eq!(strs(tracks, "title"), ["Song 1", "Song 2", "Song 3"]);
    assert!(tracks[0]["stream_url"].as_str().unwrap().starts_with("/stream/"));
}

#[tokio::test]
async fn a_recordings_copies_are_the_format_selector_and_each_streams() {
    let w = World::new().await;
    w.scan(&[deluxe(1), deluxe_flac(), deluxe(2), deluxe(3), original(), kindred()]).await;
    let rec = edition_recording(&w, "Song 1").await;

    let page = w.ok(&format!("/api/library/recordings/{rec}")).await;
    assert_eq!((page["title"].as_str(), page["credit"][0]["name"].as_str()), (Some("Song 1"), Some("Burial")));
    let appearances = page["appearances"].as_array().unwrap();
    assert_eq!(appearances.len(), 1, "the original's Song 1 is another recording until A3 merges them");
    assert_eq!(appearances[0]["edition_title"], "Untrue (Deluxe)");
    assert_eq!(page["roles"], Value::Array(vec![]), "nothing writes roles yet");

    let list = w.ok(&format!("/api/library/recordings/{rec}/copies")).await;
    assert_eq!(list["recording"], rec.as_str());
    let copies = list["copies"].as_array().unwrap();
    assert_eq!(strs(&list["copies"], "codec"), ["flac", "opus"], "best first");
    assert_eq!((copies[0]["lossless"].as_bool(), copies[0]["plays_by_default"].as_bool()), (Some(true), Some(true)));
    assert_eq!((copies[0]["kind"].as_str(), copies[0]["status"].as_str()), (Some("local"), Some("present")));
    assert!(copies[0]["provenance"].is_string() && copies[0]["segment_start_ms"].is_null());
    assert_eq!(copies[0]["path"], "Sync/YT/Burial/Untrue Deluxe/1.flac");
    assert_eq!(copies[0]["found_on_edition"], appearances[0]["edition"]);

    // The chosen copy streams through its own signed URL, Range included; nothing else does.
    let url = copies[0]["stream_url"].as_str().unwrap();
    assert!(url.starts_with(&format!("/stream/copies/{}?", copies[0]["id"].as_str().unwrap())), "{url}");
    let ranged =
        axum::http::Request::get(url).header(header::RANGE, "bytes=0-9").body(axum::body::Body::empty()).unwrap();
    let resp = w.app.clone().oneshot(ranged).await.unwrap();
    assert_eq!(resp.status(), StatusCode::PARTIAL_CONTENT);
    let unsigned = axum::http::Request::get(url.split('?').next().unwrap()).body(axum::body::Body::empty()).unwrap();
    assert_eq!(w.app.clone().oneshot(unsigned).await.unwrap().status(), StatusCode::BAD_REQUEST);
    // A signature is bound to its copy: the other copy's id with this signature is refused.
    let other = url.replace(copies[0]["id"].as_str().unwrap(), copies[1]["id"].as_str().unwrap());
    let forged = axum::http::Request::get(other).body(axum::body::Body::empty()).unwrap();
    assert_eq!(w.app.clone().oneshot(forged).await.unwrap().status(), StatusCode::UNAUTHORIZED);
}

/// The owner's reorganisation (`YTMusic/` on top): a copy names the service its folder says.
#[tokio::test]
async fn a_copy_names_the_service_its_folder_says() {
    let w = World::new().await;
    let kindred = w.group("Kindred").await;
    let edition = w.ok(&format!("/api/library/releases/{}", kindred["default_edition"].as_str().unwrap())).await;
    let rec = edition["media"][0]["tracks"][0]["recording"].as_str().unwrap();
    let list = w.ok(&format!("/api/library/recordings/{rec}/copies")).await;
    let copy = &list["copies"][0];
    assert_eq!((copy["provenance"].as_str(), copy["service"].as_str()), (Some("download"), Some("ytmusic")));
}

#[tokio::test]
async fn an_artist_profile_has_aliases_and_albums() {
    let w = World::new().await;
    let untrue = w.group("Untrue").await;
    let artist = untrue["credit"][0]["artist"].as_str().unwrap();
    let profile = w.ok(&format!("/api/library/artists/{artist}/profile")).await;
    assert_eq!(profile["name"], "Burial");
    assert_eq!(strs(&profile["aliases"], "text"), ["Burial"]);
    assert_eq!(profile["aliases"][0]["primary"], true);
    assert_eq!(profile["relations"], Value::Array(vec![]));
    assert_eq!(profile["groups"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn merged_ids_redirect_and_unknown_or_hidden_ones_are_404() {
    let w = World::new().await;
    let (untrue, kindred_group) = (w.group("Untrue").await, w.group("Kindred").await);
    let (survivor, gone) = (untrue["id"].as_str().unwrap(), kindred_group["id"].as_str().unwrap());
    let edition = w.ok(&format!("/api/library/releases/{}", untrue["default_edition"].as_str().unwrap())).await;
    let song1 = edition["media"][0]["tracks"][0]["recording"].as_str().unwrap().to_owned();
    let kindred_rec = {
        let e = w.ok(&format!("/api/library/releases/{}", kindred_group["default_edition"].as_str().unwrap())).await;
        e["media"][0]["tracks"][0]["recording"].as_str().unwrap().to_owned()
    };

    w.merge::<chorus_domain::entity::ReleaseGroup>(MergeKind::ReleaseGroup, gone, survivor).await;
    w.redirects(&format!("/api/library/release-groups/{gone}"), &format!("/api/library/release-groups/{survivor}"))
        .await;
    w.merge::<chorus_domain::entity::Recording>(MergeKind::Recording, &kindred_rec, &song1).await;
    for tail in ["", "/copies"] {
        w.redirects(
            &format!("/api/library/recordings/{kindred_rec}{tail}"),
            &format!("/api/library/recordings/{song1}{tail}"),
        )
        .await;
    }

    let unknown = Uid::<chorus_domain::entity::Recording>::from_u128(0x7e57_0008);
    assert_eq!(w.get(&format!("/api/library/recordings/{unknown}")).await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.get("/api/library/release-groups/42").await.0, StatusCode::BAD_REQUEST, "row ids are not ids");

    // Song 3 loses its only copy: it keeps its page, as a song nobody owns. Hidden by a person, it
    // reads as absent, copies included.
    let song3 = edition_recording(&w, "Song 3").await;
    w.scan(&[deluxe(1), deluxe(2), original(), kindred()]).await;
    let page = w.ok(&format!("/api/library/recordings/{song3}")).await;
    assert_eq!((page["owned"].as_bool(), page["hidden"].as_bool()), (Some(false), Some(false)));
    w.hide(&song3).await;
    for tail in ["", "/copies"] {
        assert_eq!(w.get(&format!("/api/library/recordings/{song3}{tail}")).await.0, StatusCode::NOT_FOUND, "{tail}");
    }
}

/// The recording of the deluxe track titled `title`.
async fn edition_recording(w: &World, title: &str) -> String {
    let page = w.ok(&format!("/api/library/release-groups/{}", w.group("Untrue").await["id"].as_str().unwrap())).await;
    let deluxe = page["editions"].as_array().unwrap().iter().find(|e| e["title"] == "Untrue (Deluxe)").unwrap();
    let edition = w.ok(&format!("/api/library/releases/{}", deluxe["id"].as_str().unwrap())).await;
    let tracks = edition["media"][0]["tracks"].as_array().unwrap();
    tracks.iter().find(|t| t["title"] == title).unwrap()["recording"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn every_route_needs_the_library_scope() {
    let w = World::new().await;
    let untrue = w.group("Untrue").await;
    let group = untrue["id"].as_str().unwrap();
    let edition = untrue["default_edition"].as_str().unwrap();
    let artist = untrue["credit"][0]["artist"].as_str().unwrap();
    let rec = w.ok(&format!("/api/library/releases/{edition}")).await["media"][0]["tracks"][0]["recording"]
        .as_str()
        .unwrap()
        .to_owned();
    for uri in [
        "/api/library/release-groups".to_owned(),
        format!("/api/library/release-groups/{group}"),
        format!("/api/library/releases/{edition}"),
        format!("/api/library/recordings/{rec}"),
        format!("/api/library/recordings/{rec}/copies"),
        format!("/api/library/recordings/{rec}/lyrics"),
        format!("/api/library/artists/{artist}/profile"),
    ] {
        assert_eq!(w.get_as(&uri, &w.scrobbler).await.0, StatusCode::FORBIDDEN, "{uri}");
        assert_eq!(w.get_as(&uri, "chorus_nope").await.0, StatusCode::UNAUTHORIZED, "{uri}");
    }
}

/// Store a provider's lyrics versions for a recording (by uuid), as the LRCLIB sweep does.
async fn give_lyrics(w: &World, rec: &str, versions: &[(&str, chorus_domain::lyrics::LyricsKind, Option<&str>)]) {
    use chorus_domain::lyrics::{Language, LyricsSource, Version};
    let id = w.store.resolve_uid(Uid::<chorus_domain::entity::Recording>::parse(rec).unwrap()).await.unwrap();
    let versions: Vec<Version> = versions
        .iter()
        .map(|(text, kind, lang)| Version::from_text(text, *kind, lang.and_then(Language::parse)).unwrap())
        .collect();
    let mut tx = w.store.write().await.unwrap();
    tx.replace_fetched_lyrics(id.id().unwrap(), LyricsSource::Lrclib, &versions).await.unwrap();
    tx.commit().await.unwrap();
}

/// `GET /api/library/recordings/{id}/lyrics`: every version, best first (the original before its
/// translation), parsed into timed lines; none is an empty list, not a 404; `library` scope only.
#[tokio::test]
async fn a_recordings_lyrics_are_listed_best_first_and_parsed() {
    use chorus_domain::lyrics::LyricsKind;
    let w = World::new().await;
    let rec = edition_recording(&w, "Song 1").await;
    let uri = format!("/api/library/recordings/{rec}/lyrics");
    assert_eq!(w.ok(&uri).await["versions"], Value::Array(vec![]), "no lyrics yet: an empty list");

    give_lyrics(
        &w,
        &rec,
        &[
            ("[00:01.00]Uno\n[00:02.50]Dos", LyricsKind::Translation, Some("es")),
            ("[offset:500]\n[00:01.00]One\n[00:02.50]Two", LyricsKind::Original, None),
        ],
    )
    .await;
    let list = w.ok(&uri).await;
    assert_eq!(list["recording"], rec.as_str());
    let versions = list["versions"].as_array().unwrap();
    assert_eq!(strs(&list["versions"], "kind"), ["original", "translation"], "the original first");
    assert_eq!((versions[0]["source"].as_str(), versions[1]["language"].as_str()), (Some("lrclib"), Some("es")));
    let content = &versions[0]["content"];
    assert_eq!(content["type"], "synced");
    let lines: Vec<(u64, &str)> = content["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| (l["at_ms"].as_u64().unwrap(), l["text"].as_str().unwrap()))
        .collect();
    assert_eq!(lines, [(500, "One"), (2_000, "Two")], "the text's own [offset:] is applied (positive = sooner)");

    let (status, _) = w.get_as(&uri, &w.scrobbler).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "lyrics are a library read");
}

/// A person moves the lines and picks the version they want: theirs alone, and it outlives a new look-up,
/// which writes the rows again [G-034] [G-093].
#[tokio::test]
async fn a_person_moves_the_words_and_picks_their_version() {
    use chorus_domain::lyrics::LyricsKind;
    let w = World::new().await;
    let rec = edition_recording(&w, "Song 1").await;
    let uri = format!("/api/library/recordings/{rec}/lyrics");
    let texts = [
        ("[00:01.00]Uno\n[00:02.50]Dos", LyricsKind::Translation, Some("es")),
        ("[00:01.00]One\n[00:02.50]Two", LyricsKind::Original, None),
    ];
    give_lyrics(&w, &rec, &texts).await;
    let ids = |list: &Value| strs(&list["versions"], "id").into_iter().map(str::to_owned).collect::<Vec<_>>();
    let said = async |version: &str, offset: i64, first: bool| {
        let body = serde_json::json!({ "version": version, "offset_ms": offset, "first": first });
        let (status, text) = common::call(&w.app, req("PUT", &uri, &w.key, Some(&body))).await;
        (status, serde_json::from_str::<Value>(&text).unwrap_or_default())
    };
    let [original, translation] = <[String; 2]>::try_from(ids(&w.ok(&uri).await)).unwrap();

    let (status, list) = said(&original, -700, false).await;
    assert_eq!((status, &list["versions"][0]["offset_ms"]), (StatusCode::OK, &Value::from(-700)), "{list}");
    let (_, list) = said(&translation, 0, true).await;
    assert_eq!(ids(&list), [translation.clone(), original.clone()], "the chosen one stands first");
    assert_eq!(list["versions"][0]["first"], true);
    assert_eq!(list["versions"][1]["offset_ms"], -700, "and the other keeps its timing");

    give_lyrics(&w, &rec, &texts).await;
    let list = w.ok(&uri).await;
    assert_eq!(strs(&list["versions"], "kind"), ["translation", "original"], "a new look-up changes nothing of it");
    assert_eq!(list["versions"][1]["offset_ms"], -700);

    let [translation, original] = <[String; 2]>::try_from(ids(&list)).unwrap();
    said(&original, 0, true).await;
    let (_, list) = said(&original, 0, false).await;
    assert_eq!(
        strs(&list["versions"], "kind"),
        ["original", "translation"],
        "as it was: nothing chosen, nothing moved"
    );
    assert!(list["versions"].as_array().unwrap().iter().all(|v| v["offset_ms"] == 0 && v["first"].is_null()));
    assert_eq!(said(&translation, 60_001, false).await.0, StatusCode::BAD_REQUEST, "a minute at most");
    assert_eq!(said("no such version", 0, true).await.0, StatusCode::NOT_FOUND);
}

/// What a person writes for a song is theirs alone, stands first until they choose another version, and is
/// never replaced by a look-up [G-093].
#[tokio::test]
async fn a_persons_own_words_stand_first_and_are_theirs_alone() {
    use chorus_domain::lyrics::LyricsKind;
    let w = World::new().await;
    let rec = edition_recording(&w, "Song 1").await;
    let uri = format!("/api/library/recordings/{rec}/lyrics");
    let found = [("[00:01.00]Wun\n[00:02.50]Two", LyricsKind::Original, None)];
    give_lyrics(&w, &rec, &found).await;
    let put = async |uri: &str, body: Value| {
        let (status, text) = common::call(&w.app, req("PUT", uri, &w.key, Some(&body))).await;
        (status, serde_json::from_str::<Value>(&text).unwrap_or_default())
    };
    let own = format!("{uri}/own");
    let write = async |text: Value| put(&own, serde_json::json!({ "text": text })).await;
    let sources = |list: &Value| strs(&list["versions"], "source").into_iter().map(str::to_owned).collect::<Vec<_>>();

    let provider = w.ok(&uri).await["versions"][0]["id"].clone();
    put(&uri, serde_json::json!({ "version": provider, "first": true })).await;
    // Plain, so it would stand behind the timed ones; and another version was chosen before.
    let (status, list) = write("One\nTwo".into()).await;
    assert_eq!((status, sources(&list)), (StatusCode::OK, vec!["user".to_owned(), "lrclib".to_owned()]), "{list}");
    assert_eq!((&list["versions"][0]["first"], &list["versions"][0]["text"]), (&true.into(), &"One\nTwo".into()));
    assert!(list["versions"][1]["text"].is_null(), "only what they wrote is given back as text");

    give_lyrics(&w, &rec, &found).await;
    let id = w.ok(&uri).await["versions"][0]["id"].clone();
    let (_, list) = write("[00:01.00]One\n[00:02.50]Two".into()).await;
    assert_eq!(list["versions"][0]["id"], id, "written again, it is the same version");
    assert_eq!(list["versions"][0]["content"]["type"], "synced");
    let (_, list) = put(&uri, serde_json::json!({ "version": id, "offset_ms": 250, "first": true })).await;
    assert_eq!((&list["versions"][0]["offset_ms"], sources(&list).len()), (&250.into(), 2));

    let provider = list["versions"][1]["id"].clone();
    let (_, list) = put(&uri, serde_json::json!({ "version": provider, "first": true })).await;
    assert_eq!(sources(&list), ["lrclib", "user"], "another one was chosen");

    let other = chorus_domain::id::Id::from_raw(999);
    let id = w.store.resolve_uid(Uid::<chorus_domain::entity::Recording>::parse(&rec).unwrap()).await.unwrap();
    let id = id.id().unwrap();
    assert!(w.store.own_lyrics(other, id).await.unwrap().is_none());

    for nothing in ["", "[ar: nobody]"] {
        assert_eq!(write(nothing.into()).await.0, StatusCode::BAD_REQUEST, "{nothing:?}");
    }
    assert_eq!(write("la ".repeat(40_000).into()).await.0, StatusCode::BAD_REQUEST, "too long");
    let (status, list) = write(Value::Null).await;
    assert_eq!((status, sources(&list)), (StatusCode::OK, vec!["lrclib".to_owned()]), "taken back");
}

/// A song that is part of a longer file [G-060]: its URL gives that part alone, seeking included.
#[tokio::test]
async fn a_part_of_a_file_streams_by_itself() {
    if std::process::Command::new("ffmpeg").arg("-version").output().is_err() {
        eprintln!("skipped: no ffmpeg");
        return;
    }
    let w = World::new().await;
    let at = "CDs/Burial/Album.wav";
    chorus_services::testutil::wav_of(&w.dir.path().join("lib").join(at), 3000);
    let whole = file(at, "Album", 1, Codec::Wav);
    let part = |title: &str, n, start, end| FilePart {
        start: DurationMs(start),
        end,
        duration: Some(DurationMs(1000)),
        tags: file(at, title, n, Codec::Wav).tags,
    };
    let parts = [part("First", 1, 0, Some(DurationMs(1000))), part("Second", 2, 1000, None)];
    let scan = w.store.begin_scan(chorus_store::testutil::DIR).await.unwrap();
    let mut tx = w.store.write().await.unwrap();
    tx.upsert_file_parts(&whole, &parts, scan).await.unwrap();
    tx.settle_library().await.unwrap();
    tx.commit().await.unwrap();

    let second = w.store.tracks_page(100, 0).await.unwrap().into_iter().find(|t| t.title == "Second").unwrap();
    let list = w.ok(&format!("/api/library/recordings/{}/copies", second.recording_uid)).await;
    let copy = &list["copies"][0];
    assert_eq!((copy["segment_start_ms"].as_u64(), copy["segment_end_ms"].is_null()), (Some(1000), true));
    let url = copy["stream_url"].as_str().unwrap();
    let get = async |range: &str| {
        let r = axum::http::Request::get(format!("{url}&format=raw")).header(header::RANGE, range);
        w.app.clone().oneshot(r.body(axum::body::Body::empty()).unwrap()).await.unwrap()
    };
    let resp = get("bytes=0-3").await;
    assert_eq!(resp.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(resp.headers()[header::CONTENT_TYPE], "audio/flac");
    let bytes = axum::body::to_bytes(resp.into_body(), 100).await.unwrap();
    assert_eq!(&bytes[..], b"fLaC");
    assert_eq!(get("bytes=100-").await.status(), StatusCode::PARTIAL_CONTENT);
}
