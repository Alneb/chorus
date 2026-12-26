//! How long a person waits, with a library of real size: `CHORUS_SIZE_DB` names a copy of a server's database, which
//! is copied again before anything is written. Each time is printed; the budgets are those of design/PERF.md.
//!
//! `cargo test --profile perf-release -p chorus-client-core --test it size:: -- --ignored --nocapture`

use std::time::{Duration, Instant};

use chorus_client_core::api::Api;
use chorus_client_core::library::Library;
use chorus_client_core::mirror::{DocKey, DocKind, Mirror};
use chorus_client_core::sync::SyncEngine;
use chorus_domain::device::DeviceKind;
use chorus_domain::id::UserId;
use chorus_store::{Store, StoreOptions};

/// A day of a busy server's changes, and what is still replayed one by one.
const A_DAY: i64 = 30_000;
const AN_HOUR: i64 = 1_900;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a copy of a real database"]
async fn a_library_of_real_size_is_quick() {
    let from = std::env::var("CHORUS_SIZE_DB").expect("CHORUS_SIZE_DB");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chorus.db");
    std::fs::copy(from, &path).unwrap();
    let store = Store::open(&path, &StoreOptions::default()).await.unwrap();
    let state = chorus_api::ApiState {
        search: chorus_services::search::Search::once(store.clone()).await.unwrap(),
        ..chorus_api::testutil::state(store.clone(), dir.path())
    };
    let app = chorus_api::router(std::sync::Arc::new(state));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, app.into_make_service_with_connect_info::<std::net::SocketAddr>()).await.unwrap();
    });
    placing(&store).await;
    for (who, user) in [("member", 2), ("guest", 3)] {
        let device = chorus_auth::register_device(&store, UserId::from_raw(user), "size", DeviceKind::ChorusApp).await;
        let key = device.unwrap().api_key.expose().clone();
        screens(who, &url, &key).await;
        let place = dir.path().join(who);
        std::fs::create_dir(&place).unwrap();
        phone(who, &url, &key, &place).await;
    }
}

/// A song that only streams is played for the first time: it gets its row before it sounds.
async fn placing(store: &Store) {
    let mut took = Vec::new();
    for (n, by) in ["Radiohead", "Burial", "Nobody Knows This Name", "Aphex Twin", "Portishead"].iter().enumerate() {
        let new = chorus_store::NewStream {
            stream: format!("youtube:sizeTEST00{n}").parse().unwrap(),
            title: format!("A song for measuring {n}"),
            artists: vec![chorus_store::TagArtist { name: (*by).to_owned(), join: String::new(), mbid: None }],
            album: None,
            year: None,
            duration: Some(chorus_domain::time::DurationMs(200_000)),
            place: chorus_store::TrackPlace::default(),
            explicit: false,
        };
        let began = Instant::now();
        let mut tx = store.write().await.unwrap();
        tx.materialise_stream(&new).await.unwrap();
        tx.commit().await.unwrap();
        took.push(began.elapsed());
    }
    println!("SIZE a stream gets its row: {took:.0?}");
}

/// What the web and the phone ask for as a person looks around, each five times.
async fn screens(who: &str, url: &str, key: &str) {
    let client = reqwest::Client::new();
    let get = async |path: &str| {
        let answer = client.get(format!("{url}{path}")).bearer_auth(key).send().await.unwrap();
        let ok = answer.status().is_success();
        (ok, answer.bytes().await.unwrap())
    };
    let (_, albums) = get("/api/library/albums?order=newest&limit=5").await;
    let albums: serde_json::Value = serde_json::from_slice(&albums).unwrap();
    let album = albums["items"][0]["id"].as_str().unwrap_or("none").to_owned();
    for path in [
        "/api/search?q=love&limit=30".to_owned(),
        "/api/search?q=lo&limit=30".to_owned(),
        "/api/search?q=radiohead%20karma&limit=30".to_owned(),
        "/api/listens/albums?by=recent&limit=6".to_owned(),
        "/api/listens/albums?by=most&days=30&limit=24".to_owned(),
        "/api/listens/songs?by=most&days=30&limit=50".to_owned(),
        "/api/listens/albums?by=most&limit=200".to_owned(),
        "/api/library/albums?order=newest&limit=24".to_owned(),
        "/api/library/albums?order=random&limit=24".to_owned(),
        "/api/listens?limit=500".to_owned(),
        "/api/genres".to_owned(),
        "/api/genres/index".to_owned(),
        "/api/discover/home".to_owned(),
        "/api/playlists".to_owned(),
        "/api/likes?limit=500".to_owned(),
        format!("/api/library/albums/{album}"),
        format!("/api/library/releases/{album}"),
    ] {
        let mut took = Vec::new();
        let (mut ok, mut bytes) = (true, 0);
        for _ in 0..5 {
            let began = Instant::now();
            let answer = get(&path).await;
            took.push(began.elapsed());
            (ok, bytes) = (ok && answer.0, answer.1.len());
        }
        let first = took[0];
        took.sort();
        println!(
            "SIZE {who} {} first {first:.0?} then {:.0?} {bytes} bytes ok={ok}",
            path.replace(&album, "ID"),
            took[2]
        );
    }
}

/// The phone: its first copy, the library read from its own disk, and catching up.
async fn phone(who: &str, url: &str, key: &str, dir: &std::path::Path) {
    let api = Api::new(url, key.to_owned()).unwrap();
    let mirror = Mirror::open(&dir.join("mirror.db"), url, who).await.unwrap();
    let engine = SyncEngine::new(api.clone(), mirror.clone());
    let timed = async |what: &str| {
        let began = Instant::now();
        let r = engine.pass().await.unwrap();
        println!(
            "SIZE {who} {what}: {:.1?} pages={} changes={} read={} snapshot={}",
            began.elapsed(),
            r.pages,
            r.changes,
            r.refetched,
            r.snapshot
        );
        r
    };
    timed("the first copy").await;
    for _ in 0..3 {
        let began = Instant::now();
        let library = Library::load(&mirror).await.unwrap();
        let took = began.elapsed();
        println!(
            "SIZE {who} library read: {took:.0?}, {} albums, {} songs",
            library.albums.len(),
            library.tracks.len()
        );
    }
    let latest = mirror.state().await.unwrap().cursor.unwrap();
    let back = async |by: i64| {
        let mut tx = mirror.write().await.unwrap();
        tx.set_cursor((latest - by).max(1)).await.unwrap();
        tx.commit().await.unwrap();
    };
    timed("nothing new").await;
    back(AN_HOUR).await;
    timed("an hour of changes").await;
    back(A_DAY).await;
    let r = timed("a day of changes").await;
    assert!(!r.snapshot);
    let gone: Vec<chorus_wire::catalog::ArtistProfile> = mirror.list_all(DocKind::Artist).await.unwrap();
    let mut tx = mirror.write().await.unwrap();
    for artist in gone.iter().take(1_500) {
        tx.delete(DocKey::Artist(artist.id)).await.unwrap();
    }
    tx.commit().await.unwrap();
    back(A_DAY).await;
    // While it catches up, the library is read and a mark is given: neither waits for it.
    let (r, waited) = tokio::join!(timed("a day of changes, 1,500 documents new"), async {
        let mut longest = Duration::ZERO;
        for _ in 0..20 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let began = Instant::now();
            mirror.write().await.unwrap().commit().await.unwrap();
            longest = longest.max(began.elapsed());
        }
        longest
    });
    assert!(!r.snapshot);
    println!("SIZE {who} a write waited at most {waited:.0?} meanwhile");
}
