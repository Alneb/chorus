//! What somebody bought, from their account at a pretend Bandcamp into their library [G-219].

use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;

use axum::http::{HeaderMap, StatusCode, Uri};
use chorus_auth::ServerKey;
use chorus_auth::seal::Sealer;
use chorus_domain::id::UserId;
use chorus_domain::user::UserName;
use chorus_services::bandcamp::{BandcampBuys, BandcampError, Purchases, SaleState};
use chorus_services::scans::Scans;
use chorus_services::uploads::Uploads;
use chorus_store::Store;

/// Two songs and a cover, packed.
fn album(dir: &Path) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let song = dir.join("song.wav");
    for (name, millis) in [("A Band - Tides - 01 One.wav", 100), ("A Band - Tides - 02 Two.wav", 200)] {
        chorus_services::testutil::wav_of(&song, millis);
        zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(&std::fs::read(&song).unwrap()).unwrap();
        std::fs::remove_file(&song).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// Bandcamp, with one album of this account; `cookie`: the sign-in it knows; `downloads`: how it answers whoever comes
/// for one.
async fn shop(cookie: &'static str, album: Vec<u8>, downloads: Arc<AtomicU16>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let at = base.clone();
    let page = |id: &str, data: serde_json::Value| {
        let data = data.to_string().replace('&', "&amp;").replace('"', "&quot;");
        format!(r#"<div id="{id}" data-blob="{data}"></div>"#).into_bytes()
    };
    let answer = move |uri: Uri, headers: HeaderMap| {
        let known = headers.get("cookie").is_some_and(|c| c.as_bytes() == format!("identity={cookie}").as_bytes());
        let who = known.then(|| serde_json::json!({"isLoggedIn": true, "fanUsername": "some-one"}));
        let sale =
            serde_json::json!({"sale_item_type": "p", "sale_item_id": 1, "band_name": "A Band", "item_title": "Tides"});
        let refused = StatusCode::from_u16(downloads.load(Ordering::Relaxed)).unwrap();
        let body = match uri.path() {
            "/download" if !refused.is_success() => return std::future::ready((refused, Vec::new())),
            "/" => page("HomepageApp", serde_json::json!({"pageContext": {"identity": who}})),
            "/some-one" => page(
                "pagedata",
                serde_json::json!({
                    "fan_data": {"fan_id": 77, "is_own_page": true},
                    "collection_data": {"redownload_urls": {"p1": format!("{at}/download?id=1")}, "last_token": "9:a"},
                    "item_cache": {"collection": {"77-1": sale}},
                }),
            ),
            "/api/fancollection/1/collection_items" => {
                br#"{"items":[],"redownload_urls":{},"last_token":"9:a","more_available":false}"#.to_vec()
            }
            "/download" => page(
                "pagedata",
                serde_json::json!({"digital_items": [
                    {"title": "Tides", "artist": "A Band", "downloads": {"flac": {"url": format!("{at}/download/album?enc=flac&id=1")}}}
                ]}),
            ),
            "/statdownload/album" => format!(r#"{{"result":"ok","download_url":"{at}/file"}}"#).into_bytes(),
            "/file" => album.clone(),
            _ => return std::future::ready((StatusCode::NOT_FOUND, Vec::new())),
        };
        std::future::ready((StatusCode::OK, body))
    };
    let app = axum::Router::new().fallback(answer);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    base
}

async fn new_user(store: &Store) -> UserId {
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&UserName::parse("ann").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    user
}

fn songs_in(dir: &Path) -> usize {
    let entries = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path());
    entries
        .map(|p| if p.is_dir() { songs_in(&p) } else { usize::from(p.extension().is_some_and(|e| e == "wav")) })
        .sum()
}

const SIGN_IN: &str = "7%09abc-of-a-browser";

/// The purchases of `store`, at a pretend Bandcamp.
async fn purchases(store: &Store, dir: &Path, downloads: Arc<AtomicU16>) -> Purchases {
    let base = shop(SIGN_IN, album(dir), downloads).await;
    let key = ServerKey::load_or_create(&dir.join("server.key")).unwrap();
    Purchases::new(
        store.clone(),
        Uploads::new(store.clone(), Scans::new(store.clone())),
        BandcampBuys::new(&base, Duration::ZERO).unwrap(),
        Sealer::for_sinks(&key),
        dir.join("spool"),
    )
}

#[tokio::test]
async fn a_purchase_comes_into_the_library_when_it_is_asked_for() {
    let (store, dir) = chorus_store::testutil::store_with_lib().await;
    let ann = new_user(&store).await;
    let bandcamp = purchases(&store, dir.path(), Arc::new(AtomicU16::new(200))).await;
    let spool = dir.path().join("spool");
    assert!(matches!(bandcamp.want(ann, None).await, Err(BandcampError::NotConnected)));
    assert!(matches!(bandcamp.connect(ann, "8%09another-browser").await, Err(BandcampError::SignedOut(_))));
    assert!(bandcamp.of(ann).await.unwrap().is_none(), "a sign-in that isn't known isn't kept");

    assert_eq!(bandcamp.connect(ann, SIGN_IN).await.unwrap(), "some-one");
    bandcamp.pass().await.unwrap();
    let (account, sales) = bandcamp.of(ann).await.unwrap().unwrap();
    assert_eq!(account.failure, None);
    assert!(!format!("{account:?}").contains("abc"), "the sign-in is told to nobody");
    let [sale] = &sales[..] else { panic!("{sales:?}") };
    assert_eq!((sale.listed.title.as_str(), sale.state), ("Tides", SaleState::There));
    let lib = dir.path().join("lib");
    assert_eq!(songs_in(&lib), 0, "the first list fetches nothing");

    assert_eq!(bandcamp.want(ann, None).await.unwrap(), 1);
    bandcamp.pass().await.unwrap();
    let sales = bandcamp.of(ann).await.unwrap().unwrap().1;
    assert_eq!((sales[0].state, sales[0].reason.as_deref()), (SaleState::Done, None));
    assert_eq!(songs_in(&lib), 2);
    assert_eq!(std::fs::read_dir(&spool).unwrap().count(), 0, "nothing is left behind");
    assert_eq!(bandcamp.want(ann, None).await.unwrap(), 0, "it is here");
}

/// What goes wrong is said where it can be read, and what waits comes once Bandcamp answers again.
#[tokio::test]
async fn a_bandcamp_that_refuses_is_left_alone_and_a_lost_sign_in_is_told() {
    let (store, dir) = chorus_store::testutil::store_with_lib().await;
    let ann = new_user(&store).await;
    let downloads = Arc::new(AtomicU16::new(429));
    let bandcamp = purchases(&store, dir.path(), downloads.clone()).await;
    bandcamp.connect(ann, SIGN_IN).await.unwrap();
    bandcamp.pass().await.unwrap();
    bandcamp.want(ann, None).await.unwrap();
    bandcamp.pass().await.unwrap();
    let (account, sales) = bandcamp.of(ann).await.unwrap().unwrap();
    assert!(account.failure.unwrap().contains("wants a pause"));
    assert!(account.due_at.is_some(), "it goes on by itself");
    assert_eq!((sales[0].state, sales[0].attempts), (SaleState::Waiting, 0), "no fault of the purchase");
    downloads.store(200, Ordering::Relaxed);
    bandcamp.pass().await.unwrap();
    assert_eq!(bandcamp.of(ann).await.unwrap().unwrap().1[0].state, SaleState::Waiting, "not before its time");

    downloads.store(401, Ordering::Relaxed);
    bandcamp.connect(ann, SIGN_IN).await.unwrap();
    bandcamp.pass().await.unwrap();
    let (account, sales) = bandcamp.of(ann).await.unwrap().unwrap();
    assert!(account.failure.unwrap().contains("connect the account again"));
    assert_eq!((account.due_at, sales[0].state), (None, SaleState::Waiting));

    downloads.store(404, Ordering::Relaxed);
    bandcamp.connect(ann, SIGN_IN).await.unwrap();
    bandcamp.pass().await.unwrap();
    let (account, sales) = bandcamp.of(ann).await.unwrap().unwrap();
    assert_eq!((account.failure, sales[0].state), (None, SaleState::Failed));
    assert_eq!(sales[0].reason.as_deref(), Some("Bandcamp answered 404 Not Found"));

    downloads.store(200, Ordering::Relaxed);
    bandcamp.want(ann, None).await.unwrap();
    bandcamp.pass().await.unwrap();
    assert_eq!(bandcamp.of(ann).await.unwrap().unwrap().1[0].state, SaleState::Done);
}
