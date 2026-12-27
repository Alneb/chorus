//! `/api/bandcamp` [G-219]: each person's own account, at a pretend Bandcamp.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::middleware::Next;
use chorus_api::mode::Deployment;
use chorus_api::{ApiState, router, testutil};
use chorus_auth::register_device;
use chorus_domain::device::DeviceKind;
use chorus_domain::id::UserId;
use chorus_domain::stream::{AlbumRef, BandcampItemUrl, ProviderId, RemoteRef, StreamRef, TrackKind};
use chorus_domain::user::UserName;
use chorus_services::bandcamp::full::FullSound;
use chorus_services::discover::{Canned, Discover, RemoteAlbum};
use chorus_store::Store;
use chorus_store::testutil::store;
use serde_json::{Value, json};

use crate::common::{self, json_of, req};

const SIGN_IN: &str = "7%09abc-of-a-browser";
const ALBUM: &str = "https://aband.bandcamp.com/album/tides";

/// The home page, which names the account of whoever is signed in, and its page with one album.
async fn home() -> String {
    shop(Vec::new()).await
}

/// The same with `album`, the archive it sends a buyer.
async fn shop(album: Vec<u8>) -> String {
    slow_shop(album, Duration::ZERO, Arc::default()).await
}

/// The same that answers after `wait`, and counts how often the account's own page is asked for.
async fn slow_shop(album: Vec<u8>, wait: Duration, pages: Arc<AtomicU32>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let at = base.clone();
    let page = |id: &str, data: Value| {
        let data = data.to_string().replace('"', "&quot;");
        format!(r#"<div id="{id}" data-blob="{data}"></div>"#)
    };
    let answer = move |uri: Uri, headers: HeaderMap| {
        let known = headers.get("cookie").is_some_and(|c| c.as_bytes() == format!("identity={SIGN_IN}").as_bytes());
        let who = known.then(|| json!({"isLoggedIn": true, "fanUsername": "some-one"}));
        let file = json!({"title": "Tides", "artist": "A Band", "downloads": {"flac": {"url": format!("{at}/file")}}});
        std::future::ready(match uri.path() {
            "/file" => return std::future::ready(album.clone()),
            "/download" => page("pagedata", json!({"digital_items": [file]})),
            "/fan_dash_feed_updates" => {
                let story = |kind: &str, title: &str, at: &str| json!({"story_type": kind, "band_name": "A Band", "item_title": title, "item_url": at});
                let entries = [story("nr", "Newest", "https://aband.bandcamp.com/album/newest"), story("nr", "Tides", ALBUM),
                    story("fp", "Bought", "https://aband.bandcamp.com/album/bought")];
                json!({"ok": true, "stories": {"entries": entries, "oldest_story_date": 1.5}}).to_string()
            }
            "/some-one" => {
                let sale = json!({"sale_item_type": "p", "sale_item_id": 1, "band_name": "A Band", "item_title": "Tides",
                    "item_url": ALBUM});
                let wish = json!({"band_name": "Another", "item_title": "Later", "item_url": "https://other.bandcamp.com/album/later",
                    "item_art_url": "https://f4.bcbits.com/img/a2_9.jpg"});
                let song = json!({"band_name": "Another", "item_title": "Alone", "item_url": "https://other.bandcamp.com/track/alone"});
                page(
                    "pagedata",
                    json!({"fan_data": {"fan_id": 77, "is_own_page": true},
                        "wishlist_data": {"sequence": ["a1", "a2", "t3"]},
                        "item_cache": {"collection": {"77-1": sale}, "wishlist": {"a1": sale, "a2": wish, "t3": song}},
                        "collection_data": {"redownload_urls": {"p1": format!("{at}/download?id=1")}}}),
                )
            }
            _ => page("HomepageApp", json!({"pageContext": {"identity": who}})),
        }.into_bytes())
    };
    let count = axum::middleware::from_fn(move |asked: Request, next: Next| {
        pages.fetch_add(u32::from(asked.uri().path() == "/some-one"), Ordering::SeqCst);
        async move {
            tokio::time::sleep(wait).await;
            next.run(asked).await
        }
    });
    let app = axum::Router::new().fallback(answer).layer(count);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    base
}

/// Bandcamp's public pages, with that album.
fn pages(sound: String) -> Canned {
    let mut canned = Canned::ytmusic(&[("4IJI6soiQhI", "High", "A Band", 200), ("1lyu1KKwC74", "Low", "A Band", 264)])
        .playing(sound, "mp3", Vec::new());
    canned.id = ProviderId::Bandcamp;
    for hit in &mut canned.rows {
        let song = format!("https://aband.bandcamp.com/track/{}", hit.title.to_lowercase());
        let stream = StreamRef::Bandcamp(BandcampItemUrl::parse(&song).unwrap());
        hit.target = RemoteRef::Track { stream, kind: TrackKind::Upload };
        hit.album = Some("Tides".into());
    }
    canned.words.about = Some("Of the sea.".into());
    canned.words.credits = Some("Drums: Ann".into());
    canned.album = Some(RemoteAlbum {
        target: AlbumRef::Bandcamp(BandcampItemUrl::parse(ALBUM).unwrap()),
        title: "Tides".into(),
        artists: vec!["A Band".into()],
        year: Some(2020),
        album_type: Some("Album".into()),
        thumbnail: None,
        tracks: canned.rows.clone(),
        tags: Vec::new(),
    });
    canned
}

/// What was bought stands in the library and streams, a guest's too; who may add files gets it whole from Bandcamp.
#[tokio::test]
async fn what_was_bought_stands_in_the_library_and_streams() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let ann = tx.create_user(&UserName::parse("ann").unwrap(), true).await.unwrap();
    let guest = tx.create_user(&UserName::parse("friend").unwrap(), false).await.unwrap();
    tx.set_guest(guest, true).await.unwrap();
    tx.commit().await.unwrap();
    let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    let (sound, _) = crate::discover::cdn(dir.path()).await;
    state.discover = Discover::new(vec![Arc::new(pages(sound.clone()))], None);
    let bandcamp = testutil::purchases(&store, &state.uploads, &state.key, dir.path(), &home().await);
    let state = Arc::new(ApiState { bandcamp, ..state });
    let app = router(state.clone());
    for (user, adds) in [(guest, false), (ann, true)] {
        let key = common::session(&store, user).await;
        let ask = async |method: &str, uri: &str, body: Option<Value>| {
            let (status, text) = common::call(&app, req(method, uri, &key, body.as_ref())).await;
            (status, if text.starts_with('{') { json_of(&text) } else { json!(text) })
        };
        let (status, mine) = ask("PUT", "/api/bandcamp", Some(json!({"cookie": SIGN_IN}))).await;
        assert_eq!((status, &mine["automatic"]), (StatusCode::OK, &json!(false)), "{mine}");
        state.bandcamp.pass().await.unwrap();
        assert_eq!(ask("GET", "/api/bandcamp", None).await.1["to_come"], 1);
        let whole = state.svc().whole(&state.discover, None, &state.art, &state.key);
        let now = chorus_services::scrobble::now();
        assert!(state.bandcamp.show(&whole, now).await.unwrap());
        assert!(!state.bandcamp.show(&whole, now).await.unwrap(), "that was all");

        let mine = ask("GET", "/api/bandcamp", None).await.1;
        assert_eq!((&mine["to_come"], &mine["purchases"][0]["state"]), (&json!(0), &json!("there")), "{mine}");
        let albums = ask("GET", "/api/library/albums?all=true", None).await.1;
        assert_eq!(albums["items"].as_array().unwrap().len(), 1, "{albums}");
        assert_eq!(
            (&albums["items"][0]["name"], &albums["items"][0]["id"]),
            (&json!("Tides"), &mine["purchases"][0]["album"])
        );
        let songs = ask("GET", "/api/library/tracks?all=true", None).await.1;
        let songs = songs["items"].as_array().unwrap();
        assert_eq!(songs.iter().filter(|s| s["streamed"] == "bandcamp").count(), 2, "{songs:?}");
        let look_up = format!("/api/library/tracks/{}/look-up", songs[0]["id"].as_str().unwrap());
        assert_eq!(ask("GET", &look_up, None).await.1["sound"], json!(sound), "the app fetches it there");

        let all: Vec<_> = songs.iter().map(|s| s["recording"].clone()).collect();
        let (status, asked) = ask("POST", "/api/downloads", Some(json!({"recordings": all}))).await;
        if adds {
            assert_eq!((status, &asked["waiting"]), (StatusCode::OK, &json!(2)), "{asked}");
            assert_eq!(ask("GET", "/api/downloads", None).await.1["items"], json!([]), "no other service is asked");
            assert_eq!(ask("GET", "/api/bandcamp", None).await.1["purchases"][0]["state"], "waiting");
            // Bandcamp's sign-in ended: nothing would come from there, so the songs are looked for elsewhere.
            let mut tx = store.write().await.unwrap();
            tx.bandcamp_failed(user, "signed out", None).await.unwrap();
            tx.commit().await.unwrap();
            assert_eq!(ask("POST", "/api/downloads", Some(json!({"recordings": all}))).await.0, StatusCode::OK);
            let listed = ask("GET", "/api/downloads", None).await.1;
            assert_eq!(listed["items"].as_array().unwrap().len(), 2, "{listed}");
        } else {
            assert_eq!(status, StatusCode::FORBIDDEN);
            assert_eq!(ask("POST", "/api/bandcamp/fetch", Some(json!({}))).await.0, StatusCode::FORBIDDEN);
        }
    }
}

