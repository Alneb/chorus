//! A person's purchases on Bandcamp against a local mock server (never bandcamp.com).

use std::time::Duration;

use axum::http::StatusCode;
use chorus_domain::retry::RetryClass;
use chorus_providers::bandcamp_buys::{BandcampBuys, Bought, Session};

use crate::mock::{Mock, Reply, Seen, ok};

const IDENTITY: &str = "7%09abc123%2Bdef456%3D";

/// A page with `data` as Bandcamp writes it into an attribute.
fn page(id: &str, data: &str) -> Reply {
    let data = data.replace('&', "&amp;").replace('"', "&quot;");
    ok(&format!(r#"<html><p data-blob="no"></p><div id="{id}" class="x" data-blob="{data}"></div></html>"#))
}

fn bandcamp(s: &Seen) -> Reply {
    let base = format!("http://{}", s.header("host").unwrap());
    if s.header("cookie").as_deref() != Some("identity=7%09abc123%2Bdef456%3D") {
        return page("HomepageApp", r#"{"pageContext":{"identity":null}}"#);
    }
    match s.path.as_str() {
        "/" => page("HomepageApp", r#"{"pageContext":{"identity":{"isLoggedIn":true,"fanUsername":"some-one"}}}"#),
        "/some-one" => page(
            "pagedata",
            &format!(
                r#"{{"fan_data":{{"fan_id":77,"is_own_page":true}},
                    "collection_data":{{"redownload_urls":{{"p1":"{base}/download?id=1&sig=a"}},"last_token":"9:a"}},
                    "wishlist_data":{{"sequence":["a5","a4"],"last_token":"5:a"}},
                    "item_cache":{{"wishlist":{{"a4":{{"band_name":"D","item_title":"Four","item_url":"https://d.example/merch/four"}},
                    "a5":{{"band_name":"C","item_title":"Five","item_url":"https://c.bandcamp.com/album/five?from=w","item_art_url":"https://f4.bcbits.com/img/a5_9.jpg"}}}},"collection":{{"77-1":{{"sale_item_type":"p","sale_item_id":1,"band_name":"A Band","item_title":"Ødes","item_url":"https://aband.bandcamp.com/album/odes?from=x"}}}}}},
                    "hidden_data":{{"redownload_urls":{{"p9":"{base}/download?id=9"}}}}}}"#
            ),
        ),
        "/api/fancollection/1/collection_items" => {
            let asked = s.json();
            assert_eq!(asked["fan_id"], 77);
            let (sale, token, more) = match asked["older_than_token"].as_str().unwrap() {
                "9:a" => ("p2", "8:a", true),
                "8:a" => ("c3", "7:a", false),
                other => panic!("asked for {other}"),
            };
            ok(&format!(
                r#"{{"items":[{{"sale_item_type":"p","sale_item_id":"2","band_name":"B","item_title":"Two","item_url":"https://b.example/merch/two"}}],"redownload_urls":{{"{sale}":"{base}/download?id={sale}"}},"last_token":"{token}","more_available":{more}}}"#
            ))
        }
        "/api/fancollection/1/wishlist_items" => {
            assert_eq!(s.json()["older_than_token"], "5:a");
            ok(r#"{"items":[{"band_name":"E","item_title":"Six","item_url":"https://e.bandcamp.com/track/six"},
                {"band_name":"C","item_title":"Five","item_url":"https://c.bandcamp.com/album/five"}],
                "last_token":"4:a","more_available":false}"#)
        }
        "/download" if s.param("id").as_deref() == Some("1") => page(
            "pagedata",
            &format!(
                r#"{{"digital_items":[{{"title":"Ødes & Tides","artist":"A Band","downloads":
                    {{"mp3-320":{{"url":"{base}/download/album?enc=mp3"}},"flac":{{"url":"{base}/download/album?enc=flac&id=1"}}}}}},
                    {{"title":"A shirt","artist":"A Band"}}],
                    "download_items":[{{"title":"Ødes & Tides","artist":"A Band","downloads":
                    {{"flac":{{"url":"{base}/download/album?enc=flac&id=1"}}}}}}]}}"#
            ),
        ),
        "/download" if s.param("id").as_deref() == Some("old") => page(
            "pagedata",
            r#"{"digital_items":null,"download_items":[{"title":"Old","artist":"A Band",
                "downloads":{"flac":{"url":"https://p4.bcbits.com/download/x"}}}]}"#,
        ),
        "/download" => page("pagedata", r#"{"digital_items":[{"title":"Not out yet","artist":"A Band"}]}"#),
        "/statdownload/album" => ok(&format!(
            r#"if ( window.Downloads ) {{ Downloads.statResult ( {{"result":"ok","download_url":"{base}/file?made=1"}} ) }};"#
        )),
        "/file" => (StatusCode::OK, vec![("content-type", "application/zip".into())], "PK the album".into()),
        _ => (StatusCode::NOT_FOUND, Vec::new(), String::new()),
    }
}

