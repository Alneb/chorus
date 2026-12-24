//! Songs of the streaming providers in a Jellyfin app [G-179]: they follow the library's in a search, and get a row
//! when the app uses one.

use std::sync::Arc;

use axum::http::StatusCode;
use chorus_domain::device::DeviceKind;
use chorus_domain::scope::Scope;
use chorus_domain::stream::{AlbumRef, ArtistRef, ProviderId, StreamRef};
use chorus_domain::user::UserName;
use chorus_services::discover::guid::guid;
use chorus_services::discover::{Canned, Discover, RemoteAlbum, RemoteArtist};
use serde_json::{Value, json};

use crate::file_server::serve;
use crate::http::{World, id, names, world_over};

const SEARCH: &str = "/Items?IncludeItemTypes=Audio&Recursive=true&SearchTerm=odessa";
const LOVED: &str = "/Items?IncludeItemTypes=Audio&Filters=IsFavorite";

/// "Odessa" by Burial is in the library too.
fn canned() -> Canned {
    Canned::ytmusic(&[
        ("4IJI6soiQh1", "Odessa (Official Video)", "Burial", 201),
        ("4IJI6soiQh2", "Odessa Steps", "Somebody", 200),
        ("4IJI6soiQh3", "Swim", "Caribou", 240),
    ])
}

fn discover() -> Discover {
    Discover::new(vec![Arc::new(canned())], None)
}

fn stream(video: &str) -> StreamRef {
    format!("ytmusic:{video}").parse().unwrap()
}

/// The id an app has for a found song.
fn of(w: &World, video: &str) -> String {
    guid(&w.door.key, &stream(video)).simple().to_string()
}

async fn has_row(w: &World, video: &str) -> bool {
    w.store.track_of_stream(&stream(video)).await.unwrap().is_some()
}

async fn status(w: &World, method: &str, path: &str, auth: &str) -> StatusCode {
    w.send(method, path, auth, None).await.0
}

#[tokio::test]
async fn found_songs_follow_the_librarys_and_reading_stores_nothing() {
    let w = world_over(discover()).await;
    let (auth, _) = w.sign_in().await;
    let page = w.get(&format!("{SEARCH}&Limit=20&Fields=MediaSources"), &auth).await;
    assert_eq!((names(&page), &page["TotalRecordCount"]), (vec!["Odessa", "Odessa Steps"], &json!(2)), "{page}");
    let found = &page["Items"][1];
    let steps = of(&w, "4IJI6soiQh2");
    assert_eq!((id(found), &found["MediaSources"][0]["Id"]), (steps.as_str(), &json!(steps)));
    assert_eq!((&found["Artists"], &found["RunTimeTicks"]), (&json!(["Somebody"]), &json!(2_000_000_000_u64)));
    assert_eq!((found.get("AlbumId"), &found["ArtistItems"]), (None, &json!([])), "nothing to open");
    let mixed = w.get("/Items?IncludeItemTypes=Audio,MusicAlbum&SearchTerm=odessa", &auth).await;
    assert_eq!(names(&mixed), ["Odessa", "Odessa Steps"]);

    // No room, a later page, only loves, and a list nobody searches: the library alone.
    for alone in ["&Limit=1", "&StartIndex=1", "&Limit=0", "&Filters=IsFavorite"] {
        let page = w.get(&format!("{SEARCH}{alone}"), &auth).await;
        assert!(!names(&page).contains(&"Odessa Steps"), "{alone}: {page}");
    }
    assert_eq!(w.get("/Items?IncludeItemTypes=Audio", &auth).await["TotalRecordCount"], 3);

    // Read about, it has no row still. One that was never shown isn't known.
    assert_eq!(w.get(&format!("/Items/{steps}"), &auth).await["Name"], "Odessa Steps");
    assert_eq!(names(&w.get(&format!("/Items?Ids={steps}"), &auth).await), ["Odessa Steps"]);
    assert_eq!(names(&w.get(&format!("/Items/{steps}/Similar"), &auth).await), Vec::<String>::new());
    for nothing in ["Items/{}/Images/Primary", "Audio/{}/Lyrics"] {
        let path = format!("/{}", nothing.replace("{}", &steps));
        assert_eq!(status(&w, "GET", &path, &auth).await, StatusCode::NOT_FOUND, "{path}");
    }
    let unseen = format!("/Items/{}", of(&w, "4IJI6soiQh3"));
    assert_eq!(status(&w, "GET", &unseen, &auth).await, StatusCode::NOT_FOUND);
    assert_eq!(status(&w, "DELETE", &format!("/UserFavoriteItems/{steps}"), &auth).await, StatusCode::NOT_FOUND);
    assert!(!has_row(&w, "4IJI6soiQh2").await);
}