/// Songs without a loss and their seconds, packed.
fn archive(dir: &std::path::Path, songs: [(&str, u32); 2]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let song = dir.join("song.wav");
    for (name, seconds) in songs {
        chorus_services::testutil::wav_of(&song, seconds * 1000);
        zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        std::io::copy(&mut std::fs::File::open(&song).unwrap(), &mut zip).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// `ann` bought the album, which Bandcamp sends as `album`, and it is in the library.
async fn buyer(store: &Store, dir: &std::path::Path, ann: UserId, album: Vec<u8>) -> (Arc<ApiState>, FullSound) {
    let mut state = common::state(store.clone(), dir, Deployment::local(), false);
    let (sound, _) = crate::discover::cdn(dir).await;
    state.discover = Discover::new(vec![Arc::new(pages(sound))], None);
    let bandcamp = testutil::purchases(store, &state.uploads, &state.key, dir, &shop(album).await);
    let full = FullSound::new(store.clone(), bandcamp.clone(), dir.join("full"), 1_000_000_000).unwrap();
    state.discover.play_full(full.clone());
    let state = Arc::new(ApiState { bandcamp, ..state });
    state.bandcamp.connect(ann, SIGN_IN).await.unwrap();
    state.bandcamp.pass().await.unwrap();
    let whole = state.svc().whole(&state.discover, None, &state.art, &state.key);
    assert!(state.bandcamp.show(&whole, chorus_services::scrobble::now()).await.unwrap());
    (state, full)
}

async fn until_here(full: &FullSound, files: u64) {
    for tries in 0.. {
        if full.cache().usage().await.files == files {
            return;
        }
        assert!(tries < 200, "the album never came");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// An album with a song that none of its files is comes once, not at every play of that song.
#[tokio::test]
async fn a_bought_album_with_a_song_that_has_no_file_is_not_fetched_at_every_play() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let ann = tx.create_user(&UserName::parse("ann").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let album = archive(dir.path(), [("A Band - Tides - 01 High.wav", 200), ("A Band - Tides - 02 Other.wav", 100)]);
    let (state, full) = buyer(&store, dir.path(), ann, album).await;
    let app = router(state);
    let key = common::session(&store, ann).await;
    let get = async |uri: &str| json_of(&common::call(&app, req("GET", uri, &key, None)).await.1);
    let songs = get("/api/library/tracks?all=true").await["items"].clone();
    let low = songs.as_array().unwrap().iter().find(|s| s["title"] == "Low").unwrap();
    let low = format!("/api/library/tracks/{}", low["id"].as_str().unwrap());
    let play = async || {
        let url = get(&low).await["stream_url"].as_str().unwrap().to_owned();
        let answer = tower::ServiceExt::oneshot(app.clone(), req("GET", &url, &key, None)).await.unwrap();
        assert!(answer.status().is_success(), "{}", answer.status());
    };
    play().await;
    until_here(&full, 1).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    // Were the album fetched again, this would be back.
    full.cache().empty().await;
    play().await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(full.cache().usage().await.files, 0);
}

/// A bought song streams plain the first time. Its album comes meanwhile without a word, and the next play has it in full;
/// a play that goes on stays with what it began with, and who didn't buy it hears the plain stream.
#[tokio::test]
async fn a_bought_song_plays_in_its_full_sound_from_the_second_time_on() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let ann = tx.create_user(&UserName::parse("ann").unwrap(), false).await.unwrap();
    let bob = tx.create_user(&UserName::parse("bob").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let album = archive(dir.path(), [("A Band - Tides - 01 High.wav", 200), ("A Band - Tides - 02 Low.wav", 264)]);
    let (state, full) = buyer(&store, dir.path(), ann, album).await;
    let app = router(state);
    let (anns, bobs) = (common::session(&store, ann).await, common::session(&store, bob).await);
    let get = async |key: &str, uri: &str| json_of(&common::call(&app, req("GET", uri, key, None)).await.1);
    let songs = get(&anns, "/api/library/tracks?all=true").await["items"].clone();
    let id = songs[0]["id"].as_str().unwrap().to_owned();
    let look_up = format!("/api/library/tracks/{id}/look-up");
    // What a player gets: whether it is the whole sound.
    let plays = async |key: &str, from: u32| {
        let url = get(key, &format!("/api/library/tracks/{id}")).await["stream_url"].as_str().unwrap().to_owned();
        let mut asked = req("GET", &url, key, None);
        asked.headers_mut().insert("range", format!("bytes={from}-").parse().unwrap());
        let answer = tower::ServiceExt::oneshot(app.clone(), asked).await.unwrap();
        assert!(answer.status().is_success(), "{}", answer.status());
        answer.headers()["content-type"] == "audio/wav"
    };
    assert!(!plays(&anns, 0).await, "at once, as it streams");
    until_here(&full, 2).await;
    assert!(!plays(&anns, 500).await, "the play that began goes on as it was");
    assert!(plays(&anns, 0).await, "the next one");
    assert!(plays(&anns, 500).await, "and it goes on so");
    assert_eq!(get(&anns, &look_up).await["sound"], Value::Null, "the app asks the server for it");
    assert!(!plays(&bobs, 0).await, "nobody else's");
    assert_eq!(get(&anns, "/api/library/tracks?all=true").await["items"][0]["streamed"], "bandcamp", "still a stream");
    let lists = get(&anns, "/api/bandcamp/lists").await;
    let (wishes, news) = (&lists["wishes"], &lists["news"]);
    let named: Vec<_> =
        wishes.as_array().unwrap().iter().map(|w| (&w["title"], w["at"].is_null(), w["ours"].is_null())).collect();
    let (tides, later, alone) = (json!("Tides"), json!("Later"), json!("Alone"));
    assert_eq!(named, [(&tides, false, false), (&later, false, true), (&alone, true, true)], "{wishes}");
    assert!(wishes[1]["cover_url"].is_string(), "{wishes}");
    assert_eq!(
        (news.as_array().unwrap().len(), &news[0]["title"]),
        (1, &json!("Newest")),
        "what is here is no news: {news}"
    );
    assert_eq!(get(&bobs, "/api/bandcamp/lists").await, json!({"wishes": [], "news": []}), "no account, no wishes");
    let notes = get(&anns, &format!("/api/bandcamp/notes?at=chorus:{}", wishes[0]["ours"].as_str().unwrap())).await;
    assert_eq!(notes, json!({"about": "Of the sea.", "credits": "Drums: Ann", "page": ALBUM}));
    let nowhere = get(&anns, "/api/bandcamp/notes?at=chorus:00000000-0000-0000-0000-000000000007").await;
    assert_eq!(nowhere, json!({"about": null, "credits": null, "page": null}));
    let mine = get(&anns, "/api/bandcamp").await;
    assert_eq!(mine["purchases"][0]["state"], "there", "nothing was downloaded: {mine}");
}

/// The phone gave up on a long wishlist, and each look asked Bandcamp for all of it again.
#[tokio::test]
async fn lists_are_read_once_though_whoever_asked_gave_up() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let ann = tx.create_user(&UserName::parse("ann").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    let pages = Arc::<AtomicU32>::default();
    let at = slow_shop(Vec::new(), Duration::from_millis(100), pages.clone()).await;
    let bandcamp = testutil::purchases(&store, &state.uploads, &state.key, dir.path(), &at);
    bandcamp.connect(ann, SIGN_IN).await.unwrap();
    assert!(tokio::time::timeout(Duration::from_millis(50), bandcamp.lists(ann)).await.is_err(), "gave up");
    let (one, other) = tokio::join!(bandcamp.lists(ann), bandcamp.lists(ann));
    assert_eq!((one.unwrap().wishes.len(), other.unwrap().wishes.len()), (3, 3));
    assert_eq!(pages.load(Ordering::SeqCst), 2, "once for the wishes and once for the news");
}

#[tokio::test]
async fn an_account_at_bandcamp_is_its_persons_alone_and_the_sign_in_is_never_told() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let alice = tx.create_user(&UserName::parse("alice").unwrap(), true).await.unwrap();
    let bob = tx.create_user(&UserName::parse("bob").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let key =
        async |u| register_device(&store, u, "phone", DeviceKind::ChorusApp).await.unwrap().api_key.expose().to_owned();
    let (a, b) = (key(alice).await, key(bob).await);
    let state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    let bandcamp = testutil::purchases(&store, &state.uploads, &state.key, dir.path(), &home().await);
    let app = router(Arc::new(ApiState { bandcamp, ..state }));
    let connect = async |cookie: &str| {
        common::call(&app, req("PUT", "/api/bandcamp", &a, Some(&json!({"cookie": cookie})))).await
    };

    let (status, said) = connect("no cookie").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(said.contains("the one that is called identity"), "{said}");
    let (status, said) = connect("8%09another-browser").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(said.contains("know this sign-in"), "{said}");
    let (status, said) = connect(SIGN_IN).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert_eq!(json_of(&said)["name"], "some-one");
    assert!(!said.contains("abc-of"), "{said}");

    let get = async |key: &str| common::call(&app, req("GET", "/api/bandcamp", key, None)).await;
    let (status, said) = get(&a).await;
    assert_eq!((status, said.contains("abc-of")), (StatusCode::OK, false), "{said}");
    assert_eq!(get(&b).await.0, StatusCode::NOT_FOUND, "an administrator has their own or none");
    let forgotten = common::call(&app, req("DELETE", "/api/bandcamp", &b, None)).await.0;
    assert_eq!(forgotten, StatusCode::NOT_FOUND);
    assert_eq!(get(&a).await.0, StatusCode::OK);
}