#[tokio::test]
async fn what_was_bought_is_listed_and_fetched() {
    let m = Mock::start(bandcamp).await;
    let b = BandcampBuys::new(&m.base, Duration::ZERO).unwrap();
    let session = Session::parse(IDENTITY).unwrap();
    let fan = b.who(&session).await.unwrap();
    assert_eq!(fan.name, "some-one");
    let bought = b.bought(&session, &fan).await.unwrap();
    assert_eq!(
        bought.iter().map(|b| b.key.as_str()).collect::<Vec<_>>(),
        ["c3", "p1", "p2"],
        "the hidden one stays out"
    );
    let named: Vec<_> = bought.iter().map(|b| (b.artist.as_str(), b.title.as_str())).collect();
    assert_eq!(named, [("", ""), ("A Band", "Ødes"), ("B", "Two")]);
    let at: Vec<_> =
        bought.iter().map(|b| b.shown_at.as_ref().map(chorus_domain::stream::BandcampItemUrl::as_str)).collect();
    assert_eq!(at, [None, Some("https://aband.bandcamp.com/album/odes"), None]);
    assert_eq!(b.offers(&session, &bought[0]).await.unwrap(), [], "not out yet");
    let offers = b.offers(&session, &bought[1]).await.unwrap();
    let [album] = &offers[..] else { panic!("{offers:?}") };
    assert_eq!((album.artist.as_str(), album.title.as_str(), album.format), ("A Band", "Ødes & Tides", "flac"));
    let dir = tempfile::tempdir().unwrap();
    let into = dir.path().join("album.zip");
    assert_eq!(b.fetch(&session, album, &into).await.unwrap(), 12);
    assert_eq!(std::fs::read(&into).unwrap(), b"PK the album");
    let asked: Vec<_> = m.seen().iter().rev().take(2).map(|s| format!("{}?{}", s.path, s.query)).collect();
    assert_eq!(asked, ["/file?made=1", "/statdownload/album?enc=flac&id=1&.vrs=1"]);
    assert!(b.fetch(&session, album, &into).await.is_err(), "nothing is written over");
}

#[tokio::test]
async fn files_under_the_other_name_are_offered_too() {
    let m = Mock::start(bandcamp).await;
    let b = BandcampBuys::new(&m.base, Duration::ZERO).unwrap();
    let old = Bought {
        key: "p9".into(),
        page: format!("{}/download?id=old", m.base),
        artist: String::new(),
        title: String::new(),
        shown_at: None,
    };
    let offers = b.offers(&Session::parse(IDENTITY).unwrap(), &old).await.unwrap();
    assert_eq!(offers.iter().map(|o| o.title.as_str()).collect::<Vec<_>>(), ["Old"]);
}

#[tokio::test]
async fn the_wishlist_is_read_to_its_end() {
    let m = Mock::start(bandcamp).await;
    let b = BandcampBuys::new(&m.base, Duration::ZERO).unwrap();
    let session = Session::parse(IDENTITY).unwrap();
    let wished = b.wished(&session, &b.who(&session).await.unwrap()).await.unwrap();
    let told: Vec<_> = wished.iter().map(|w| (w.artist.as_str(), w.title.as_str(), w.at.as_str())).collect();
    let five = ("C", "Five", "https://c.bandcamp.com/album/five");
    assert_eq!(told, [five, ("E", "Six", "https://e.bandcamp.com/track/six")], "each once, with a page of Bandcamp's");
    assert_eq!(wished[0].cover.as_deref(), Some("https://f4.bcbits.com/img/a5_9.jpg"));
}

#[tokio::test]
async fn a_session_that_ended_asks_for_a_new_one() {
    let m = Mock::start(bandcamp).await;
    let b = BandcampBuys::new(&m.base, Duration::ZERO).unwrap();
    let old = Session::parse("7%09an-old-session").unwrap();
    assert_eq!(b.who(&old).await.unwrap_err().class, RetryClass::Auth);
}

#[tokio::test]
async fn an_address_elsewhere_is_never_asked() {
    let m = Mock::start(|_| (StatusCode::TOO_MANY_REQUESTS, Vec::new(), String::new())).await;
    let b = BandcampBuys::new(&m.base, Duration::ZERO).unwrap();
    let session = Session::parse(IDENTITY).unwrap();
    let limited = b.who(&session).await.unwrap_err();
    assert!(matches!(limited.class, RetryClass::RateLimited { .. }), "{limited:?}");
    let elsewhere = Bought {
        key: "p1".into(),
        page: "https://bandcamp.example/download?id=1".into(),
        artist: String::new(),
        title: String::new(),
        shown_at: None,
    };
    let asked = m.seen().len();
    assert_eq!(b.offers(&session, &elsewhere).await.unwrap_err().class, RetryClass::Permanent);
    assert_eq!(m.seen().len(), asked);
}
