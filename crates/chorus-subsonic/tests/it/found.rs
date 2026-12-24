//! Songs of the streaming providers in a Subsonic app [G-179]: they follow the library's in a search, and get
//! a row when the app uses one.

use std::sync::Arc;

use axum::http::StatusCode;
use chorus_auth::{ServerKey, app_password};
use chorus_domain::device::DeviceKind;
use chorus_domain::scope::Scope;
use chorus_domain::stream::{AlbumRef, ArtistRef, ProviderId, StreamRef};
use chorus_domain::user::UserName;
use chorus_services::discover::{Canned, Discover, RemoteAlbum, RemoteArtist};
use serde_json::{Value, json};

use crate::file_server::serve;
use crate::http::{fixture_over, get, json};

const OTHER: &str = "st-ytmusic.4IJI6soiQh2";

/// "Odessa" by Caribou is in the library too.
fn canned() -> Canned {
    Canned::ytmusic(&[
        ("4IJI6soiQh1", "Odessa (Official Video)", "Caribou", 306),
        ("4IJI6soiQh2", "Odessa Steps", "Somebody", 200),
        ("4IJI6soiQh3", "Swim", "Caribou", 240),
    ])
}

fn discover(canned: Canned) -> Discover {
    Discover::new(vec![Arc::new(canned)], None)
}

fn titles(songs: &Value) -> Vec<&str> {
    songs.as_array().map(|all| all.iter().filter_map(|s| s["title"].as_str()).collect()).unwrap_or_default()
}

fn stream(id: &str) -> StreamRef {
    format!("ytmusic:{id}").parse().unwrap()
}

#[tokio::test]
async fn found_songs_follow_the_librarys_in_every_search() {
    let (app, _dir, auth, _, scrobbles) = fixture_over(discover(canned())).await;
    let ask = async |call: &str| json(&app, &format!("/rest/{call}&{auth}")).await;
    let page = ask("search3?query=odessa").await;
    let songs = &page["searchResult3"]["song"];
    assert_eq!(titles(songs), ["Odessa", "Odessa Steps"], "{page}");
    let found = &songs[1];
    assert_eq!((&found["id"], &found["coverArt"]), (&json!(OTHER), &json!(OTHER)));
    assert_eq!((&found["artist"], &found["duration"]), (&json!("Somebody"), &json!(200)));
    assert_eq!((found.get("albumId"), found.get("parent")), (None, None), "{found}");
    assert_eq!(titles(&ask("search2?query=odessa").await["searchResult2"]["song"]), ["Odessa", "Odessa Steps"]);
    let old = ask("search?any=odessa").await;
    assert_eq!(titles(&old["searchResult"]["match"]), ["Odessa", "Odessa Steps"], "{old}");
    assert_eq!(old["searchResult"]["totalHits"], 2);

    // No room, a later page, and the empty query apps read the library with: the library alone.
    assert_eq!(titles(&ask("search3?query=odessa&songCount=1").await["searchResult3"]["song"]), ["Odessa"]);
    assert_eq!(titles(&ask("search3?query=odessa&songCount=0").await["searchResult3"]["song"]), [""; 0]);
    assert_eq!(titles(&ask("search3?query=odessa&songOffset=1").await["searchResult3"]["song"]), [""; 0]);
    assert_eq!(titles(&ask("search3?query=%22%22&songCount=500").await["searchResult3"]["song"]), ["Odessa"]);

    // Read about, it has no row still. One that was never shown isn't known.
    assert_eq!(ask(&format!("getSong?id={OTHER}")).await["song"], *found);
    assert_eq!(ask("getSong?id=st-ytmusic.4IJI6soiQh9").await["error"]["code"], 70);
    assert_eq!(ask(&format!("getCoverArt?id={OTHER}")).await["error"]["code"], 70, "this one has no picture");
    assert_eq!(scrobbles.store().track_of_stream(&stream("4IJI6soiQh2")).await.unwrap(), None);
}

