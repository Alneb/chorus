//! Genres' words from Last.fm (`LastFmWords`), against a local mock (never the real Last.fm, never real credentials).

use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use chorus_auth::ServerKey;
use chorus_auth::seal::Sealer;
use chorus_domain::retry::RetryClass;
use chorus_domain::secret::Secret;
use chorus_metadata::neighbours::Liked;
use chorus_metadata::words::{Named, PeoplesWords, Standing};
use chorus_server::lastfm_app::{LastFmApp, LastFmSlot};
use chorus_server::lastfm_words::LastFmWords;
use chorus_server::sinks::SinkConfig;

use crate::mock::{Mock, ok};

fn asking(m: &Mock, key: Option<&str>, every: Duration) -> LastFmWords {
    LastFmWords::paced(config(m, key), every)
}

fn config(m: &Mock, key: Option<&str>) -> Arc<SinkConfig> {
    let url = format!("{}/2.0", m.base);
    let secret = |s: &str| Secret::new(s.to_owned());
    let app = key.map(|k| Arc::new(LastFmApp::new(url.clone(), url.clone(), secret(k), secret("test-shared-secret"))));
    let lastfm = LastFmSlot::new(url.clone(), url, app);
    Arc::new(SinkConfig { lb_url: m.base.clone(), lastfm })
}

fn untrue() -> Named {
    Named::Album { artist: "Burial".into(), title: "Untrue".into() }
}

#[tokio::test]
async fn it_asks_by_name_with_the_servers_key_and_nobodys_account() {
    let m = Mock::start(|_| ok(r#"{"toptags":{"tag":[{"count":100,"name":"dubstep"}]}}"#)).await;
    let every = Duration::from_millis(80);
    let words = asking(&m, Some("test-api-key"), every);
    assert_eq!(words.standing(), Standing::Ready);
    let start = std::time::Instant::now();
    assert_eq!(words.words(&untrue()).await.unwrap(), [("dubstep".to_owned(), 100)]);
    words.words(&Named::Artist { artist: "Burial".into() }).await.unwrap();
    words.words(&Named::Song { artist: "Burial".into(), title: "Raver".into() }).await.unwrap();
    assert!(start.elapsed() >= every * 2, "one after another, with a pause");
    let methods: Vec<_> = m.seen().iter().map(|s| s.param("method").unwrap()).collect();
    assert_eq!(methods, ["album.getTopTags", "artist.getTopTags", "track.getTopTags"]);
    for s in m.seen() {
        assert_eq!((s.path.as_str(), s.param("api_key").as_deref()), ("/2.0/", Some("test-api-key")));
        assert_eq!((s.param("sk"), s.param("user")), (None, None));
    }
}

#[tokio::test]
async fn without_a_key_it_says_so_and_asks_nobody() {
    let m = Mock::start(|_| ok("{}")).await;
    let words = asking(&m, None, Duration::ZERO);
    assert_eq!(words.standing(), Standing::NoKey);
    assert_eq!(words.words(&untrue()).await.unwrap(), []);
    assert!(m.seen().is_empty());
}

/// Last.fm wants an API account of a Pro user for this: the refusal is remembered.
#[tokio::test]
async fn a_refused_key_rests() {
    let m =
        Mock::start(|_| (StatusCode::FORBIDDEN, Vec::new(), r#"{"error":33,"message":"Pro only"}"#.to_owned())).await;
    let (store, dir) = chorus_store::testutil::store().await;
    let words = asking(&m, Some("test-api-key"), Duration::ZERO).remembering(store.clone());
    assert_eq!(words.words(&untrue()).await.unwrap_err().class, RetryClass::Auth);
    assert_eq!(words.standing(), Standing::Resting);

    // Over a restart too: Last.fm had been asked again, and had refused, at every start. Another key is asked with.
    let sealer = Sealer::for_sinks(&ServerKey::load_or_create(&dir.path().join("key")).unwrap());
    let started = async |key: &str| {
        let config = config(&m, Some(key));
        config.lastfm.load(&store, &sealer).await.unwrap();
        LastFmWords::new(config).standing()
    };
    assert_eq!(started("test-api-key").await, Standing::Resting);
    assert_eq!(started("another-key").await, Standing::Ready);
}

#[tokio::test]
async fn who_is_played_alike_is_asked_by_the_id_and_then_by_a_sure_name() {
    let m = Mock::start(|s| match s.param("artist").as_deref() {
        Some("Burial") => ok(r#"{"similarartists":{"artist":[{"name":"Kode9","match":"0.5"}]}}"#),
        _ => ok(r#"{"error":6,"message":"not found"}"#),
    })
    .await;
    let words = asking(&m, Some("test-api-key"), Duration::ZERO);
    assert_eq!(words.liked("an-id", None).await.unwrap(), []);
    let kode9 = Liked { mbid: None, name: "Kode9".into(), near: 500 };
    assert_eq!(words.liked("an-id", Some("Burial")).await.unwrap(), [kode9]);
    let asked: Vec<_> = m.seen().iter().map(|s| (s.param("mbid"), s.param("artist"))).collect();
    let id = || (Some("an-id".to_owned()), None);
    assert_eq!(asked, [id(), id(), (None, Some("Burial".to_owned()))]);
    let without = asking(&m, None, Duration::ZERO);
    assert!(without.liked("an-id", None).await.is_err(), "no answer, not an empty one");
}
