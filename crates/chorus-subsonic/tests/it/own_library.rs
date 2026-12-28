//! Two people with a library each on one server [G-041]: a Subsonic app shows its person's library and no other.

use std::sync::Arc;

use chorus_auth::{Authenticator, ServerKey, app_password};
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::user::UserName;
use chorus_services::art::ArtCache;
use chorus_services::discover::Discover;
use chorus_services::scans::Scans;
use chorus_services::scrobble::Scrobbles;
use chorus_services::search::Search;
use chorus_services::transcode::Transcoder;
use chorus_store::NewLocalFile;
use chorus_store::testutil::{add_file, artist, file, store};
use chorus_subsonic::{SubsonicState, router};

use crate::http::json;

fn song(title: &str, by: &str, genre: &str) -> NewLocalFile {
    let mut f = file(&format!("{by}/{title}.opus"), title, 1, Codec::Opus);
    (f.tags.album, f.tags.artists, f.tags.album_artists) = (format!("{title} LP"), vec![artist(by)], vec![artist(by)]);
    f.tags.genres = vec![genre.to_owned()];
    f
}

#[tokio::test]
async fn an_app_shows_ones_own_library_alone() {
    let (store, dir) = store().await;
    add_file(&store, &song("Zephyrine", "Wexcombe", "House")).await;
    let library = store.add_library("Ben's").await.unwrap();
    let mut tx = store.write().await.unwrap();
    tx.create_user(&UserName::parse("ann").unwrap(), true).await.unwrap();
    let ben = tx.create_user(&UserName::parse("ben").unwrap(), false).await.unwrap();
    assert!(tx.use_library(ben, library).await.unwrap());
    let folder = tx.add_dir_of(Some(library), "/libraries/ben", "Ben").await.unwrap();
    let kind = DeviceKind::SubsonicApp;
    let phone = tx.create_device(ben, "phone", kind, kind.default_scopes(), true).await.unwrap();
    tx.commit().await.unwrap();
    let scan = store.begin_scan(folder).await.unwrap();
    let mut tx = store.write().await.unwrap();
    tx.upsert_local_file(&song("Marrow", "Dov", "Folk"), scan).await.unwrap();
    tx.settle_library().await.unwrap();
    tx.commit().await.unwrap();

    let key = ServerKey::load_or_create(&dir.path().join("server.key")).unwrap();
    let pw = app_password(&key, &store.device(phone).await.unwrap().unwrap());
    let media = (
        Transcoder::new("ffmpeg", dir.path().join("cache"), 1 << 20).unwrap(),
        ArtCache::new(dir.path().join("art"), 1 << 20).unwrap(),
        Discover::none(),
        None,
    );
    let search = Search::once(store.clone()).await.unwrap();
    let auth = Authenticator { store: store.clone(), key };
    let (scrobbles, scans) = (Scrobbles::new(store.clone()), Scans::new(store.clone()));
    let app = router(Arc::new(SubsonicState::new(store, search, auth, media, scrobbles, scans)));
    let auth = format!("u=ben&p={}&v=1.16.1&c=t&f=json", pw.expose());
    let ask = async |call: &str| {
        let and = if call.contains('?') { '&' } else { '?' };
        let answer = json(&app, &format!("/rest/{call}{and}{auth}")).await;
        assert_eq!(answer["status"], "ok", "{call}: {answer}");
        answer
    };

    let found = ask("search3?query=").await;
    let songs = found["searchResult3"]["song"].as_array().unwrap();
    assert_eq!(songs.len(), 1, "{found}");
    let id = |k: &str| songs[0][k].as_str().unwrap().to_owned();
    let (song, album, by) = (id("id"), id("albumId"), id("artistId"));
    for (call, says) in [
        ("getArtists".to_owned(), "Dov"),
        ("getIndexes".to_owned(), "Dov"),
        ("getMusicFolders".to_owned(), ""),
        (format!("getArtist?id={by}"), "Marrow LP"),
        (format!("getAlbum?id={album}"), "Marrow"),
        (format!("getSong?id={song}"), "Marrow"),
        ("getAlbumList2?type=newest".to_owned(), "Marrow LP"),
        ("getAlbumList2?type=alphabeticalByName".to_owned(), "Marrow LP"),
        ("getAlbumList?type=random".to_owned(), "Marrow LP"),
        ("getRandomSongs".to_owned(), "Marrow"),
        ("getGenres".to_owned(), "Folk"),
        ("getSongsByGenre?genre=Folk".to_owned(), "Marrow"),
        ("getSongsByGenre?genre=House".to_owned(), ""),
        ("getStarred2".to_owned(), ""),
        (format!("getSimilarSongs2?id={by}"), ""),
    ] {
        let text = ask(&call).await.to_string();
        assert!(text.contains(says), "{call}: {text}");
        for others in ["Zephyrine", "Wexcombe", "House"] {
            assert!(!text.contains(others), "{call} names {others} of another library: {text}");
        }
    }
    let found = ask("search3?query=zephyrine").await;
    assert_eq!(found["searchResult3"]["song"][0]["title"], "Zephyrine", "a search finds what plays: {found}");
}