/// "Swim" and its maker, whom the library has not.
fn with_pages() -> Canned {
    let mut all = canned();
    let target = AlbumRef::parse(ProviderId::YtMusic, "MPREb_swim0000001").unwrap();
    let album = RemoteAlbum {
        target,
        title: "Swim".into(),
        artists: vec!["Daphni".into()],
        year: Some(2010),
        album_type: None,
        thumbnail: None,
        tracks: all.rows[1..].to_vec(),
        tags: Vec::new(),
    };
    all.artist = Some(RemoteArtist {
        target: ArtistRef::parse(ProviderId::YtMusic, "UCdaphni").unwrap(),
        name: "Daphni".into(),
        thumbnail: None,
        songs: Vec::new(),
        albums: vec![album.as_hit()],
        singles: Vec::new(),
        related: Vec::new(),
    });
    all.album = Some(album);
    all
}

#[tokio::test]
async fn found_albums_and_artists_follow_and_open() {
    let (app, _dir, auth, _, scrobbles) = fixture_over(discover(with_pages())).await;
    let ask = async |call: &str| json(&app, &format!("/rest/{call}&{auth}")).await;
    let page = ask("search3?query=swim%20daphni").await;
    let (albums, artists) = (&page["searchResult3"]["album"], &page["searchResult3"]["artist"]);
    assert_eq!(
        (&albums[0]["name"], &albums[0]["id"]),
        (&json!("Swim"), &json!("sa-ytmusic.MPREb_swim0000001")),
        "{page}"
    );
    assert_eq!((&artists[0]["name"], &artists[0]["id"]), (&json!("Daphni"), &json!("sr-ytmusic.UCdaphni")), "{page}");
    let old = ask("search2?query=swim%20daphni").await;
    assert_eq!(old["searchResult2"]["album"][0]["isDir"], true, "{old}");
    let none = ask("search3?query=swim%20daphni&albumCount=0&artistCount=0").await;
    assert_eq!((titles(&none["searchResult3"]["album"]).len(), titles(&none["searchResult3"]["artist"]).len()), (0, 0));

    let album = ask("getAlbum?id=sa-ytmusic.MPREb_swim0000001").await;
    assert_eq!(titles(&album["album"]["song"]), ["Odessa Steps", "Swim"], "{album}");
    assert_eq!((&album["album"]["songCount"], &album["album"]["song"][1]["track"]), (&json!(2), &json!(2)));
    let artist = ask("getArtist?id=sr-ytmusic.UCdaphni").await;
    assert_eq!((&artist["artist"]["albumCount"], &artist["artist"]["album"][0]["name"]), (&json!(1), &json!("Swim")));
    let folder = ask("getMusicDirectory?id=sa-ytmusic.MPREb_swim0000001").await;
    assert_eq!(titles(&folder["directory"]["child"]), ["Odessa Steps", "Swim"], "{folder}");
    assert_eq!(ask("getAlbum?id=sa-ytmusic.MPREb_nothing").await["error"]["code"], 70);
    assert_eq!(scrobbles.store().track_of_stream(&stream("4IJI6soiQh3")).await.unwrap(), None, "nothing is stored");
    assert_eq!(ask("star?id=st-ytmusic.4IJI6soiQh3").await["status"], "ok", "its songs are used like any other");
}

