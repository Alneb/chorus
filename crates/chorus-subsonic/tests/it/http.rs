//! End-to-end: a store with one indexed file, the `/rest` router, real HTTP requests (in process).

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chorus_auth::{Authenticator, ServerKey, app_password};
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::entity::Release;
use chorus_domain::id::Uid;
use chorus_domain::path::LibPath;
use chorus_domain::secret::Secret;
use chorus_domain::time::{DurationMs, UnixMs};
use chorus_services::discover::Discover;
use chorus_services::scrobble::Scrobbles;
use chorus_services::transcode::Transcoder;
use chorus_store::{Actor, Decision, EditionFacts, MergeKind, NewLocalFile, Store, StoreOptions, TagArtist, TagFacts};
use chorus_subsonic::{SubsonicState, router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

/// The router, the temp dir, query auth for a Subsonic-app device, and for a scrobbler device.
async fn fixture() -> (axum::Router, tempfile::TempDir, String, String) {
    let (app, dir, auth, pano, _) = fixture_with_scrobbles().await;
    (app, dir, auth, pano)
}

/// [`fixture`], plus the scrobble service to inspect what was stored.
async fn fixture_with_scrobbles() -> (axum::Router, tempfile::TempDir, String, String, Scrobbles) {
    fixture_over(Discover::none()).await
}

/// [`fixture_with_scrobbles`] on a server with these stream providers.
pub async fn fixture_over(discover: Discover) -> (axum::Router, tempfile::TempDir, String, String, Scrobbles) {
    let dir = tempfile::tempdir().unwrap();
    let lib = dir.path().join("lib");
    std::fs::create_dir_all(lib.join("Sync/Caribou/Swim")).unwrap();
    std::fs::write(lib.join("Sync/Caribou/Swim/01.opus"), vec![7_u8; 4096]).unwrap();
    std::fs::write(lib.join("Sync/Caribou/Swim/cover.png"), b"\x89PNG fake").unwrap();
    let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
    chorus_store::testutil::seed_lib(&store, &lib).await;
    let scan = store.begin_scan(chorus_store::testutil::DIR).await.unwrap();
    let a = vec![TagArtist { name: "Caribou".into(), join: String::new(), mbid: None }];
    let f = NewLocalFile {
        path: LibPath::existing("Sync/Caribou/Swim/01.opus").unwrap(),
        codec: Codec::Opus,
        size: 4096,
        mtime: UnixMs(1),
        duration: Some(DurationMs(305_000)),
        bitrate_kbps: Some(160),
        sample_rate: Some(48_000),
        channels: Some(2),
        has_lrc: false,
        raw_tags: None,
        tags: TagFacts {
            title: "Odessa".into(),
            artists: a.clone(),
            album: "Swim".into(),
            album_artists: a,
            disc: Some(1),
            track: Some(1),
            edition: EditionFacts::dated(2010),
            recording_mbid: None,
            release_mbid: None,
            isrcs: Vec::new(),
            people: Vec::new(),
            genres: vec!["Indietronica".into(), "House".into()],
        },
        explicit: false,
    };
    let mut tx = store.write().await.unwrap();
    tx.upsert_local_file(&f, scan).await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    let app_kind = DeviceKind::SubsonicApp;
    let phone = tx.create_device(user, "phone", app_kind, app_kind.default_scopes(), true).await.unwrap();
    // A scrobbler that (unusually) has legacy login on: it can authenticate but not browse.
    let scrob = DeviceKind::Scrobbler;
    let pano = tx.create_device(user, "pano", scrob, scrob.default_scopes(), true).await.unwrap();
    tx.commit().await.unwrap();

    let key = ServerKey::load_or_create(&dir.path().join("server.key")).unwrap();
    let phone_pw = app_password(&key, &store.device(phone).await.unwrap().unwrap());
    let pano_pw = app_password(&key, &store.device(pano).await.unwrap().unwrap());
    let auth = Authenticator { store: store.clone(), key };
    let transcoder = Transcoder::new("ffmpeg", dir.path().join("cache"), 1 << 20).unwrap();
    let art = chorus_services::art::ArtCache::new(dir.path().join("art-cache"), 1 << 20).unwrap();
    let search = chorus_services::search::Search::once(store.clone()).await.unwrap();
    let scrobbles = Scrobbles::new(store.clone());
    let scans = chorus_services::scans::Scans::new(store.clone());
    let media = (transcoder, art, discover, None);
    let state = Arc::new(SubsonicState::new(store, search, auth, media, scrobbles.clone(), scans));
    let q = |pw: &Secret<String>| format!("u=owner&p={}&v=1.16.1&c=t&f=json", pw.expose());
    (router(state), dir, q(&phone_pw), q(&pano_pw), scrobbles)
}

pub async fn get(app: &axum::Router, uri: &str, range: Option<&str>) -> (StatusCode, Vec<u8>) {
    let mut req = Request::get(uri);
    if let Some(r) = range {
        req = req.header(header::RANGE, r);
    }
    let resp = app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
    let status = resp.status();
    (status, resp.into_body().collect().await.unwrap().to_bytes().to_vec())
}

/// A well-formed song id that names nothing.
const NO_TRACK: &str = "tr-0190f3a4-7b2c-7d3e-8f40-123456789abc";

/// The fixture's song, album and artist ids (public uuids, minted at scan time).
async fn ids(app: &axum::Router, auth: &str) -> (String, String, String) {
    let found = json(app, &format!("/rest/search3?{auth}&query=")).await;
    let song = &found["searchResult3"]["song"][0];
    let id = |k: &str| song[k].as_str().unwrap_or_else(|| panic!("{k} in {found}")).to_owned();
    (id("id"), id("albumId"), id("artistId"))
}

pub async fn json(app: &axum::Router, uri: &str) -> Value {
    let (_, body) = get(app, uri, None).await;
    let v: Value = serde_json::from_slice(&body).unwrap();
    v["subsonic-response"].clone()
}

#[tokio::test]
async fn browse_search_stream_and_cover() {
    let (app, _dir, auth, _) = fixture().await;
    let auth = auth.as_str();
    assert_eq!(json(&app, &format!("/rest/ping.view?{auth}")).await["status"], "ok");
    assert_eq!(json(&app, "/rest/ping?u=owner&p=bad&f=json").await["error"]["code"], 40);

    let albums = json(&app, &format!("/rest/getAlbumList2?{auth}&type=newest")).await;
    let album = &albums["albumList2"]["album"][0];
    assert_eq!(album["name"], "Swim");
    assert_eq!(album["duration"], 305);
    let id = album["id"].as_str().unwrap().to_owned();

    let page = json(&app, &format!("/rest/getAlbum?{auth}&id={id}")).await;
    let song = &page["album"]["song"][0];
    assert_eq!(song["title"], "Odessa");
    assert_eq!(song["contentType"], "audio/ogg");
    let song_id = song["id"].as_str().unwrap().to_owned();

    let all = json(&app, &format!("/rest/search3?{auth}&query=")).await;
    assert_eq!(all["searchResult3"]["song"].as_array().unwrap().len(), 1);

    // The original serves byte ranges.
    let (status, bytes) = get(&app, &format!("/rest/stream?{auth}&id={song_id}&format=raw"), Some("bytes=0-99")).await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(bytes.len(), 100);
    // Saying nothing, a Subsonic app gets the mobile preset (Opus 128, owner, session 010): this
    // 160 kbps Opus file is transcoded, so the range is not honoured.
    let mobile = Request::get(format!("/rest/stream?{auth}&id={song_id}")).header(header::RANGE, "bytes=0-99");
    let resp = app.clone().oneshot(mobile.body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    // The file is no real music, so ffmpeg fails: the stream breaks off, it doesn't end like a whole song.
    assert!(resp.into_body().collect().await.is_err());

    let (status, bytes) = get(&app, &format!("/rest/getCoverArt?{auth}&id={id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(bytes.starts_with(b"\x89PNG"));

    // An album id where a song is expected is "not found", never a different entity.
    assert_eq!(json(&app, &format!("/rest/getSong?{auth}&id={id}")).await["error"]["code"], 70);
    // A method chorus doesn't have.
    let (status, _) = get(&app, &format!("/rest/getVideos?{auth}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn scopes_limit_what_a_device_may_do() {
    let (app, _dir, auth, pano) = fixture().await;
    let (tr, _, _) = ids(&app, &auth).await;
    assert_eq!(json(&app, &format!("/rest/ping?{pano}")).await["status"], "ok");
    let refused = json(&app, &format!("/rest/getArtists?{pano}")).await;
    assert_eq!(refused["error"]["code"], 50, "{refused}");
    assert_eq!(json(&app, &format!("/rest/scrobble?{pano}&id={tr}")).await["status"], "ok");
}

/// `tokenInfo` names the caller; `getUser` reports the device's scopes as Subsonic roles, and
/// only for the caller's own user (G-242, G-250).
#[tokio::test]
async fn token_info_and_get_user_describe_the_calling_device() {
    let (app, _dir, auth, pano) = fixture().await;
    assert_eq!(json(&app, &format!("/rest/tokenInfo?{auth}")).await["tokenInfo"]["username"], "owner");

    let me = json(&app, &format!("/rest/getUser?{auth}&username=owner")).await;
    let user = &me["user"];
    assert_eq!(
        (&user["username"], &user["streamRole"], &user["playlistRole"]),
        (&json!("owner"), &json!(true), &json!(true)),
        "{me}"
    );
    assert_eq!(user["folder"], json!([1]));
    // The scrobbler device may scrobble and nothing else.
    let scrobbler = json(&app, &format!("/rest/getUser?{pano}&username=owner")).await;
    assert_eq!(
        (&scrobbler["user"]["scrobblingEnabled"], &scrobbler["user"]["streamRole"]),
        (&json!(true), &json!(false)),
        "{scrobbler}"
    );

    assert_eq!(json(&app, &format!("/rest/getUser?{auth}&username=bob")).await["error"]["code"], 50);
    // A name is one name in any case, as at sign-in.
    let other_case = json(&app, &format!("/rest/getUser?{auth}&username=Owner")).await;
    assert_eq!(other_case["user"]["username"], "owner", "{other_case}");
    assert_eq!(json(&app, &format!("/rest/getPlaylists?{auth}&username=OWNER")).await["status"], "ok");
    assert_eq!(json(&app, &format!("/rest/getUser?{auth}")).await["error"]["code"], 10);
    // No credentials at all: the dispatcher's one rule for every method (exactly one auth mechanism).
    assert_eq!(json(&app, "/rest/tokenInfo?f=json&v=1.16.1&c=t").await["error"]["code"], 43);
}

/// Everyone is told only to a device with the `admin` scope; the rest see themselves [G-250].
#[tokio::test]
async fn users_are_listed_to_an_admin_device_only() {
    let (app, dir, auth, _, scrobbles) = fixture_with_scrobbles().await;
    let store = scrobbles.store();
    second_user(store, dir.path()).await;
    let alone = json(&app, &format!("/rest/getUsers?{auth}")).await;
    let names = |v: &Value| -> Vec<String> {
        let users = v["users"]["user"].as_array().unwrap();
        users.iter().map(|u| u["username"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(names(&alone), ["owner"], "the owner's own app has no admin scope: {alone}");

    let owner = chorus_domain::id::Id::from_raw(1);
    let admin = [chorus_domain::scope::Scope::Admin];
    let mut tx = store.write().await.unwrap();
    let desk = tx.create_device(owner, "desk", DeviceKind::SubsonicApp, &admin, true).await.unwrap();
    tx.commit().await.unwrap();
    let key = ServerKey::load_or_create(&dir.path().join("server.key")).unwrap();
    let password = app_password(&key, &store.device(desk).await.unwrap().unwrap());
    let auth = format!("u=owner&p={}&v=1.16.1&c=t&f=json", password.expose());
    assert_eq!(names(&json(&app, &format!("/rest/getUsers?{auth}")).await), ["owner", "bob"]);
    let bob = json(&app, &format!("/rest/getUser?{auth}&username=Bob")).await["user"].clone();
    assert_eq!((&bob["streamRole"], &bob["adminRole"]), (&json!(true), &json!(false)), "{bob}");
    assert_eq!(json(&app, &format!("/rest/getUser?{auth}&username=nobody")).await["error"]["code"], 70);
}

/// Scans need `curate`, which no Subsonic app has by default; with it, `startScan` runs the
/// server's scan and `getScanStatus` reports it [G-218].
#[tokio::test]
async fn scans_need_curate_and_report_their_state() {
    let (app, dir, auth, _, scrobbles) = fixture_with_scrobbles().await;
    assert_eq!(json(&app, &format!("/rest/startScan?{auth}")).await["error"]["code"], 50);
    assert_eq!(json(&app, &format!("/rest/getScanStatus?{auth}")).await["error"]["code"], 50);

    let store = scrobbles.store();
    let owner = chorus_domain::id::Id::from_raw(1);
    let curate = [chorus_domain::scope::Scope::Curate];
    let mut tx = store.write().await.unwrap();
    let desk = tx.create_device(owner, "desk", DeviceKind::SubsonicApp, &curate, true).await.unwrap();
    tx.commit().await.unwrap();
    let key = ServerKey::load_or_create(&dir.path().join("server.key")).unwrap();
    let password = app_password(&key, &store.device(desk).await.unwrap().unwrap());
    let auth = format!("u=owner&p={}&v=1.16.1&c=t&f=json", password.expose());

    let started = json(&app, &format!("/rest/startScan?{auth}")).await;
    assert_eq!(started["status"], "ok", "{started}");
    let done = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let s = json(&app, &format!("/rest/getScanStatus?{auth}")).await["scanStatus"].clone();
            if s["scanning"] == json!(false) && s["lastScan"].is_string() {
                break s;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert!(done["count"].is_u64(), "{done}");
}

#[tokio::test]
async fn scrobble_submissions_are_listens_and_now_playing_is_not() {
    let (app, _dir, auth, _, scrobbles) = fixture_with_scrobbles().await;
    let (tr, _, _) = ids(&app, &auth).await;
    let owner = chorus_domain::id::Id::from_raw(1);
    let latest = || scrobbles.store().recent_listens(owner, chorus_store::ListenRange::Latest, 10);
    let t = 1_700_000_000_000_i64;
    assert_eq!(json(&app, &format!("/rest/scrobble?{auth}&id={tr}&submission=false")).await["status"], "ok");
    assert_eq!(latest().await.unwrap().len(), 0);
    assert!(scrobbles.now_playing(owner, chorus_services::scrobble::now()).is_some());
    assert_eq!(json(&app, &format!("/rest/scrobble?{auth}&id={tr}&time={t}")).await["status"], "ok");
    // Symfonium retrying the same submission: still one listen.
    assert_eq!(json(&app, &format!("/rest/scrobble?{auth}&id={tr}&time={}", t + 2_000)).await["status"], "ok");
    let listens = latest().await.unwrap();
    assert_eq!(listens.len(), 1);
    assert_eq!((listens[0].at.0, listens[0].text.title()), (t, "Odessa"));
    assert!(listens[0].recording.is_some(), "a library track is linked at once");
    for order in ["recent", "frequent"] {
        let list = json(&app, &format!("/rest/getAlbumList2?{auth}&type={order}")).await;
        assert_eq!(
            list["albumList2"]["album"].as_array().map(Vec::len),
            Some(1),
            "{order}: only the played album: {list}"
        );
    }
    let missing = json(&app, &format!("/rest/scrobble?{auth}&id={NO_TRACK}")).await;
    assert_eq!(missing["error"]["code"], 70, "{missing}");
    // Review (session 004, night): a `time` in seconds (1970 read as ms) or years ahead is
    // refused, not stored as a listen that both services would refuse.
    for odd in [t / 1000, 9_000_000_000_000] {
        let r = json(&app, &format!("/rest/scrobble?{auth}&id={tr}&time={odd}")).await;
        assert_eq!(r["error"]["code"], 0, "{odd}: {r}");
    }
    assert_eq!(latest().await.unwrap().len(), 1);
    // A song gone from the library is said so, and the play sent after it is kept.
    let later = t + 3_600_000;
    let batch = json(&app, &format!("/rest/scrobble?{auth}&id={NO_TRACK}&time={t}&id={tr}&time={later}")).await;
    assert_eq!(batch["error"]["code"], 70, "{batch}");
    assert_eq!(latest().await.unwrap().len(), 2);
}

/// An app that reports its position: chorus says where it is and counts the listen, unless told not to.
#[tokio::test]
async fn reported_playback_is_now_playing() {
    let (app, _dir, auth, _, scrobbles) = fixture_with_scrobbles().await;
    let (tr, _, _) = ids(&app, &auth).await;
    let owner = chorus_domain::id::Id::from_raw(1);
    let report = |state: &str, at: u32, more: &str| {
        format!("/rest/reportPlayback?{auth}&mediaId={tr}&mediaType=song&positionMs={at}&state={state}{more}")
    };
    let none = json(&app, &format!("/rest/getNowPlaying?{auth}")).await;
    assert_eq!((&none["status"], &none["nowPlaying"]["entry"]), (&"ok".into(), &serde_json::Value::Null));
    assert_eq!(json(&app, &report("starting", 0, "&ignoreScrobble=true")).await["status"], "ok");
    assert_eq!(json(&app, &report("paused", 1_000, "&ignoreScrobble=true&playbackRate=1.5")).await["status"], "ok");
    let now = json(&app, &format!("/rest/getNowPlaying?{auth}")).await;
    let entry = &now["nowPlaying"]["entry"][0];
    assert_eq!((&entry["id"], &entry["state"]), (&tr.as_str().into(), &"paused".into()), "{now}");
    assert_eq!((&entry["positionMs"], &entry["playbackRate"]), (&1_000.into(), &1.5.into()), "{now}");
    assert_eq!(json(&app, &report("stopped", 1_000, "&ignoreScrobble=true")).await["status"], "ok");
    assert!(scrobbles.now_playing(owner, chorus_services::scrobble::now()).is_none());
    assert_eq!(json(&app, &report("humming", 0, "")).await["status"], "failed");
}

/// Folder-mode clients walk the library as directories, with the ID3 calls' ids [G-243].
#[tokio::test]
async fn folders_go_from_letter_to_artist_to_album_to_song() {
    let (app, _dir, auth, pano) = fixture().await;
    let auth = auth.as_str();
    let (song, album, artist) = ids(&app, auth).await;
    json(&app, &format!("/rest/star?{auth}&artistId={artist}")).await;

    let all = json(&app, &format!("/rest/getIndexes?{auth}&musicFolderId=1")).await["indexes"].clone();
    assert_eq!((&all["index"][0]["name"], &all["index"][0]["artist"][0]["id"]), (&json!("C"), &json!(artist)), "{all}");
    let at = all["lastModified"].as_i64().unwrap();
    assert!(at > 0 && all["ignoredArticles"].is_string(), "{all}");
    let same = json(&app, &format!("/rest/getIndexes?{auth}&ifModifiedSince={at}")).await["indexes"].clone();
    assert_eq!((&same["index"], &same["lastModified"]), (&json!([]), &json!(at)), "nothing new");
    let older = json(&app, &format!("/rest/getIndexes?{auth}&ifModifiedSince={}", at - 1)).await;
    assert_eq!(older["indexes"]["index"].as_array().unwrap().len(), 1);

    let dir = json(&app, &format!("/rest/getMusicDirectory?{auth}&id={artist}")).await["directory"].clone();
    assert_eq!((&dir["name"], dir["starred"].is_string()), (&json!("Caribou"), true), "{dir}");
    assert_eq!((&dir["child"][0]["id"], &dir["child"][0]["isDir"]), (&json!(album), &json!(true)), "{dir}");
    let dir = json(&app, &format!("/rest/getMusicDirectory?{auth}&id={album}")).await["directory"].clone();
    assert_eq!((&dir["name"], &dir["parent"]), (&json!("Swim"), &json!(artist)), "{dir}");
    assert_eq!((&dir["child"][0]["id"], &dir["child"][0]["isDir"]), (&json!(song), &json!(false)), "{dir}");

    assert_eq!(json(&app, &format!("/rest/getMusicDirectory?{auth}&id={song}")).await["error"]["code"], 70);
    assert_eq!(json(&app, &format!("/rest/getMusicDirectory?{pano}&id={album}")).await["error"]["code"], 50);
}

#[tokio::test]
async fn the_non_id3_forms_list_albums_as_directories() {
    let (app, _dir, auth, pano) = fixture().await;
    let auth = auth.as_str();
    let (song, album, artist) = ids(&app, auth).await;

    let list = json(&app, &format!("/rest/getAlbumList?{auth}&type=alphabeticalByName")).await;
    let dir = &list["albumList"]["album"][0];
    assert_eq!(dir["id"], album.as_str());
    assert_eq!((dir["isDir"].as_bool(), dir["title"].as_str()), (Some(true), Some("Swim")));
    assert_eq!(dir["parent"], artist.as_str(), "an album's folder is its artist's");
    assert_eq!(dir["songCount"], 1);

    let found = json(&app, &format!("/rest/search2?{auth}&query=swim")).await;
    let r = &found["searchResult2"];
    assert_eq!(r["album"][0]["isDir"], true);
    assert_eq!(r["song"][0]["id"], song.as_str());
    let found = json(&app, &format!("/rest/search2?{auth}&query=caribou")).await;
    assert_eq!(found["searchResult2"]["artist"][0]["id"], artist.as_str());

    // `search` (1.0): `any`, or artist/album/title together; songs only.
    let one = json(&app, &format!("/rest/search?{auth}&any=odessa")).await;
    assert_eq!(one["searchResult"]["match"][0]["id"], song.as_str());
    assert_eq!((one["searchResult"]["offset"].as_u64(), one["searchResult"]["totalHits"].as_u64()), (Some(0), Some(1)));
    let both = json(&app, &format!("/rest/search?{auth}&artist=caribou&title=odessa")).await;
    assert_eq!(both["searchResult"]["match"][0]["id"], song.as_str());
    let none = json(&app, &format!("/rest/search?{auth}&artist=caribou&title=nothing")).await;
    assert!(none["searchResult"]["match"].as_array().is_none_or(Vec::is_empty), "{none}");

    // The scrobbler device can't browse these any more than the ID3 forms.
    for m in ["getAlbumList?type=newest", "search2?query=", "search?any=x"] {
        assert_eq!(json(&app, &format!("/rest/{m}&{pano}")).await["error"]["code"], 50, "{m}");
    }
}

#[tokio::test]
async fn random_songs_come_from_the_library_within_the_years_asked() {
    let (app, _dir, auth, pano) = fixture().await;
    let (song, _, _) = ids(&app, &auth).await;
    let songs = |q: &str| {
        let (app, auth) = (app.clone(), auth.clone());
        let q = q.to_owned();
        async move { json(&app, &format!("/rest/getRandomSongs?{auth}{q}")).await }
    };
    let mix = songs("").await;
    assert_eq!(mix["randomSongs"]["song"][0]["id"], song.as_str(), "{mix}");
    assert_eq!(songs("&fromYear=2010&toYear=2010").await["randomSongs"]["song"].as_array().map(Vec::len), Some(1));
    let later = songs("&fromYear=2011").await;
    assert!(later["randomSongs"]["song"].as_array().is_none_or(Vec::is_empty), "Swim is from 2010: {later}");
    assert_eq!(songs("&genre=house").await["randomSongs"]["song"].as_array().map(Vec::len), Some(1));
    let none = songs("&genre=Rock").await;
    assert_eq!(none["status"], "ok");
    assert!(none["randomSongs"]["song"].as_array().is_none_or(Vec::is_empty), "never another genre's: {none}");
    assert_eq!(songs("&fromYear=soon").await["status"], "failed");
    assert_eq!(json(&app, &format!("/rest/getRandomSongs?{pano}")).await["error"]["code"], 50);
}

/// G-248: songs around an item, and what the user played most of an artist.
#[tokio::test]
async fn similar_and_top_songs_answer() {
    let (app, _dir, auth, pano) = fixture().await;
    let (song, album, artist) = ids(&app, &auth).await;
    for (method, element) in [("getSimilarSongs", "similarSongs"), ("getSimilarSongs2", "similarSongs2")] {
        for id in [&artist, &album] {
            let mix = json(&app, &format!("/rest/{method}?{auth}&id={id}")).await;
            assert_eq!(mix[element]["song"][0]["id"], song.as_str(), "{mix}");
        }
        let own = json(&app, &format!("/rest/{method}?{auth}&id={song}")).await;
        let none = own[element]["song"].as_array().is_none_or(Vec::is_empty);
        assert!(own["status"] == "ok" && none, "a song is not similar to itself: {own}");
        assert_eq!(json(&app, &format!("/rest/{method}?{auth}&id=ar-nobody")).await["error"]["code"], 70);
        assert_eq!(json(&app, &format!("/rest/{method}?{pano}&id={artist}")).await["error"]["code"], 50);
    }
    let top = async |name: &str| json(&app, &format!("/rest/getTopSongs?{auth}&artist={name}")).await;
    for name in ["caribou", "nobody"] {
        let none = top(name).await;
        assert!(none["status"] == "ok" && none["topSongs"]["song"].as_array().is_none_or(Vec::is_empty), "{none}");
    }
    json(&app, &format!("/rest/scrobble?{auth}&id={song}")).await;
    let played = top("Caribou").await;
    assert_eq!(played["topSongs"]["song"][0]["id"], song.as_str(), "{played}");
}

/// G-247: an artist and album no source spoke about still answer, in both encodings.
#[tokio::test]
async fn artist_and_album_info_answer_for_any_id() {
    let (app, _dir, auth, pano) = fixture().await;
    let (song, album, artist) = ids(&app, &auth).await;
    for id in [&artist, &album, &song] {
        let info = json(&app, &format!("/rest/getArtistInfo2?{auth}&id={id}")).await;
        assert!(info["status"] == "ok" && info["artistInfo2"].is_object(), "{info}");
    }
    assert!(json(&app, &format!("/rest/getArtistInfo?{auth}&id={artist}")).await["artistInfo"].is_object());
    for method in ["getAlbumInfo", "getAlbumInfo2"] {
        let info = json(&app, &format!("/rest/{method}?{auth}&id={album}")).await;
        assert!(info["albumInfo"].is_object(), "{info}");
    }
    assert_eq!(json(&app, &format!("/rest/getArtistInfo2?{auth}&id=ar-nobody")).await["error"]["code"], 70);
    assert_eq!(json(&app, &format!("/rest/getArtistInfo2?{pano}&id={artist}")).await["error"]["code"], 50);
    assert_eq!(
        get(&app, &format!("/rest/getCoverArt?{auth}&id={artist}"), None).await.0,
        StatusCode::OK,
        "an error envelope"
    );
}

/// G-245: genres come from the files' tags, under any spelling an app sends.
#[tokio::test]
async fn genres_list_their_songs_and_albums() {
    let (app, _dir, auth, pano) = fixture().await;
    let (song, album, _) = ids(&app, &auth).await;
    let genres = json(&app, &format!("/rest/getGenres?{auth}")).await;
    assert_eq!(
        genres["genres"]["genre"],
        serde_json::json!([
            { "value": "House", "songCount": 1, "albumCount": 1 },
            { "value": "Indietronica", "songCount": 1, "albumCount": 1 },
        ])
    );
    let of = json(&app, &format!("/rest/getSongsByGenre?{auth}&genre=HOUSE")).await;
    assert_eq!(of["songsByGenre"]["song"][0]["id"], song.as_str(), "{of}");
    assert_eq!(of["songsByGenre"]["song"][0]["genres"][0]["name"], "House", "{of}");
    let albums = json(&app, &format!("/rest/getAlbumList2?{auth}&type=byGenre&genre=house")).await;
    assert_eq!(albums["albumList2"]["album"][0]["id"], album.as_str(), "{albums}");
    let none = json(&app, &format!("/rest/getSongsByGenre?{auth}&genre=Polka")).await;
    assert_eq!(none["status"], "ok", "a genre nobody has is an empty list");
    assert_eq!(json(&app, &format!("/rest/getSongsByGenre?{auth}")).await["error"]["code"], 10);
    assert_eq!(json(&app, &format!("/rest/getGenres?{pano}")).await["error"]["code"], 50);
    let (_, xml) = get(&app, &format!("/rest/getGenres?{}", auth.replace("&f=json", "")), None).await;
    let xml = String::from_utf8(xml).unwrap();
    assert!(xml.contains(">House</genre>"), "{xml}");
}

#[tokio::test]
async fn xml_is_the_default_format() {
    let (app, _dir, auth, _) = fixture().await;
    let auth = auth.replace("&f=json", "");
    let (_, body) = get(&app, &format!("/rest/getArtists?{auth}"), None).await;
    let xml = String::from_utf8(body).unwrap();
    assert!(xml.contains(r#"<artist albumCount="1" id="ar-"#) && xml.contains(r#"name="Caribou">"#), "{xml}");
    assert!(xml.starts_with(r#"<?xml version="1.0" encoding="UTF-8"?><subsonic-response"#));
}

#[tokio::test]
async fn stars_are_likes_and_show_on_every_listing() {
    let (app, _dir, auth, pano, scrobbles) = fixture_with_scrobbles().await;
    let (tr, al, ar) = ids(&app, &auth).await;
    let auth = auth.as_str();
    let owner = chorus_domain::id::Id::from_raw(1);
    // A scrobbler key may not star (likes need `playlists`).
    assert_eq!(json(&app, &format!("/rest/star?{pano}&id={tr}")).await["error"]["code"], 50);
    // A bad id changes nothing, even next to a good one.
    assert_eq!(json(&app, &format!("/rest/star?{auth}&id={tr}&id={NO_TRACK}")).await["error"]["code"], 70);
    assert_eq!(scrobbles.store().likes(owner, 10).await.unwrap().len(), 0);
    assert_eq!(json(&app, &format!("/rest/star?{auth}")).await["error"]["code"], 10);

    assert_eq!(json(&app, &format!("/rest/star?{auth}&id={tr}&albumId={al}&artistId={ar}")).await["status"], "ok");
    let starred = json(&app, &format!("/rest/getStarred2?{auth}")).await;
    let lists = &starred["starred2"];
    assert_eq!(lists["song"][0]["title"], "Odessa", "{starred}");
    assert_eq!(lists["album"][0]["name"], "Swim");
    assert_eq!(lists["artist"][0]["name"], "Caribou");
    assert!(lists["song"][0]["starred"].as_str().unwrap().ends_with('Z'));
    let list = json(&app, &format!("/rest/getAlbumList2?{auth}&type=starred")).await;
    assert_eq!(list["albumList2"]["album"][0]["name"], "Swim", "{list}");
    let album = json(&app, &format!("/rest/getAlbum?{auth}&id={al}")).await;
    assert!(album["album"]["starred"].is_string() && album["album"]["song"][0]["starred"].is_string(), "{album}");
    assert!(json(&app, &format!("/rest/getSong?{auth}&id={tr}")).await["song"]["starred"].is_string());
    assert!(
        json(&app, &format!("/rest/search3?{auth}&query=")).await["searchResult3"]["song"][0]["starred"].is_string()
    );
    let likes = scrobbles.store().likes(owner, 10).await.unwrap();
    assert_eq!(likes.len(), 1);
    assert_eq!(likes[0].feeling, chorus_domain::like::Feeling::Love);

    assert_eq!(json(&app, &format!("/rest/unstar?{auth}&id={tr}&albumId={al}")).await["status"], "ok");
    let lists = json(&app, &format!("/rest/getStarred?{auth}")).await;
    assert_eq!(lists["starred"]["song"].as_array().unwrap().len(), 0, "{lists}");
    assert_eq!(lists["starred"]["album"].as_array().unwrap().len(), 0);
    assert_eq!(lists["starred"]["artist"].as_array().unwrap().len(), 1);
    assert!(json(&app, &format!("/rest/getSong?{auth}&id={tr}")).await["song"].get("starred").is_none());
    assert_eq!(scrobbles.store().likes(owner, 10).await.unwrap().len(), 0);
}

/// `setRating` (A4): 1–5 sets, 0 removes, anything else is refused; a song's rating shows as
/// `userRating` wherever the song is listed, an album's and an artist's likewise.
#[tokio::test]
async fn ratings_are_set_shown_and_removed() {
    let (app, _dir, auth, pano, _scrobbles) = fixture_with_scrobbles().await;
    let (tr, al, ar) = ids(&app, &auth).await;
    let auth = auth.as_str();
    // A scrobbler key may not rate (ratings need `playlists`, like stars).
    assert_eq!(json(&app, &format!("/rest/setRating?{pano}&id={tr}&rating=3")).await["error"]["code"], 50);
    assert_eq!(json(&app, &format!("/rest/setRating?{auth}&id={NO_TRACK}&rating=3")).await["error"]["code"], 70);
    assert_eq!(json(&app, &format!("/rest/setRating?{auth}&id={tr}&rating=6")).await["error"]["code"], 0);
    assert_eq!(json(&app, &format!("/rest/setRating?{auth}&id={tr}")).await["error"]["code"], 10);

    for id in [&tr, &al, &ar] {
        assert_eq!(json(&app, &format!("/rest/setRating?{auth}&id={id}&rating=4")).await["status"], "ok", "{id}");
    }
    assert_eq!(json(&app, &format!("/rest/getSong?{auth}&id={tr}")).await["song"]["userRating"], 4);
    let album = json(&app, &format!("/rest/getAlbum?{auth}&id={al}")).await;
    assert_eq!(album["album"]["userRating"], 4, "{album}");
    assert_eq!(album["album"]["song"][0]["userRating"], 4);
    let artist = json(&app, &format!("/rest/getArtist?{auth}&id={ar}")).await;
    assert_eq!(artist["artist"]["userRating"], 4, "{artist}");

    assert_eq!(json(&app, &format!("/rest/setRating?{auth}&id={tr}&rating=0")).await["status"], "ok");
    assert!(json(&app, &format!("/rest/getSong?{auth}&id={tr}")).await["song"].get("userRating").is_none());
}

/// `highest`: the albums one rated, the best first; those without a rating aren't in it.
#[tokio::test]
async fn the_best_rated_albums_come_first() {
    let (app, _dir, auth, _, scrobbles) = fixture_with_scrobbles().await;
    let other = chorus_store::testutil::file("Sync/Burial/Untrue/01.opus", "Archangel", 1, Codec::Opus);
    chorus_store::testutil::add_file(scrobbles.store(), &other).await;
    let listed = async |kind: &str| -> Vec<String> {
        let list = json(&app, &format!("/rest/getAlbumList2?{auth}&type={kind}")).await;
        let albums = list["albumList2"]["album"].as_array().unwrap_or_else(|| panic!("{list}"));
        albums.iter().map(|a| a["id"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(listed("highest").await, [""; 0]);
    let all = listed("alphabeticalByArtist").await;
    assert!(all.len() >= 2, "{all:?}");
    for (album, stars) in all.iter().take(2).zip([3, 5]) {
        json(&app, &format!("/rest/setRating?{auth}&id={album}&rating={stars}")).await;
    }
    assert_eq!(listed("highest").await, [all[1].clone(), all[0].clone()]);
    assert_eq!(listed("highest&offset=1").await, [all[0].clone()]);
}

/// Q16 + G-143 (owner): a song rated 5 is also loved and rated 1 hated, so Subsonic apps that only
/// have stars reach ListenBrainz and Last.fm; the rating wins (2026-12-11): 2–4 clear love and
/// hate, and only clearing the rating (0) leaves the feeling. Albums and artists keep only the rating.
#[tokio::test]
async fn a_song_rated_5_is_loved_and_1_hated() {
    use chorus_domain::like::Feeling;
    let (app, _dir, auth, _, scrobbles) = fixture_with_scrobbles().await;
    let (tr, al, ar) = ids(&app, &auth).await;
    let auth = auth.as_str();
    let owner = chorus_domain::id::Id::from_raw(1);
    let feelings = || async {
        scrobbles.store().likes(owner, 10).await.unwrap().into_iter().map(|l| l.feeling).collect::<Vec<_>>()
    };
    let rate = |id: &str, n: u8| format!("/rest/setRating?{auth}&id={id}&rating={n}");

    for id in [&al, &ar] {
        assert_eq!(json(&app, &rate(id, 5)).await["status"], "ok", "{id}");
    }
    assert_eq!(feelings().await, Vec::new(), "albums and artists: a rating only");

    assert_eq!(json(&app, &rate(&tr, 5)).await["status"], "ok");
    assert_eq!(feelings().await, vec![Feeling::Love], "5 loves");
    assert_eq!(json(&app, &format!("/rest/getSong?{auth}&id={tr}")).await["song"]["userRating"], 5, "rating kept");
    assert!(
        json(&app, &format!("/rest/getSong?{auth}&id={tr}")).await["song"]["starred"].is_string(),
        "a love is a star"
    );
    assert_eq!(json(&app, &rate(&tr, 0)).await["status"], "ok");
    assert_eq!(feelings().await, vec![Feeling::Love], "0 (clearing the rating) leaves the love alone");
    assert_eq!(json(&app, &rate(&tr, 3)).await["status"], "ok");
    assert_eq!(feelings().await, Vec::new(), "3 clears the love (the rating wins)");
    assert_eq!(json(&app, &rate(&tr, 1)).await["status"], "ok");
    assert_eq!(feelings().await, vec![Feeling::Hate], "1 hates");
    assert_eq!(json(&app, &format!("/rest/getSong?{auth}&id={tr}")).await["song"]["userRating"], 1);
    assert_eq!(json(&app, &rate(NO_TRACK, 5)).await["error"]["code"], 70);
}

/// An app that cached an album id before a merge keeps getting the album: the id is followed to
/// the survivor (Subsonic has no redirect).
#[tokio::test]
async fn a_merged_away_id_is_followed_to_the_survivor() {
    let (app, _dir, auth, _, scrobbles) = fixture_with_scrobbles().await;
    let (_, swim, _) = ids(&app, &auth).await;
    let store = scrobbles.store();
    let a = vec![TagArtist { name: "Caribou".into(), join: String::new(), mbid: None }];
    let deluxe = NewLocalFile {
        path: LibPath::existing("Sync/Caribou/Swim (Deluxe)/01.opus").unwrap(),
        codec: Codec::Opus,
        size: 4096,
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
            album: "Swim (Deluxe)".into(),
            album_artists: a,
            disc: Some(1),
            track: Some(1),
            edition: EditionFacts::dated(2010),
            recording_mbid: None,
            release_mbid: None,
            isrcs: Vec::new(),
            people: Vec::new(),
            genres: Vec::new(),
        },
        explicit: false,
    };
    let scan = store.begin_scan(chorus_store::testutil::DIR).await.unwrap();
    let mut tx = store.write().await.unwrap();
    tx.upsert_local_file(&deluxe, scan).await.unwrap();
    tx.commit().await.unwrap();
    let list = json(&app, &format!("/rest/getAlbumList2?{auth}&type=alphabeticalByName")).await;
    let old = list["albumList2"]["album"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "Swim (Deluxe)")
        .unwrap_or_else(|| panic!("{list}"))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let row = |id: &str| {
        let u = Uid::<Release>::parse(id.trim_start_matches("al-")).unwrap();
        async move { store.resolve_uid(u).await.unwrap().id().unwrap().raw() }
    };
    let (from, into) = (row(&old).await, row(&swim).await);
    let why = Decision { actor: Actor::Scan, evidence: vec![], confidence: None, scorer: None, features: None };
    let mut tx = store.write().await.unwrap();
    tx.merge(MergeKind::Release, from, into, &why).await.unwrap();
    tx.commit().await.unwrap();

    let album = json(&app, &format!("/rest/getAlbum?{auth}&id={old}")).await;
    assert_eq!((&album["album"]["id"], &album["album"]["name"]), (&json!(swim), &json!("Swim")), "{album}");
}

/// A second user's query auth (a Subsonic-app device of user `bob`).
async fn second_user(store: &Store, dir: &std::path::Path) -> String {
    let mut tx = store.write().await.unwrap();
    let bob = tx.create_user(&chorus_domain::user::UserName::parse("bob").unwrap(), false).await.unwrap();
    let kind = DeviceKind::SubsonicApp;
    let phone = tx.create_device(bob, "phone", kind, kind.default_scopes(), true).await.unwrap();
    tx.commit().await.unwrap();
    let key = ServerKey::load_or_create(&dir.join("server.key")).unwrap();
    let pw = app_password(&key, &store.device(phone).await.unwrap().unwrap());
    format!("u=bob&p={}&v=1.16.1&c=t&f=json", pw.expose())
}

/// Playlists (A6): create with songs, list, read, rename, add and remove by index, replace,
/// delete; ids are `pl-<uuid>`; another user sees and changes none of them.
#[tokio::test]
async fn playlists_are_made_read_edited_and_deleted() {
    let (app, dir, auth, pano, scrobbles) = fixture_with_scrobbles().await;
    let (tr, _, _) = ids(&app, &auth).await;
    let auth = auth.as_str();
    assert_eq!(json(&app, &format!("/rest/getPlaylists?{pano}")).await["error"]["code"], 50, "needs `playlists`");
    assert_eq!(json(&app, &format!("/rest/createPlaylist?{auth}")).await["error"]["code"], 10, "a name");
    assert_eq!(json(&app, &format!("/rest/createPlaylist?{auth}&name=x&songId={NO_TRACK}")).await["error"]["code"], 70);

    let made = json(&app, &format!("/rest/createPlaylist?{auth}&name=Night&songId={tr}&songId={tr}")).await;
    let pl = &made["playlist"];
    assert_eq!((&pl["name"], &pl["songCount"], &pl["duration"]), (&json!("Night"), &json!(2), &json!(610)), "{made}");
    assert_eq!((&pl["owner"], &pl["readonly"]), (&json!("owner"), &json!(false)));
    assert!(pl["coverArt"].as_str().unwrap().starts_with(pl["id"].as_str().unwrap()), "{pl}");
    assert_eq!(pl["entry"][0]["id"], json!(tr));
    let id = pl["id"].as_str().unwrap().to_owned();
    assert!(id.starts_with("pl-"), "{id}");

    let list = json(&app, &format!("/rest/getPlaylists?{auth}")).await;
    assert_eq!(list["playlists"]["playlist"][0]["songCount"], 2, "{list}");
    assert!(list["playlists"]["playlist"][0].get("entry").is_none(), "the list carries no songs");
    assert_eq!(json(&app, &format!("/rest/getPlaylists?{auth}&username=bob")).await["error"]["code"], 50);

    let upd = format!("/rest/updatePlaylist?{auth}&playlistId={id}&name=Nights&songIndexToRemove=0&songIdToAdd={tr}");
    assert_eq!(json(&app, &upd).await["status"], "ok");
    let read = json(&app, &format!("/rest/getPlaylist?{auth}&id={id}")).await;
    assert_eq!((&read["playlist"]["name"], &read["playlist"]["songCount"]), (&json!("Nights"), &json!(2)), "{read}");
    let bad = json(&app, &format!("/rest/updatePlaylist?{auth}&playlistId={id}&songIndexToRemove=9")).await;
    assert_eq!(bad["error"]["code"], 0, "{bad}");

    // Another user: not found everywhere, and nothing of the owner's changes.
    let bob = second_user(scrobbles.store(), dir.path()).await;
    assert_eq!(json(&app, &format!("/rest/getPlaylists?{bob}")).await["playlists"]["playlist"], json!([]));
    for probe in [
        format!("/rest/getPlaylist?{bob}&id={id}"),
        format!("/rest/updatePlaylist?{bob}&playlistId={id}&name=Mine"),
        format!("/rest/createPlaylist?{bob}&playlistId={id}"),
        format!("/rest/deletePlaylist?{bob}&id={id}"),
    ] {
        assert_eq!(json(&app, &probe).await["error"]["code"], 70, "{probe}");
    }
    assert_eq!(json(&app, &format!("/rest/getPlaylist?{auth}&id={id}")).await["playlist"]["songCount"], 2);

    // Replace the listed songs (createPlaylist with playlistId), then delete.
    let replaced = json(&app, &format!("/rest/createPlaylist?{auth}&playlistId={id}&songId={tr}")).await;
    assert_eq!(replaced["playlist"]["songCount"], 1, "{replaced}");
    assert_eq!(json(&app, &format!("/rest/deletePlaylist?{auth}&id={id}")).await["status"], "ok");
    assert_eq!(json(&app, &format!("/rest/getPlaylist?{auth}&id={id}")).await["error"]["code"], 70);
}

/// The play queue [G-153]: saved and read flat, by id and by index (OpenSubsonic
/// `indexBasedQueue`); saving the same list moves only now and the position; no ids clears it.
#[tokio::test]
async fn the_play_queue_is_saved_and_read_flat() {
    let (app, _dir, auth, pano) = fixture().await;
    let (tr, _, _) = ids(&app, &auth).await;
    let auth = auth.as_str();
    let ext = json(&app, &format!("/rest/getOpenSubsonicExtensions?{auth}")).await;
    assert!(ext["openSubsonicExtensions"].as_array().unwrap().iter().any(|e| e["name"] == "indexBasedQueue"), "{ext}");
    assert_eq!(json(&app, &format!("/rest/getPlayQueue?{pano}")).await["error"]["code"], 50, "needs `playlists`");

    let saved = json(&app, &format!("/rest/savePlayQueue?{auth}&id={tr}&id={tr}&current={tr}&position=1234")).await;
    assert_eq!(saved["status"], "ok", "{saved}");
    let q = json(&app, &format!("/rest/getPlayQueue?{auth}")).await;
    let pq = &q["playQueue"];
    assert_eq!((&pq["current"], &pq["position"], &pq["username"]), (&json!(tr), &json!(1234), &json!("owner")), "{q}");
    assert_eq!((pq["entry"].as_array().map(Vec::len), &pq["changedBy"]), (Some(2), &json!("chorus")));
    assert!(pq["changed"].as_str().is_some_and(|c| !c.starts_with("1970")), "{q}");
    assert_eq!(json(&app, &format!("/rest/getPlayQueueByIndex?{auth}")).await["playQueueByIndex"]["currentIndex"], 0);

    // The same list, the second copy current: only now and the position move.
    let by_index = format!("/rest/savePlayQueueByIndex?{auth}&id={tr}&id={tr}&currentIndex=1&position=50");
    assert_eq!(json(&app, &by_index).await["status"], "ok");
    let q = json(&app, &format!("/rest/getPlayQueueByIndex?{auth}")).await;
    let pq = &q["playQueueByIndex"];
    assert_eq!((&pq["currentIndex"], &pq["position"], pq.get("current")), (&json!(1), &json!(50), None), "{q}");

    let past = json(&app, &format!("/rest/savePlayQueueByIndex?{auth}&id={tr}&currentIndex=9")).await;
    assert_eq!(past["error"]["code"], 0, "{past}");
    let unknown = json(&app, &format!("/rest/savePlayQueue?{auth}&id={NO_TRACK}")).await;
    assert_eq!(unknown["error"]["code"], 70, "{unknown}");
    assert_eq!(json(&app, &format!("/rest/savePlayQueue?{auth}")).await["status"], "ok");
    let q = json(&app, &format!("/rest/getPlayQueue?{auth}")).await;
    assert_eq!(q["playQueue"]["entry"], json!([]), "no ids: cleared ({q})");
}

/// Bookmarks [G-030]: one a song and user; a second one replaces it.
#[tokio::test]
async fn a_bookmark_keeps_the_users_own_place_in_a_song() {
    let (app, dir, auth, pano, scrobbles) = fixture_with_scrobbles().await;
    let (tr, _, _) = ids(&app, &auth).await;
    let list =
        async |who: &str| json(&app, &format!("/rest/getBookmarks?{who}")).await["bookmarks"]["bookmark"].clone();
    assert_eq!(json(&app, &format!("/rest/getBookmarks?{pano}")).await["error"]["code"], 50, "needs `playlists`");
    assert_eq!(list(&auth).await, json!([]));

    let put = |at: &str| format!("/rest/createBookmark?{auth}&id={tr}&position={at}");
    assert_eq!(json(&app, &format!("{}&comment=the%20bridge", put("61000"))).await["status"], "ok");
    let all = list(&auth).await;
    let b = &all[0];
    assert_eq!((&b["position"], &b["comment"], &b["username"]), (&json!(61000), &json!("the bridge"), &json!("owner")));
    assert_eq!((&b["entry"]["id"], &b["entry"]["title"]), (&json!(tr), &json!("Odessa")), "{all}");
    assert_eq!(json(&app, &put("90000")).await["status"], "ok");
    let all = list(&auth).await;
    assert_eq!(
        (all.as_array().map(Vec::len), &all[0]["position"], all[0].get("comment")),
        (Some(1), &json!(90000), None)
    );

    let bob = second_user(scrobbles.store(), dir.path()).await;
    assert_eq!(list(&bob).await, json!([]), "each has their own");
    assert_eq!(json(&app, &format!("/rest/deleteBookmark?{bob}&id={tr}")).await["status"], "ok");
    assert_eq!(list(&auth).await.as_array().map(Vec::len), Some(1), "another's stays");

    assert_eq!(json(&app, &put("soon")).await["error"]["code"], 0);
    assert_eq!(json(&app, &format!("/rest/createBookmark?{auth}&id={tr}")).await["error"]["code"], 10);
    let unknown = json(&app, &format!("/rest/createBookmark?{auth}&id={NO_TRACK}&position=1")).await;
    assert_eq!(unknown["error"]["code"], 70, "{unknown}");
    assert_eq!(json(&app, &format!("/rest/deleteBookmark?{auth}&id={tr}")).await["status"], "ok");
    assert_eq!(list(&auth).await, json!([]));
}

/// An entry without a playable file (an import that matched nothing) is left out of Subsonic
/// answers and survives a `createPlaylist` replace.
/// `download` of an album or a playlist is its files in one ZIP; of a song still the file itself.
#[tokio::test]
async fn an_album_and_a_playlist_download_as_one_archive() {
    let (app, _dir, auth, pano) = fixture().await;
    let (song, album, artist) = ids(&app, &auth).await;
    let made = json(&app, &format!("/rest/createPlaylist?{auth}&name=Night&songId={song}&songId={song}")).await;
    let list = made["playlist"]["id"].as_str().unwrap();
    // The names are written as they are, the songs not compressed: both can be found in the bytes.
    let holds = |zip: &[u8], what: &[u8]| zip.windows(what.len()).any(|w| w == what);
    for (id, names) in [
        (album.as_str(), &["Caribou - Swim/01 Odessa.opus"][..]),
        (list, &["Night/01 Caribou - Odessa.opus", "Night/02 Caribou - Odessa.opus"]),
    ] {
        let (status, zip) = get(&app, &format!("/rest/download?{auth}&id={id}"), None).await;
        assert_eq!((status, &zip[..4]), (StatusCode::OK, &b"PK\x03\x04"[..]));
        assert!(names.iter().all(|n| holds(&zip, n.as_bytes())) && holds(&zip, &[7; 4096]), "{names:?}");
    }
    assert_eq!(get(&app, &format!("/rest/download?{auth}&id={song}"), None).await.1, vec![7; 4096]);
    assert_eq!(json(&app, &format!("/rest/download?{auth}&id={artist}")).await["error"]["code"], 70);
    assert_eq!(json(&app, &format!("/rest/download?{pano}&id={album}")).await["error"]["code"], 50, "needs `stream`");
}

#[tokio::test]
async fn unmatched_entries_are_left_out_and_kept() {
    let (app, _dir, auth, _, scrobbles) = fixture_with_scrobbles().await;
    let (tr, _, _) = ids(&app, &auth).await;
    let auth = auth.as_str();
    let made = json(&app, &format!("/rest/createPlaylist?{auth}&name=Mixed&songId={tr}")).await;
    let id = made["playlist"]["id"].as_str().unwrap().to_owned();
    let store = scrobbles.store();
    let owner = chorus_domain::id::Id::from_raw(1);
    let playlist = store.playlists(owner).await.unwrap()[0].id;
    let hints = chorus_domain::playlist::EntryHints { title: Some("Elsewhere".into()), ..Default::default() };
    let entry = chorus_store::NewEntry { matched: chorus_domain::playlist::EntryMatch::Unresolved, hints };
    let mut tx = store.write().await.unwrap();
    tx.add_playlist_entries(owner, playlist, chorus_store::Place::End, &[entry]).await.unwrap();
    tx.commit().await.unwrap();
    let read = json(&app, &format!("/rest/getPlaylist?{auth}&id={id}")).await;
    assert_eq!(read["playlist"]["entry"].as_array().unwrap().len(), 1, "{read}");
    json(&app, &format!("/rest/createPlaylist?{auth}&playlistId={id}")).await;
    assert_eq!(store.playlist(owner, playlist).await.unwrap().entries, 1, "the unmatched entry stays");
}

/// OpenSubsonic `getLyricsBySongId` (the `songLyrics` extension, advertised): every version,
/// best first, synced lines with `start` in ms; a song without lyrics answers an empty list.
/// Classic `getLyrics` answers the best version as plain text.
#[tokio::test]
async fn lyrics_by_song_id_are_structured_and_by_name_plain() {
    use chorus_domain::lyrics::{Language, LyricsKind, LyricsSource, Version};
    let (app, dir, auth, _) = fixture().await;
    let (song, _, _) = ids(&app, &auth).await;
    let extensions = json(&app, &format!("/rest/getOpenSubsonicExtensions?{auth}")).await;
    assert!(extensions["openSubsonicExtensions"].as_array().unwrap().iter().any(|e| e["name"] == "songLyrics"));
    let by_id = format!("/rest/getLyricsBySongId?{auth}&id={song}");
    let empty = json(&app, &by_id).await;
    assert_eq!(empty["lyricsList"]["structuredLyrics"], json!([]), "{empty}");

    // The provider sweep's write, through a second handle on the same database.
    let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
    let rec = store.tracks_page(1, 0).await.unwrap()[0].recording;
    let versions = [
        Version::from_text("Plain words\nSecond line", LyricsKind::Translation, Language::parse("es")).unwrap(),
        Version::from_text("[00:01.00]<00:01.00>One <00:01.50>more\n[00:02.50]Two", LyricsKind::Original, None)
            .unwrap(),
    ];
    let mut tx = store.write().await.unwrap();
    tx.replace_fetched_lyrics(rec, LyricsSource::Lrclib, &versions).await.unwrap();
    tx.commit().await.unwrap();

    // An app that doesn't ask for more gets the words as sung.
    let plain = json(&app, &by_id).await["lyricsList"]["structuredLyrics"].clone();
    assert_eq!(
        (plain.as_array().unwrap().len(), &plain[0]["kind"], &plain[0]["cueLine"]),
        (1, &json!(null), &json!(null))
    );

    let got = json(&app, &format!("{by_id}&enhanced=true")).await;
    let list = got["lyricsList"]["structuredLyrics"].as_array().unwrap_or_else(|| panic!("{got}"));
    assert_eq!(list.len(), 2);
    assert_eq!(
        (&list[0]["lang"], &list[0]["synced"], &list[0]["displayTitle"]),
        (&json!("und"), &json!(true), &json!("Odessa"))
    );
    assert_eq!((&list[0]["kind"], &list[1]["kind"]), (&json!("main"), &json!("translation")));
    let cues = json!([{ "start": 1000, "byteStart": 0, "byteEnd": 3, "value": "One " }, { "start": 1500, "byteStart": 4, "byteEnd": 7, "value": "more" }]);
    assert_eq!(list[0]["cueLine"], json!([{ "index": 0, "start": 1000, "value": "One more", "cue": cues }]));
    assert_eq!(list[0]["line"], json!([{ "start": 1000, "value": "One more" }, { "start": 2500, "value": "Two" }]));
    assert_eq!((&list[1]["lang"], &list[1]["synced"]), (&json!("es"), &json!(false)));
    assert_eq!(list[1]["line"][0], json!({ "value": "Plain words" }), "unsynced lines have no start");

    let classic = json(&app, &format!("/rest/getLyrics?{auth}&artist=caribou&title=odessa")).await;
    assert_eq!(classic["lyrics"], json!({ "artist": "Caribou", "title": "Odessa", "value": "One more\nTwo" }));
    let unknown = format!("/rest/getLyricsBySongId?{auth}&id=tr-0190f3a4-7b2c-7d3e-8f40-123456789abc");
    assert_eq!(json(&app, &unknown).await["error"]["code"], 70, "an unknown song is not found");
}

/// G-333: an app fetches the pictures `getAlbumInfo` names without credentials, from where it reached us.
#[tokio::test]
async fn album_info_names_pictures_an_app_can_fetch() {
    let (app, _dir, auth, _) = fixture().await;
    let (_, album, _) = ids(&app, &auth).await;
    let uri = format!("/rest/getAlbumInfo2?{auth}&id={album}");
    let info = json(&app, &uri).await;
    assert!(info["albumInfo"].get("smallImageUrl").is_none(), "no address without knowing ours: {info}");
    for (proto, base) in [(None, "http://music.example/cover/"), (Some("https"), "https://music.example/cover/")] {
        let mut req = Request::get(&uri).header(header::HOST, "music.example");
        if let Some(p) = proto {
            req = req.header("x-forwarded-proto", p);
        }
        let resp = app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        let v: Value = serde_json::from_slice(&body).unwrap();
        let info = &v["subsonic-response"]["albumInfo"];
        for (name, size) in [("smallImageUrl", 128), ("mediumImageUrl", 256), ("largeImageUrl", 1024)] {
            let url = info[name].as_str().unwrap_or_else(|| panic!("{name}: {v}"));
            assert!(url.starts_with(base) && url.ends_with(&format!("&size={size}")), "{url}");
            assert!(url.contains("&sig=") && !url.contains("apiKey"), "signed, and no key in it: {url}");
        }
    }
}

/// [`json`] of a POST with a JSON body.
async fn post(app: &axum::Router, uri: &str, body: &str) -> Value {
    let req = Request::post(uri).header(header::CONTENT_TYPE, "application/json").body(Body::from(body.to_owned()));
    let resp = app.clone().oneshot(req.unwrap()).await.unwrap();
    let v: Value = serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    v["subsonic-response"].clone()
}

#[tokio::test]
async fn an_app_that_says_what_it_plays_is_told_how_the_song_comes() {
    let (app, _dir, auth, pano) = fixture().await;
    let (song, album, _) = ids(&app, &auth).await;
    let extensions = json(&app, "/rest/getOpenSubsonicExtensions?f=json").await;
    assert!(extensions.to_string().contains("\"transcoding\""));

    let ask = format!("/rest/getTranscodeDecision?{auth}&mediaType=song&mediaId={song}");
    let mp3_only = r#"{"name": "Radio", "platform": "x", "maxTranscodingAudioBitrate": 96000,
        "directPlayProfiles": [{"containers": ["mp3"], "audioCodecs": ["mp3"], "protocols": ["http"]}],
        "transcodingProfiles": [{"container": "mp3", "audioCodec": "mp3", "protocol": "http"}]}"#;
    let told = post(&app, &ask, mp3_only).await;
    let d = &told["transcodeDecision"];
    assert_eq!((&d["canDirectPlay"], &d["canTranscode"]), (&json!(false), &json!(true)), "{told}");
    assert_eq!(
        d["sourceStream"],
        json!({"protocol": "http", "container": "ogg", "codec": "opus", "audioChannels": 2, "audioBitrate": 160_000, "audioSamplerate": 48_000})
    );
    assert_eq!((&d["transcodeParams"], &d["transcodeStream"]["audioBitrate"]), (&json!("mp3-96"), &json!(96_000)));

    // What it was told to ask for is what it gets: an MP3 (ffmpeg then fails on this file, which is no music).
    let stream = format!("/rest/getTranscodeStream?{auth}&mediaType=song&mediaId={song}&transcodeParams=");
    let resp = app.clone().oneshot(Request::get(format!("{stream}mp3-96")).body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!((resp.status(), resp.headers()[header::CONTENT_TYPE].to_str().unwrap()), (StatusCode::OK, "audio/mpeg"));
    // Errors are HTTP statuses there.
    assert_eq!(get(&app, &format!("{stream}wav-96"), None).await.0, StatusCode::BAD_REQUEST);
    let no_song = stream.replace(&song, NO_TRACK);
    assert_eq!(get(&app, &format!("{no_song}mp3-96"), None).await.0, StatusCode::NOT_FOUND);

    // A song it plays still comes transcoded while the listener's stream quality says so.
    let d = post(&app, &ask, r#"{"directPlayProfiles": [{}]}"#).await["transcodeDecision"].clone();
    assert_eq!((&d["canDirectPlay"], &d["transcodeReason"]), (&json!(false), &json!(["StreamQualityOfTheListener"])));

    assert_eq!(json(&app, &ask).await["error"]["code"], 0, "it is a POST");
    assert_eq!(post(&app, &ask, "no json").await["error"]["code"], 0);
    assert_eq!(post(&app, &ask.replace(&song, &album), "{}").await["error"]["code"], 70);
    assert_eq!(post(&app, &ask.replace("=song", "=podcast"), "{}").await["error"]["code"], 70);
    assert_eq!(post(&app, &ask.replace(&auth, &pano), "{}").await["error"]["code"], 50, "a scrobbler may not stream");
}
