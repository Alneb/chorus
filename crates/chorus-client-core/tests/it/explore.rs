//! What a UI shows beyond lists, against a real chorusd: the search choice (server online, the
//! mirror offline or when the server can't answer), artist and album pages from the mirror,
//! covers (a cover the server doesn't have is remembered), the account settings round trip.

use crate::support;
use std::time::Duration;

use chorus_client_core::account_settings::{self, Net};
use chorus_client_core::cover::Of;
use chorus_client_core::credentials::Stored;
use chorus_client_core::explore::{self, Kind};
use chorus_client_core::library::{Hit, Library};
use chorus_client_core::search::{self, Mode, Source};
use chorus_client_core::session::{self, Account, Audio, Options, SyncView};
use chorus_domain::quality::Quality;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn search_pages_covers_and_settings() {
    let server = support::start().await;
    let data = tempfile::tempdir().unwrap();
    let account = Account {
        server: server.url.clone(),
        stored: Stored {
            user: "owner".into(),
            device_name: "laptop TUI".into(),
            device_id: chorus_domain::id::Uid::from_u128(7),
            api_key: server.key.clone(),
            gate: None,
        },
    };
    let opts = Options { audio: Audio::None, connect: false, data_dir: data.path().to_owned(), music_dir: None };
    let (session, streams) = session::start(&account, &opts).await.unwrap();
    let mut sync = streams.sync.clone();
    tokio::time::timeout(Duration::from_secs(10), sync.wait_for(SyncView::synced)).await.unwrap().unwrap();
    let lib = Library::load(session.client.reads()).await.unwrap();
    let artist = lib.artists[0].id;
    let album = lib.artists[0].albums[0];
    let second = server.tracks[1].0;

    // Online: the server answers; offline: the mirror, with the same kinds of hits.
    let online = search::search(&session.client, &lib, "near", Mode::Auto).await.unwrap();
    assert_eq!(online.source, Source::Server);
    let offline = search::search(&session.client, &lib, "near", Mode::Offline).await.unwrap();
    assert_eq!((offline.source, offline.hits.as_slice()), (Source::Mirror, &[Hit::Track(second)][..]));

    // Pages, from the mirror.
    let page = explore::artist_page(session.client.reads(), artist).await.unwrap();
    assert_eq!(page.name, "Burial");
    assert_eq!(page.sections[0].kind, Kind::Album);
    assert_eq!(page.sections[0].albums[0].title, "Untrue");
    let a = explore::album_page(session.client.reads(), album, None).await.unwrap();
    assert_eq!((a.title.as_str(), a.editions.len(), a.tracks.len()), ("Untrue", 1, 2));
    // The default edition, else (a store that hasn't settled one) the first.
    assert_eq!(a.shown, Some(a.editions[0].id));
    assert_eq!(a.tracks[1].title, "Near Dark");
    let copies = explore::copies(session.client.reads(), a.tracks[1].recording).await.unwrap();
    assert_eq!(copies.len(), 1);
    assert!(copies[0].plays_by_default, "{copies:?}");

    // Covers: the test library has none; the answer is remembered, not re-asked.
    let edition = lib.cover_of(Hit::Album(album)).expect("the album has a cover URL");
    assert!(session.covers.load(edition).await.unwrap().is_none());
    assert!(session.covers.dir().join(format!("{edition}.none")).exists());
    // The artist has no portrait: the album stands for them.
    let Of::Edition(otherwise) = edition else { panic!("an album's cover is an edition's") };
    let portrait = lib.cover_of(Hit::Artist(artist)).unwrap();
    assert_eq!(portrait, Of::Artist { artist, otherwise });
    assert!(session.covers.load(portrait).await.unwrap().is_none());
    assert!(session.covers.dir().join(format!("artist-{artist}.none")).exists());
    assert_eq!(lib.cover_of(Hit::Track(second)), Some(edition));

    // Settings: read from the mirror, written through the server.
    let now = account_settings::current(&session.client).await.unwrap();
    let after =
        account_settings::set_quality(&session.client, now.stream_quality, Net::Mobile, Quality::Low).await.unwrap();
    assert_eq!((after.stream_quality.wifi, after.stream_quality.mobile), (now.stream_quality.wifi, Quality::Low));
    let patch = chorus_wire::settings::UserSettingsPatch { show_hidden: Some(true), ..Default::default() };
    assert!(account_settings::change(&session.client, &patch).await.unwrap().show_hidden);
    session.shutdown().await;
}