#[tokio::test]
async fn found_albums_and_artists_follow_and_open() {
    let mut all = canned();
    let album = RemoteAlbum {
        target: AlbumRef::parse(ProviderId::YtMusic, "MPREb_swim0000001").unwrap(),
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
        songs: vec![all.rows[2].clone()],
        albums: vec![album.as_hit()],
        singles: Vec::new(),
        related: Vec::new(),
    });
    all.album = Some(album);
    let w = world_over(Discover::new(vec![Arc::new(all)], None)).await;
    let (auth, _) = w.sign_in().await;
    let search = "Recursive=true&SearchTerm=swim%20daphni";
    let albums = w.get(&format!("/Items?IncludeItemTypes=MusicAlbum&{search}"), &auth).await;
    assert_eq!(names(&albums), ["Swim"], "{albums}");
    let artists = w.get(&format!("/Artists?{search}"), &auth).await;
    assert_eq!(names(&artists), ["Daphni"], "{artists}");
    let (album, artist) = (id(&albums["Items"][0]).to_owned(), id(&artists["Items"][0]).to_owned());

    assert_eq!(w.get(&format!("/Items/{album}"), &auth).await["Type"], "MusicAlbum");
    let songs = w.get(&format!("/Items?ParentId={album}"), &auth).await;
    assert_eq!(names(&songs), ["Odessa Steps", "Swim"], "{songs}");
    assert_eq!(songs["Items"][1]["IndexNumber"], 2);
    let theirs = w.get(&format!("/Items?IncludeItemTypes=MusicAlbum&AlbumArtistIds={artist}"), &auth).await;
    assert_eq!(names(&theirs), ["Swim"], "{theirs}");
    let top = w.get(&format!("/Items?IncludeItemTypes=Audio&ArtistIds={artist}"), &auth).await;
    assert_eq!(names(&top), ["Swim"], "{top}");
    assert!(!has_row(&w, "4IJI6soiQh3").await, "nothing is stored");
}

#[tokio::test]
async fn a_found_song_is_loved_and_listed_and_keeps_its_id() {
    let mut w = world_over(discover()).await;
    let (auth, _) = w.sign_in().await;
    w.get(SEARCH, &auth).await;
    let (steps, swim) = (of(&w, "4IJI6soiQh2"), of(&w, "4IJI6soiQh3"));
    let heart = format!("/UserFavoriteItems/{steps}");
    let marked = w.json("POST", &heart, &auth, None).await;
    assert_eq!((&marked["IsFavorite"], &marked["ItemId"]), (&json!(true), &json!(steps)));
    let loved = w.get(LOVED, &auth).await;
    assert_eq!(names(&loved), ["Odessa Steps"]);
    let row = id(&loved["Items"][0]).to_owned();
    assert_ne!(row, steps, "it has its row now");

    // The id the app kept names the same song, and is answered as it was asked, after a restart too.
    w.restart(discover()).await;
    let item = w.get(&format!("/Items/{steps}"), &auth).await;
    assert_eq!((id(&item), &item["UserData"]["IsFavorite"]), (steps.as_str(), &json!(true)));
    let both = w.get(&format!("/Items?Ids={steps},{row}"), &auth).await;
    assert_eq!((id(&both["Items"][0]), id(&both["Items"][1])), (steps.as_str(), row.as_str()));
    assert_eq!(w.json("DELETE", &heart, &auth, None).await["IsFavorite"], false);
    assert_eq!(names(&w.get(LOVED, &auth).await), Vec::<String>::new());

    // One that nobody searched for since then is asked for by its id.
    let new = json!({ "Name": "Night", "Ids": [steps, swim] });
    let made = w.json("POST", "/Playlists", &auth, Some(new)).await;
    let list = format!("/Playlists/{}/Items", id(&made));
    assert_eq!(names(&w.get(&list, &auth).await), ["Odessa Steps", "Swim"]);
    let more = format!("{list}?Ids={}", of(&w, "4IJI6soiQh1"));
    w.json("POST", &more, &auth, None).await;
    assert_eq!(w.get(&list, &auth).await["TotalRecordCount"], 3);
    let gone = format!("{list}?Ids={}", of(&w, "4IJI6soiQh9"));
    assert_eq!(status(&w, "POST", &gone, &auth).await, StatusCode::NOT_FOUND, "its service has no such song");
}

