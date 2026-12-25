//! The native library API over HTTP, with signed stream and cover URLs.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chorus_api::{ApiState, router};
use chorus_auth::{ServerKey, Signer, new_api_key, sign};
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::lyrics::{LyricsKind, LyricsSource, Version};
use chorus_domain::path::LibPath;
use chorus_domain::time::{DurationMs, UnixMs};
use chorus_metadata::lookup::{Record, Stated};
use chorus_metadata::model::{
    EntityKind, Facts, FieldId, LinkMethod, RecordKind, RecordRef, ReleaseField, ReleaseGroupField, Share, Source,
};
use chorus_store::{
    Actor, Decision, EditionFacts, MergeKind, NewLocalFile, SourceLink, Store, StoreOptions, TagArtist, TagFacts,
};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

async fn get(app: &axum::Router, uri: &str, auth: Option<&str>, range: Option<&str>) -> (StatusCode, Vec<u8>) {
    let mut r = Request::get(uri);
    if let Some(a) = auth {
        r = r.header(header::AUTHORIZATION, format!("Bearer {a}"));
    }
    if let Some(x) = range {
        r = r.header(header::RANGE, x);
    }
    let resp = app.clone().oneshot(r.body(Body::empty()).unwrap()).await.unwrap();
    let st = resp.status();
    (st, resp.into_body().collect().await.unwrap().to_bytes().to_vec())
}

/// The one file of the library: Caribou, Swim, 01 Odessa.
fn odessa() -> NewLocalFile {
    let a = vec![TagArtist { name: "Caribou".into(), join: String::new(), mbid: None }];
    NewLocalFile {
        path: LibPath::existing("Sync/Caribou/Swim/01.opus").unwrap(),
        codec: Codec::Opus,
        size: 2048,
        mtime: UnixMs(1),
        duration: Some(DurationMs(305_000)),
        bitrate_kbps: Some(160),
        sample_rate: None,
        channels: None,
        has_lrc: false,
        raw_tags: None,
        tags: TagFacts {
            title: "Odessa".into(),
            artists: a.clone(),
            album: "Swim".into(),
            album_artists: a,
            disc: None,
            track: Some(1),
            edition: EditionFacts::dated(2010),
            recording_mbid: None,
            release_mbid: None,
            isrcs: Vec::new(),
            people: Vec::new(),
            genres: vec!["Indietronica".into()],
        },
        explicit: false,
    }
}