#[tokio::test]
async fn a_found_song_is_loved_listed_and_scrobbled_like_any_other() {
    let (app, _dir, auth, _, scrobbles) = fixture_over(discover(canned())).await;
    let ask = async |call: &str| json(&app, &format!("/rest/{call}&{auth}")).await;
    ask("search3?query=odessa").await;
    assert_eq!(ask(&format!("star?id={OTHER}")).await["status"], "ok");
    let loved = ask("getStarred2?").await;
    let song = &loved["starred2"]["song"][0];
    assert_eq!(song["title"], "Odessa Steps", "{loved}");
    let row = song["id"].as_str().unwrap();
    assert!(row.starts_with("tr-"), "it has its row now: {row}");
    // The id the app kept names the same song.
    assert_eq!(ask(&format!("getSong?id={OTHER}")).await["song"]["id"], *row);
    assert_eq!(ask(&format!("unstar?id={OTHER}")).await["status"], "ok");
    assert_eq!(titles(&ask("getStarred2?").await["starred2"]["song"]), [""; 0]);

    // A song nobody searched for since the server started is asked for by its id.
    let made = ask(&format!("createPlaylist?name=Night&songId={OTHER}&songId=st-ytmusic.4IJI6soiQh3")).await;
    assert_eq!(titles(&made["playlist"]["entry"]), ["Odessa Steps", "Swim"], "{made}");
    let list = made["playlist"]["id"].as_str().unwrap();
    let added = ask(&format!("updatePlaylist?playlistId={list}&songIdToAdd=st-ytmusic.4IJI6soiQh1")).await;
    assert_eq!(added["status"], "ok", "{added}");
    let entries = ask(&format!("getPlaylist?id={list}")).await;
    assert_eq!(entries["playlist"]["songCount"], 3, "{entries}");

    assert_eq!(ask(&format!("scrobble?id={OTHER}&submission=true")).await["status"], "ok");
    let track = scrobbles.store().track_of_stream(&stream("4IJI6soiQh2")).await.unwrap().unwrap();
    assert!(scrobbles.store().track(track).await.unwrap().is_some());
    let gone = ask("star?id=st-ytmusic.4IJI6soiQh9").await;
    assert_eq!(gone["error"]["code"], 70, "{gone}");
}

#[tokio::test]
async fn a_found_song_plays_when_pressed() {
    let sound: Vec<u8> = (0..60_000_u32).map(|i| u8::try_from(i % 251).unwrap()).collect();
    let url = serve(sound.clone()).await;
    let (app, _dir, auth, _, _) = fixture_over(discover(canned().playing(url, "webm", Vec::new()))).await;
    json(&app, &format!("/rest/search3?{auth}&query=odessa")).await;
    let uri = format!("/rest/stream?{auth}&id={OTHER}&format=raw");
    assert_eq!(get(&app, &uri, None).await, (StatusCode::OK, sound.clone()));
    let part = get(&app, &uri, Some("bytes=40000-")).await;
    assert_eq!(part, (StatusCode::PARTIAL_CONTENT, sound[40_000..].to_vec()));
}

#[tokio::test]
async fn a_device_that_may_not_stream_gets_the_library_alone() {
    let (app, dir, _, _, scrobbles) = fixture_over(discover(canned())).await;
    let store = scrobbles.store();
    let mut tx = store.write().await.unwrap();
    let bob = tx.create_user(&UserName::parse("bob").unwrap(), false).await.unwrap();
    let scopes = [Scope::Library, Scope::Playlists];
    let device = tx.create_device(bob, "list", DeviceKind::SubsonicApp, &scopes, true).await.unwrap();
    tx.commit().await.unwrap();
    let key = ServerKey::load_or_create(&dir.path().join("server.key")).unwrap();
    let password = app_password(&key, &store.device(device).await.unwrap().unwrap());
    let auth = format!("u=bob&p={}&v=1.16.1&c=t&f=json", password.expose());
    let page = json(&app, &format!("/rest/search3?{auth}&query=odessa")).await;
    assert_eq!(titles(&page["searchResult3"]["song"]), ["Odessa"], "{page}");
    assert_eq!(json(&app, &format!("/rest/star?{auth}&id={OTHER}")).await["error"]["code"], 70);
    let album = json(&app, &format!("/rest/getAlbum?{auth}&id=sa-ytmusic.MPREb_swim0000001")).await;
    assert_eq!(album["error"]["code"], 70, "{album}");
}