#[tokio::test]
async fn a_found_song_plays_and_is_reported() {
    let sound: Vec<u8> = (0..60_000_u32).map(|i| u8::try_from(i % 251).unwrap()).collect();
    let url = serve(sound.clone()).await;
    let playing = canned().playing(url, "webm", Vec::new());
    let w = world_over(Discover::new(vec![Arc::new(playing)], None)).await;
    let (auth, _) = w.sign_in().await;
    // Both are shown.
    w.get(SEARCH, &auth).await;
    w.get("/Items?IncludeItemTypes=Audio&SearchTerm=caribou", &auth).await;
    let (steps, swim) = (of(&w, "4IJI6soiQh2"), of(&w, "4IJI6soiQh3"));
    let info = w.get(&format!("/Items/{steps}/PlaybackInfo"), &auth).await;
    assert_eq!(
        (&info["MediaSources"][0]["Id"], &info["MediaSources"][0]["Container"]),
        (&json!(steps), &json!("webm"))
    );
    for path in ["Items/{}/File", "Audio/{}/stream?static=true", "Audio/{}/universal?Container=webm"] {
        let path = format!("/{}", path.replace("{}", &steps));
        assert_eq!(w.send("GET", &path, &auth, None).await, (StatusCode::OK, sound.clone()), "{path}");
    }
    let (_, list) = w.send("GET", &format!("/Audio/{steps}/main.m3u8?audioBitRate=128000"), &auth, None).await;
    assert!(String::from_utf8(list).unwrap().contains("\nhls1/main/0.mp3?"), "in pieces");

    let queue = json!([{ "Id": steps }, { "Id": swim }, { "Id": of(&w, "4IJI6soiQh9") }]);
    let report = json!({ "ItemId": steps, "PositionTicks": 0, "NowPlayingQueue": queue });
    assert!(!has_row(&w, "4IJI6soiQh3").await);
    w.json("POST", "/Sessions/Playing", &auth, Some(report)).await;
    assert!(has_row(&w, "4IJI6soiQh3").await, "a queued song is used");
    let mix = w.get(&format!("/Items/{steps}/InstantMix?Limit=5"), &auth).await;
    assert_eq!(names(&mix)[0], "Odessa Steps");
}

#[tokio::test]
async fn a_device_that_may_not_stream_gets_the_library_alone() {
    let w = world_over(discover()).await;
    let mut tx = w.store.write().await.unwrap();
    let bob = tx.create_user(&UserName::parse("bob").unwrap(), false).await.unwrap();
    let scopes = [Scope::Library, Scope::Playlists];
    let device = tx.create_device(bob, "list", DeviceKind::JellyfinApp, &scopes, false).await.unwrap();
    let (key, hash) = chorus_auth::new_api_key().unwrap();
    tx.add_api_key(device, &hash).await.unwrap();
    tx.commit().await.unwrap();
    let auth = format!(r#"MediaBrowser Token="{}""#, key.expose());
    let page: Value = w.get(SEARCH, &auth).await;
    assert_eq!(names(&page), ["Odessa"], "{page}");
    let heart = format!("/UserFavoriteItems/{}", of(&w, "4IJI6soiQh2"));
    assert_eq!(status(&w, "POST", &heart, &auth).await, StatusCode::NOT_FOUND);
}