#[tokio::test]
async fn browse_then_play_and_cover_through_signed_urls() {
    let dir = tempfile::tempdir().unwrap();
    let lib = dir.path().join("lib");
    std::fs::create_dir_all(lib.join("Sync/Caribou/Swim")).unwrap();
    std::fs::write(lib.join("Sync/Caribou/Swim/01.opus"), vec![3_u8; 2048]).unwrap();
    std::fs::write(lib.join("Sync/Caribou/Swim/cover.jpg"), b"\xff\xd8 jpeg").unwrap();
    let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
    chorus_store::testutil::seed_lib(&store, &lib).await;
    let scan = store.begin_scan(chorus_store::testutil::DIR).await.unwrap();
    let f = odessa();
    let mut tx = store.write().await.unwrap();
    tx.upsert_local_file(&f, scan).await.unwrap();
    let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), false).await.unwrap();
    let k = DeviceKind::ChorusApp;
    let tui = tx.create_device(owner, "tui", k, k.default_scopes(), false).await.unwrap();
    let (key, hash) = new_api_key().unwrap();
    tx.add_api_key(tui, &hash).await.unwrap();
    tx.commit().await.unwrap();

    let state = ApiState {
        search: chorus_services::search::Search::once(store.clone()).await.unwrap(),
        secure_cookies: true,
        ..chorus_api::testutil::state(store.clone(), dir.path())
    };
    let app = router(Arc::new(state));
    let key = key.expose().clone();

    // The API describes itself, publicly, and the served document is the snapshot's source.
    let (st, body) = get(&app, "/api/openapi.json", None, None).await;
    assert_eq!(st, StatusCode::OK);
    let served: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(served, serde_json::to_value(chorus_api::openapi_spec()).unwrap());

    let (st, body) = get(&app, "/api/library/albums?order=name", Some(&key), None).await;
    assert_eq!(st, StatusCode::OK);
    let page: Value = serde_json::from_slice(&body).unwrap();
    let album = &page["items"][0];
    assert_eq!(album["name"], "Swim");
    let album_id = album["id"].as_str().unwrap().to_owned();
    let cover_url = album["cover_url"].as_str().unwrap().to_owned();

    let (_, body) = get(&app, &format!("/api/library/albums/{album_id}"), Some(&key), None).await;
    let page: Value = serde_json::from_slice(&body).unwrap();
    let track = &page["tracks"][0];
    assert_eq!(track["title"], "Odessa");
    let stream_url = track["stream_url"].as_str().unwrap().to_owned();
    assert!(stream_url.starts_with("/stream/") && stream_url.contains("&sig="), "{stream_url}");

    // The URLs work with no credentials at all, and Range works.
    let (st, bytes) = get(&app, &stream_url, None, Some("bytes=0-9")).await;
    assert_eq!((st, bytes.len()), (StatusCode::PARTIAL_CONTENT, 10));
    let (st, bytes) = get(&app, &cover_url, None, None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(bytes.starts_with(b"\xff\xd8"));
    cover_urls_repeat_and_are_kept(&app, &key, &cover_url).await;
    a_playlist_is_pictured_by_its_albums(&app, &key, track["recording"].as_str().unwrap()).await;

    an_album_and_a_playlist_come_as_one_archive(&app, &store, &key, owner, &album_id).await;

    // Tampering with any part of the URL breaks it (another well-formed uuid included).
    let first = stream_url.as_bytes()["/stream/".len()];
    let other_track = stream_url.replacen(
        &format!("/stream/{}", first as char),
        if first == b'f' { "/stream/e" } else { "/stream/f" },
        1,
    );
    assert_eq!(get(&app, &other_track, None, None).await.0, StatusCode::UNAUTHORIZED);
    let mut bad_sig = stream_url.clone();
    let last = bad_sig.pop().unwrap();
    bad_sig.push(if last == '0' { '1' } else { '0' });
    assert_eq!(get(&app, &bad_sig, None, None).await.0, StatusCode::UNAUTHORIZED);
    let expired = stream_url.replace("exp=", "exp=1");
    assert_eq!(get(&app, &expired, None, None).await.0, StatusCode::UNAUTHORIZED);

    a_playlist_has_a_picture(&app, &store, &key, owner, track["recording"].as_str().unwrap()).await;

    signed_url_marks_its_device_seen(&app, &store, dir.path(), owner, &album_id).await;

    keyset_pages_walk_by_id(&app, &key).await;

    a_random_mix_names_its_shuffler_and_seed(&app, &key).await;

    a_genre_lists_its_songs_and_albums(&app, &key).await;

    a_label_lists_its_albums(&app, &store, &key, &album_id).await;
    a_series_lists_its_albums(&app, &store, &key, &album_id).await;

    an_artists_portrait_comes_with_their_information(&app, &store, dir.path(), &key).await;

    a_merged_album_answers_308_to_the_survivor(&app, &store, &key, &f, &album_id).await;

    // Search finds it; revoking the device kills its signed URLs immediately.
    let (_, body) = get(&app, "/api/search?q=odes", Some(&key), None).await;
    let found: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(found["tracks"].as_array().unwrap().len(), 1);
    assert_eq!((found["guessed"].as_bool(), found.get("lyrics")), (Some(false), None));
    search_guesses_and_knows_the_lyrics(&app, &store, &key, track["recording"].as_str().unwrap()).await;
    let mut tx = store.write().await.unwrap();
    tx.revoke_device(tui).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(get(&app, &stream_url, None, None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(get(&app, "/api/library/albums", Some(&key), None).await.0, StatusCode::UNAUTHORIZED);
}

/// A typing mistake is looked past and said to be a guess; a line of the lyrics finds its song.
async fn search_guesses_and_knows_the_lyrics(app: &axum::Router, store: &Store, key: &str, recording: &str) {
    let find = async |q: &str| -> Value {
        let (_, body) = get(app, &format!("/api/search?q={q}"), Some(key), None).await;
        serde_json::from_slice(&body).unwrap()
    };
    let near = find("odezsa").await;
    assert_eq!((near["guessed"].as_bool(), near["tracks"][0]["title"].as_str()), (Some(true), Some("Odessa")));

    let uid = recording.parse::<chorus_domain::id::RecordingUid>().unwrap();
    let song = store.resolve_uid(uid).await.unwrap().id().unwrap();
    let words = "[00:01.00]Taking off tonight\n[00:05.00]The ground is far below";
    let version = Version::from_text(words, LyricsKind::Original, None).unwrap();
    let mut tx = store.write().await.unwrap();
    tx.replace_fetched_lyrics(song, LyricsSource::Lrclib, &[version]).await.unwrap();
    tx.commit().await.unwrap();
    let heard = find("ground%20is%20far").await;
    assert_eq!(heard["tracks"], serde_json::json!([]));
    assert_eq!(heard["lyrics"][0]["line"], "The ground is far below");
    assert_eq!(heard["lyrics"][0]["track"]["title"], "Odessa");
}

/// The files themselves in one ZIP; somebody else's playlist is not there.
async fn an_album_and_a_playlist_come_as_one_archive(
    app: &axum::Router,
    store: &Store,
    key: &str,
    owner: chorus_domain::id::UserId,
    album: &str,
) {
    let mut tx = store.write().await.unwrap();
    let other = tx.create_user(&chorus_domain::user::UserName::parse("other").unwrap(), false).await.unwrap();
    let theirs = tx.create_playlist(other, None, "Theirs").await.unwrap();
    let empty = tx.create_playlist(owner, None, "Empty").await.unwrap();
    tx.commit().await.unwrap();
    let of_album = format!("/api/library/albums/{album}/archive");
    let (status, zip) = get(app, &of_album, Some(key), None).await;
    assert_eq!((status, &zip[..4]), (StatusCode::OK, &b"PK\x03\x04"[..]));
    // Neither names nor songs are compressed: both can be found in the bytes.
    let holds = |what: &[u8]| zip.windows(what.len()).any(|w| w == what);
    assert!(holds(b"Caribou - Swim/01 Odessa.opus") && holds(&[3; 2048]));
    for list in [theirs, empty] {
        let list = store.uid_of(list).await.unwrap().unwrap();
        let (status, _) = get(app, &format!("/api/playlists/{list}/archive"), Some(key), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    assert_eq!(get(app, &of_album, None, None).await.0, StatusCode::UNAUTHORIZED);
}

/// A release merged into another keeps answering: its uuid redirects (308) to the survivor's
/// URL, which serves the album.
async fn a_merged_album_answers_308_to_the_survivor(
    app: &axum::Router,
    store: &Store,
    key: &str,
    f: &NewLocalFile,
    survivor: &str,
) {
    let mut other = f.clone();
    other.path = LibPath::existing("Sync/Caribou/Swim (Deluxe)/01.opus").unwrap();
    other.tags.album = "Swim (Deluxe)".into();
    let scan = store.begin_scan(chorus_store::testutil::DIR).await.unwrap();
    let mut tx = store.write().await.unwrap();
    tx.upsert_local_file(&other, scan).await.unwrap();
    tx.commit().await.unwrap();
    let (_, body) = get(app, "/api/library/albums?order=name", Some(key), None).await;
    let page: Value = serde_json::from_slice(&body).unwrap();
    let deluxe = page["items"].as_array().unwrap().iter().find(|a| a["name"] == "Swim (Deluxe)").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let row = |u: &str| {
        let u = chorus_domain::id::Uid::<chorus_domain::entity::Release>::parse(u).unwrap();
        async move { store.resolve_uid(u).await.unwrap().id().unwrap().raw() }
    };
    let (from, into) = (row(&deluxe).await, row(survivor).await);
    let why = Decision { actor: Actor::Scan, evidence: vec![], confidence: None, scorer: None, features: None };
    let mut tx = store.write().await.unwrap();
    tx.merge(MergeKind::Release, from, into, &why).await.unwrap();
    tx.commit().await.unwrap();

    let req = Request::get(format!("/api/library/albums/{deluxe}?x=1"))
        .header(header::AUTHORIZATION, format!("Bearer {key}"))
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::PERMANENT_REDIRECT);
    let location = resp.headers()[header::LOCATION].to_str().unwrap().to_owned();
    assert_eq!(location, format!("/api/library/albums/{survivor}?x=1"));
    let moved: Value = serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(moved, serde_json::json!({"error": "merged", "into": survivor}), "the survivor's id is in the body too");
    assert_eq!(get(app, &location, Some(key), None).await.0, StatusCode::OK);
    let unknown = chorus_domain::id::Uid::<chorus_domain::entity::Release>::from_u128(0x7e57_0003);
    assert_eq!(get(app, &format!("/api/library/albums/{unknown}"), Some(key), None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        get(app, "/api/library/albums/42", Some(key), None).await.0,
        StatusCode::BAD_REQUEST,
        "row ids are not ids"
    );
}

/// Keyset paging (full copies): storage order from `after`, `next` until the last page; never mixed
/// with offset paging.
async fn keyset_pages_walk_by_id(app: &axum::Router, key: &str) {
    for list in ["artists", "albums", "tracks"] {
        let (st, body) = get(app, &format!("/api/library/{list}?after=0&limit=1"), Some(key), None).await;
        assert_eq!(st, StatusCode::OK, "{list}");
        let page: Value = serde_json::from_slice(&body).unwrap();
        assert!(page["items"][0]["id"].is_string(), "{list}: public ids are uuids");
        let next = page["next"].as_i64().expect("a full page names the next start");
        let (_, body) = get(app, &format!("/api/library/{list}?after={next}&limit=1"), Some(key), None).await;
        let page: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!((page["items"].as_array().unwrap().len(), page.get("next")), (0, None), "{list}: the end");
        let (st, _) = get(app, &format!("/api/library/{list}?after=0&offset=1"), Some(key), None).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{list}: after with offset");
    }
    assert_eq!(get(app, "/api/library/albums?after=0&order=name", Some(key), None).await.0, StatusCode::BAD_REQUEST);
    for (order, status) in [
        ("name", StatusCode::OK),
        ("artist", StatusCode::OK),
        ("newest", StatusCode::OK),
        ("random", StatusCode::BAD_REQUEST),
    ] {
        let answer = get(app, &format!("/api/library/tracks?order={order}"), Some(key), None).await;
        assert_eq!(answer.0, status, "tracks by {order}");
    }
    let (st, body) = get(app, "/api/library/tracks?after=-1", Some(key), None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let refusal: Value = serde_json::from_slice(&body).expect("a malformed query is refused in JSON too");
    assert!(refusal["error"].is_string(), "{refusal}");
    // The orders that are worked out page like the others.
    for order in ["year", "length", "plays", "rating"] {
        for list in ["albums", "tracks"] {
            let read = async |page: &str| -> Vec<Value> {
                let uri = format!("/api/library/{list}?order={order}&{page}");
                let (st, body) = get(app, &uri, Some(key), None).await;
                assert_eq!(st, StatusCode::OK, "{uri}");
                serde_json::from_slice::<Value>(&body).unwrap()["items"].as_array().unwrap().clone()
            };
            let all = read("limit=500").await;
            assert!(!all.is_empty(), "{list} by {order}");
            assert_eq!(read("limit=1").await[0]["id"], all[0]["id"], "{list} by {order}");
            assert_eq!(read("offset=500").await.len(), 0);
        }
    }
    let (_, body) = get(app, "/api/library/tracks?offset=0", Some(key), None).await;
    let page: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!((page["items"][0]["title"].as_str(), page.get("next")), (Some("Odessa"), None), "offset mode");
}

/// G-102, G-247: `info` is empty while no source spoke, then gives a signed portrait URL.
async fn an_artists_portrait_comes_with_their_information(
    app: &axum::Router,
    store: &Store,
    dir: &std::path::Path,
    key: &str,
) {
    let read = |uri: String| async move {
        let (st, body) = get(app, &uri, Some(key), None).await;
        assert_eq!(st, StatusCode::OK, "{uri}");
        serde_json::from_slice::<Value>(&body).unwrap()
    };
    let artist = store.artists_page(1, 0).await.unwrap().remove(0);
    let info = format!("/api/library/artists/{}/info", artist.uid);
    let none = read(info.clone()).await;
    assert!(none["text"].is_null() && none["picture"].is_null(), "{none}");
    assert_eq!(none["links"], serde_json::json!([]));
    let group = read("/api/library/release-groups?limit=1".into()).await["items"][0]["id"].as_str().unwrap().to_owned();
    assert!(read(format!("/api/library/release-groups/{group}/info")).await["text"].is_null());

    let bytes = b"\xff\xd8\xffportrait";
    let art = chorus_services::art::ArtCache::new(dir.join("art-cache"), 1 << 20).unwrap();
    let kept = art.keep(bytes).await.unwrap();
    let picture = chorus_store::NewPicture {
        hash: kept.hash,
        mime: kept.mime,
        size: kept.size,
        page: Some("https://commons.example.org/p".into()),
        credit: Some("Ana".into()),
        licence: None,
    };
    let mut tx = store.write().await.unwrap();
    let of = chorus_store::PictureOf::Artist(artist.id);
    tx.put_picture(of, chorus_domain::source::Source::Wikidata, &picture).await.unwrap();
    tx.commit().await.unwrap();
    let with = read(info).await;
    assert_eq!(with["picture"]["credit"], "Ana");
    let url = with["picture"]["url"].as_str().unwrap();
    assert_eq!(get(app, url, None, None).await, (StatusCode::OK, bytes.to_vec()));
    let unsigned = url.split('?').next().unwrap();
    assert_ne!(get(app, unsigned, None, None).await.0, StatusCode::OK);
}

/// G-245: the genre list, a genre's songs and albums, and a mix of one genre.
async fn a_genre_lists_its_songs_and_albums(app: &axum::Router, key: &str) {
    let read = |uri: String| async move {
        let (st, body) = get(app, &uri, Some(key), None).await;
        assert_eq!(st, StatusCode::OK, "{uri}");
        serde_json::from_slice::<Value>(&body).unwrap()
    };
    let genres = read("/api/genres".into()).await;
    assert_eq!((genres[0]["name"].as_str(), genres[0]["songs"].as_u64()), (Some("Indietronica"), Some(1)));
    let id = genres[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(read(format!("/api/genres/{id}/tracks")).await["items"][0]["title"], "Odessa");
    assert_eq!(read(format!("/api/genres/{id}/albums?limit=1")).await["items"][0]["name"], "Swim");
    let index = read("/api/genres/index".into()).await;
    let one = &index["genres"][0];
    assert_eq!((&one["genre"]["id"], one["tracks"].as_array().map(Vec::len)), (&genres[0]["id"], Some(1)), "{index}");
    let album = &read(format!("/api/genres/{id}/albums")).await["items"][0];
    let path = |url: &Value| url.as_str().and_then(|u| u.split('?').next()).map(str::to_owned);
    assert!(path(&genres[0]["cover_url"]).is_some(), "{genres}");
    assert_eq!(path(&genres[0]["cover_url"]), path(&album["cover_url"]), "a genre shows one of its albums");
    assert_eq!(one["genre"]["cover_url"], Value::Null, "a signature would go stale in what a device keeps");
    let version = index["version"].as_str().unwrap();
    let same = read(format!("/api/genres/index?version={version}")).await;
    assert_eq!((&same["version"], &same["genres"]), (&index["version"], &Value::Null), "nothing new, nothing sent");
    let mix = read(format!("/api/library/random-tracks?genre={id}")).await;
    assert_eq!(mix["items"].as_array().map(Vec::len), Some(1));
    let unknown = chorus_domain::id::GenreUid::from_u128(0x7e57_0009);
    for path in [format!("/api/genres/{unknown}/tracks"), format!("/api/library/random-tracks?genre={unknown}")] {
        assert_eq!(get(app, &path, Some(key), None).await.0, StatusCode::NOT_FOUND, "{path}");
    }
}

/// A source's record of something here, and what it says of it.
async fn says(store: &Store, (entity, id): (EntityKind, i64), reference: RecordRef, stated: Vec<Stated>) {
    let mut tx = store.write().await.unwrap();
    let record = reference.clone();
    tx.link_unjournaled(&SourceLink { entity, id, record, method: LinkMethod::Text, confidence: 0.9 }).await.unwrap();
    let (facts, payload) = (Facts::default(), "{}".into());
    tx.put_record_claims(&Record { reference, facts, tracks: vec![], stated, related: vec![], payload }).await.unwrap();
    tx.commit().await.unwrap();
}

/// G-057: an album names its labels, and each leads to the albums on it, in any spelling.
async fn a_label_lists_its_albums(app: &axum::Router, store: &Store, key: &str, album: &str) {
    let uid = chorus_domain::id::Uid::<chorus_domain::entity::Release>::parse(album).unwrap();
    let id = store.resolve_uid(uid).await.unwrap().id().unwrap().raw();
    let reference = RecordRef::new(Source::Discogs, RecordKind::Release, "7").unwrap();
    let label =
        |value: &str| Stated { field: FieldId::Release(ReleaseField::Label), value: value.into(), share: Share::FULL };
    says(store, (EntityKind::Release, id), reference, vec![label("Quay & Sons"), label("Harbour")]).await;

    let read = |uri: &'static str| async move {
        let (st, body) = get(app, uri, Some(key), None).await;
        assert_eq!(st, StatusCode::OK, "{uri}");
        serde_json::from_slice::<Value>(&body).unwrap()
    };
    let albums = read("/api/library/release-groups").await;
    assert_eq!(albums["items"][0]["labels"], serde_json::json!(["Quay & Sons", "Harbour"]), "{albums}");
    let on = read("/api/labels/albums?name=QUAY%20and%20sons&limit=1").await;
    assert_eq!((&on["items"][0]["id"], &on["limit"]), (&Value::from(album), &Value::from(1)), "{on}");
    for none in ["/api/labels/albums?name=Harbour&offset=1", "/api/labels/albums?name=Harbour%20Records"] {
        assert_eq!(read(none).await["items"], serde_json::json!([]), "{none}");
    }
    assert_eq!(get(app, "/api/labels/albums", Some(key), None).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(get(app, "/api/labels/albums?name=Harbour", None, None).await.0, StatusCode::UNAUTHORIZED);
}

/// G-057: an album names the series it is in, and that leads to the albums of it.
async fn a_series_lists_its_albums(app: &axum::Router, store: &Store, key: &str, album: &str) {
    const SERIES: &str = "0a1b2c3d-d987-4042-ae91-78d6a3267d69";
    let uid = chorus_domain::id::Uid::<chorus_domain::entity::Release>::parse(album).unwrap();
    let release = store.resolve_uid(uid).await.unwrap().id().unwrap();
    let group = store.album_of(release).await.unwrap().unwrap();
    let reference =
        RecordRef::new(Source::MusicBrainz, RecordKind::ReleaseGroup, "b1a9c0e9-d987-4042-ae91-78d6a3267d69").unwrap();
    let stated = Stated {
        field: FieldId::ReleaseGroup(ReleaseGroupField::Series),
        value: format!("The Bootleg Series #5 https://musicbrainz.org/series/{SERIES}"),
        share: Share::FULL,
    };
    says(store, (EntityKind::ReleaseGroup, group.raw()), reference, vec![stated]).await;

    let read = |uri: String| async move {
        let (st, body) = get(app, &uri, Some(key), None).await;
        assert_eq!(st, StatusCode::OK, "{uri}");
        serde_json::from_slice::<Value>(&body).unwrap()
    };
    let groups = read("/api/library/release-groups".into()).await;
    let info = read(format!("/api/library/release-groups/{}/info", groups["items"][0]["id"].as_str().unwrap())).await;
    let named = serde_json::json!([{"id": SERIES, "name": "The Bootleg Series", "number": "5"}]);
    assert_eq!(info["series"], named, "{info}");
    let series = read(format!("/api/series/{SERIES}")).await;
    let one = &series["albums"][0];
    assert_eq!((&series["name"], &one["number"]), (&Value::from("The Bootleg Series"), &Value::from("5")), "{series}");
    assert_eq!(one["album"]["id"], Value::from(album), "{series}");
    assert_eq!(get(app, "/api/series/nothing", Some(key), None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(get(app, &format!("/api/series/{SERIES}"), None, None).await.0, StatusCode::UNAUTHORIZED);
}

/// G-246: a random mix says which shuffler picked it and with what seed; the seed repeats it.
async fn a_random_mix_names_its_shuffler_and_seed(app: &axum::Router, key: &str) {
    let mix = |q: &str| {
        let uri = format!("/api/library/random-tracks{q}");
        async move {
            let (st, body) = get(app, &uri, Some(key), None).await;
            assert_eq!(st, StatusCode::OK, "{uri}");
            serde_json::from_slice::<Value>(&body).unwrap()
        }
    };
    let first = mix("").await;
    assert_eq!((first["algorithm"].as_str(), first["items"][0]["title"].as_str()), (Some("spread"), Some("Odessa")));
    let seed = first["seed"].as_u64().expect("the seed is answered");
    let ids = |m: &Value| m["items"].as_array().unwrap().iter().map(|t| t["id"].clone()).collect::<Vec<_>>();
    let again = mix(&format!("?seed={seed}")).await;
    assert_eq!((again["seed"].as_u64(), ids(&again)), (Some(seed), ids(&first)), "the same seed, the same mix");
    assert_eq!(mix("?from_year=3000").await["items"], serde_json::json!([]));
    // A mix around the song starts with it; an id of nothing has none.
    let item = first["items"][0]["id"].as_str().unwrap();
    let (st, body) = get(app, &format!("/api/library/mix-around?item={item}"), Some(key), None).await;
    let around: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!((st, &ids(&around)[0], around["seed"].is_u64()), (StatusCode::OK, &ids(&first)[0], true));
    let nobody = "/api/library/mix-around?item=0190f3a4-7b2c-7d3e-8f40-123456789abc";
    assert_eq!(get(app, nobody, Some(key), None).await.0, StatusCode::NOT_FOUND);
    // The whole library for a queue: the same order for the same seed, as ids.
    let (st, body) = get(app, &format!("/api/library/shuffled?seed={seed}"), Some(key), None).await;
    let all: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!((st, all["tracks"].as_array().cloned()), (StatusCode::OK, Some(ids(&first))));
}

/// A playlist with one album in it shows that album's cover, by an address that needs no credentials and
/// can't be changed into another playlist's.
async fn a_playlist_is_pictured_by_its_albums(app: &axum::Router, key: &str, song: &str) {
    let post = async |uri: &str, body: Value| {
        let req = Request::post(uri)
            .header(header::AUTHORIZATION, format!("Bearer {key}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert!(resp.status().is_success(), "{uri}: {}", resp.status());
        serde_json::from_slice::<Value>(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap()
    };
    let made = post("/api/playlists", serde_json::json!({"name": "Night"})).await;
    let id = made["id"].as_str().unwrap();
    assert_eq!(made["cover_url"], Value::Null, "nothing in it, nothing to show");
    post(&format!("/api/playlists/{id}/entries"), serde_json::json!({"recordings": [song]})).await;

    let (_, body) = get(app, "/api/playlists", Some(key), None).await;
    let list: Value = serde_json::from_slice(&body).unwrap();
    let url = list["playlists"][0]["cover_url"].as_str().unwrap();
    assert!(url.starts_with(&format!("/cover/playlist/{id}")), "{url}");
    let (st, bytes) = get(app, url, None, None).await;
    assert_eq!((st, &bytes[..2]), (StatusCode::OK, &b"\xff\xd8"[..]), "the album's own cover");
    let (st, _) = get(app, &url.replace(id, "00000000-0000-4000-8000-000000000001"), None, None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
}

/// Asked again, the album gives the same cover URL (a new one per answer made every view fetch
/// every cover again), and the picture may be kept until that URL expires, unasked.
async fn cover_urls_repeat_and_are_kept(app: &axum::Router, key: &str, cover_url: &str) {
    let (_, body) = get(app, "/api/library/albums?order=name", Some(key), None).await;
    let again: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(again["items"][0]["cover_url"].as_str(), Some(cover_url), "the same URL in the next answer");
    let resp = app.clone().oneshot(Request::get(cover_url).body(Body::empty()).unwrap()).await.unwrap();
    let cache = resp.headers()[header::CACHE_CONTROL].to_str().unwrap().to_owned();
    let max_age: u64 = cache
        .split(", ")
        .find_map(|p| p.strip_prefix("max-age="))
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("{cache}"));
    assert!(cache.starts_with("private") && cache.ends_with("immutable"), "{cache}");
    assert!(max_age >= 7 * 24 * 3600 - 5, "kept a week at least: {cache}");
}

/// A list with a matched song names a picture: here its one album's cover. Another address after a change;
/// gone with the list.
async fn a_playlist_has_a_picture(
    app: &axum::Router,
    store: &Store,
    key: &str,
    owner: chorus_domain::id::Id<chorus_domain::entity::User>,
    recording: &str,
) {
    let send = async |method: &str, uri: &str, body: Value| {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {key}"))
            .header(header::CONTENT_TYPE, "application/json");
        let resp = app.clone().oneshot(req.body(Body::from(body.to_string())).unwrap()).await.unwrap();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        serde_json::from_slice::<Value>(&bytes).unwrap_or_default()
    };
    let made = send("POST", "/api/playlists", serde_json::json!({ "name": "Pictured" })).await;
    assert_eq!(made["cover_url"], Value::Null, "nothing in it: {made}");
    let url = format!("/api/playlists/{}", made["id"].as_str().unwrap());
    let songs = serde_json::json!({ "recordings": [recording] });
    let added = send("POST", &format!("{url}/entries"), songs.clone()).await;
    let picture = added["playlist"]["cover_url"].as_str().unwrap().to_owned();
    assert!(picture.starts_with("/cover/playlist/"), "{picture}");
    let (st, bytes) = get(app, &picture, None, None).await;
    assert_eq!((st, bytes.starts_with(b"\xff\xd8")), (StatusCode::OK, true));
    let after = send("POST", &format!("{url}/entries"), songs).await;
    assert_ne!(after["playlist"]["cover_url"], Value::from(picture.clone()), "another one after a change");
    let list = store.playlists(owner).await.unwrap().into_iter().find(|p| p.name == "Pictured").unwrap().id;
    let mut tx = store.write().await.unwrap();
    tx.delete_playlist(owner, list).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(get(app, &picture, None, None).await.0, StatusCode::NOT_FOUND);
}

/// A URL signed for a device that never sent a header (a Cast receiver) marks it seen.
async fn signed_url_marks_its_device_seen(
    app: &axum::Router,
    store: &Store,
    dir: &std::path::Path,
    owner: chorus_domain::id::Id<chorus_domain::entity::User>,
    album_id: &str,
) {
    let k = DeviceKind::ChorusApp;
    let mut tx = store.write().await.unwrap();
    let cast = tx.create_device(owner, "cast", k, k.default_scopes(), false).await.unwrap();
    tx.commit().await.unwrap();
    let cast_row = store.device(cast).await.unwrap().unwrap();
    assert_eq!(cast_row.last_seen_ms, None);
    let exp = UnixMs(i64::MAX / 2);
    let resource = format!("cover/{album_id}");
    let signer = Signer::device(&cast_row);
    let key_file = ServerKey::load_or_create(&dir.join("server.key")).unwrap();
    let url = format!("/{resource}?s={}&exp={}&sig={}", signer.tag(), exp.0, sign(&key_file, &resource, &signer, exp));
    assert_eq!(get(app, &url, None, None).await.0, StatusCode::OK);
    assert!(store.device(cast).await.unwrap().unwrap().last_seen_ms.is_some(), "a signed URL marks its device seen");
}
