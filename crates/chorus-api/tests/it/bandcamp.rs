//! `/api/bandcamp` [G-219]: each person's own account, at a pretend Bandcamp.

use std::sync::Arc;

use axum::http::{HeaderMap, StatusCode, Uri};
use chorus_api::mode::Deployment;
use chorus_api::{ApiState, router, testutil};
use chorus_auth::register_device;
use chorus_domain::device::DeviceKind;
use chorus_domain::stream::{AlbumRef, BandcampItemUrl, ProviderId, RemoteRef, StreamRef, TrackKind};
use chorus_domain::user::UserName;
use chorus_services::discover::{Canned, Discover, RemoteAlbum};
use chorus_store::testutil::store;
use serde_json::{Value, json};

use crate::common::{self, json_of, req};

const SIGN_IN: &str = "7%09abc-of-a-browser";
const ALBUM: &str = "https://aband.bandcamp.com/album/tides";

/// The home page, which names the account of whoever is signed in, and its page with one album.
async fn home() -> String {
    let page = |id: &str, data: Value| {
        let data = data.to_string().replace('"', "&quot;");
        format!(r#"<div id="{id}" data-blob="{data}"></div>"#)
    };
    let answer = move |uri: Uri, headers: HeaderMap| {
        let known = headers.get("cookie").is_some_and(|c| c.as_bytes() == format!("identity={SIGN_IN}").as_bytes());
        let who = known.then(|| json!({"isLoggedIn": true, "fanUsername": "some-one"}));
        std::future::ready(match uri.path() {
            "/some-one" => {
                let sale = json!({"sale_item_type": "p", "sale_item_id": 1, "band_name": "A Band", "item_title": "Tides",
                    "item_url": ALBUM});
                page(
                    "pagedata",
                    json!({"fan_data": {"fan_id": 77, "is_own_page": true}, "item_cache": {"collection": {"77-1": sale}},
                        "collection_data": {"redownload_urls": {"p1": "https://bandcamp.com/download?id=1"}}}),
                )
            }
            _ => page("HomepageApp", json!({"pageContext": {"identity": who}})),
        })
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = axum::Router::new().fallback(answer);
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
