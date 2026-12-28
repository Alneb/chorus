//! What a guest is told of songs they never reached (docs/design/GUESTS.md §What a guest is not told): the same as of
//! songs that are nowhere. And that what is theirs stays theirs when others touch the same rows.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chorus_api::mode::Deployment;
use chorus_api::{ApiState, router};
use chorus_domain::audio::Codec;
use chorus_domain::entity::{Recording, Track};
use chorus_domain::id::{Id, UserId};
use chorus_domain::lyrics::{LyricsKind, Version};
use chorus_domain::scope::Scope;
use chorus_domain::stream::{AlbumRef, ProviderId};
use chorus_domain::time::UnixMs;
use chorus_domain::user::UserName;
use chorus_services::Services;
use chorus_services::discover::{Canned, Discover, RemoteAlbum, StreamCache};
use chorus_services::playlists::Finder;
use chorus_store::Store;
use chorus_store::testutil::{DIR, add_file, file};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common::{self, req};
use crate::{discover, scopes};

/// The owner's library (one song of it is at the provider too) and a guest beside it.
pub struct World {
    app: Router,
    pub state: Arc<ApiState>,
    pub store: Store,
    pub owner: String,
    pub guest: String,
    pub guest_id: UserId,
    kept: StreamCache,
    /// The library's songs the provider doesn't have.
    hidden: [(Id<Recording>, Id<Track>); 2],
    dir: tempfile::TempDir,
}

impl World {
    pub async fn new() -> Self {
        let songs = [("4IJI6soiQhI", "Archangel", "Burial", 200), ("1lyu1KKwC74", "Karma Police", "Radiohead", 264)];
        Self::of(&songs).await
    }

    pub async fn of(songs: &[(&str, &str, &str, u64)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = common::store(dir.path()).await;
        add_file(&store, &file("Sync/Burial/Untrue/02.opus", "Archangel", 2, Codec::Opus)).await;
        let hidden = [
            add_file(&store, &file("Sync/Burial/Untrue/04.opus", "Ghost Hardware", 4, Codec::Opus)).await,
            add_file(&store, &file("Sync/Burial/Untrue/05.opus", "Endorphin", 5, Codec::Opus)).await,
        ];
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&UserName::parse("owner").unwrap(), true).await.unwrap();
        let guest_id = tx.create_user(&UserName::parse("friend").unwrap(), false).await.unwrap();
        tx.set_guest(guest_id, true).await.unwrap();
        tx.commit().await.unwrap();
        let (owner, guest) = (common::session(&store, owner).await, common::session(&store, guest_id).await);

        let (url, _) = discover::cdn(dir.path()).await;
        let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
        let mut canned = Canned::ytmusic(songs).playing(url, "webm", Vec::new());
        canned.album = Some(RemoteAlbum {
            target: AlbumRef::parse(ProviderId::YtMusic, "PLsomebodys").unwrap(),
            title: "Somebody's evening".into(),
            artists: Vec::new(),
            year: None,
            album_type: Some("Playlist".into()),
            thumbnail: None,
            tracks: canned.rows.clone(),
            tags: Vec::new(),
        });
        state.discover = Discover::new(vec![Arc::new(canned)], None);
        let kept = StreamCache::new(dir.path().join("kept"), 1_000_000).unwrap();
        state.discover.keep_streams(kept.clone());
        let state = Arc::new(state);
        Self { app: router(state.clone()), state, store, owner, guest, guest_id, kept, hidden, dir }
    }

    pub async fn ask(&self, who: &str, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (status, text) = common::call(&self.app, req(method, uri, who, body.as_ref())).await;
        (status, if text.is_empty() { Value::Null } else { common::json_of(&text) })
    }

    /// Send `files` as a form, each in a part named `file`.
    pub async fn upload(&self, who: &str, uri: &str, files: &[(&str, impl AsRef<[u8]>)]) -> Value {
        let mut form = Vec::new();
        for (name, holds) in files {
            let head = format!("--XyZ\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\r\n");
            form.extend([head.as_bytes(), holds.as_ref(), b"\r\n"].concat());
        }
        form.extend(b"--XyZ--\r\n");
        let mut sent = req("POST", uri, who, None);
        sent.headers_mut().insert(header::CONTENT_TYPE, "multipart/form-data; boundary=XyZ".parse().unwrap());
        *sent.body_mut() = axum::body::Body::from(form);
        let (status, text) = common::call(&self.app, sent).await;
        assert!(status.is_success(), "POST {uri}: {status} {text}");
        common::json_of(&text)
    }

    /// An answer that is a file.
    pub async fn file(&self, who: &str, uri: &str) -> Vec<u8> {
        let (status, bytes) = common::call_bytes(&self.app, req("GET", uri, who, None)).await;
        assert!(status.is_success(), "GET {uri}: {status}");
        bytes
    }

    pub async fn ok(&self, who: &str, method: &str, uri: &str, body: Option<Value>) -> Value {
        let (status, answer) = self.ask(who, method, uri, body).await;
        assert!(status.is_success(), "{method} {uri}: {status} {answer}");
        answer
    }

    /// The one song called `title`, as a search result of `who`.
    async fn hit(&self, who: &str, title: &str) -> Value {
        let found = self.ok(who, "GET", &format!("/api/discover/search?q={}", title.replace(' ', "%20")), None).await;
        let hits = found["hits"].as_array().unwrap();
        let hit = hits.iter().find(|h| h["title"] == title).unwrap_or_else(|| panic!("{title} is not in {found}"));
        json!({ "hit": hit["hit"] })
    }

    /// The server's own look-up of songs that somebody keeps and only another library has: how many it tried and found.
    pub async fn voice(&self) -> (u32, u32) {
        let with = Finder {
            discover: &self.state.discover,
            key: &self.state.key,
            art: &self.state.art,
            now: UnixMs(1_800_000_000_000),
        };
        let services = Services::new(&self.store);
        let done =
            services.playlists().voice_silent(with, &mut Vec::new(), 9, std::time::Duration::ZERO).await.unwrap();
        (done.tried, done.found)
    }

    /// The owner's file at `path` holds these lyrics.
    pub async fn words_in_file(&self, path: &str, words: &str) {
        let words = Version::from_text(words, LyricsKind::Original, None).unwrap();
        let scan = self.store.begin_scan(DIR).await.unwrap();
        let mut tx = self.store.write().await.unwrap();
        tx.replace_embedded_lyrics(scan, &file(path, "", 1, Codec::Opus).path, &[words]).await.unwrap();
        tx.commit().await.unwrap();
    }

    /// `who` opens the song called `title`: its track.
    pub async fn open(&self, who: &str, title: &str) -> Value {
        let hit = self.hit(who, title).await;
        self.ok(who, "POST", "/api/discover/materialise", Some(hit)).await["track"].clone()
    }
}

/// A song that is here since somebody played it plays for a guest without saying so, or since when.
#[tokio::test]
async fn a_stream_does_not_say_when_it_came_here() {
    let w = World::new().await;
    let play = async |track: &Value, since: Option<&str>| {
        let mut r = Request::builder().uri(track["stream_url"].as_str().unwrap());
        if let Some(at) = since {
            r = r.header(header::IF_MODIFIED_SINCE, at);
        }
        let answer = w.app.clone().oneshot(r.body(Body::empty()).unwrap()).await.unwrap();
        let (status, headers) = (answer.status(), answer.headers().clone());
        answer.into_body().collect().await.unwrap();
        (status, headers)
    };
    let ours = w.open(&w.owner, "Karma Police").await;
    assert_eq!(play(&ours, None).await.0, StatusCode::OK);
    while w.kept.kept(&"ytmusic:1lyu1KKwC74".parse().unwrap()).is_none() {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(play(&ours, None).await.1.contains_key(header::LAST_MODIFIED), "or this test shows nothing");

    let theirs = w.open(&w.guest, "Karma Police").await;
    let (status, headers) = play(&theirs, Some("Fri, 31 Dec 2099 23:59:59 GMT")).await;
    assert_eq!(status, StatusCode::OK, "asked with a date, it answers as ever");
    assert!(!headers.contains_key(header::LAST_MODIFIED) && !headers.contains_key(header::ETAG), "{headers:?}");
}

/// A second of quiet, as a WAV file.
fn quiet() -> Vec<u8> {
    let data = vec![0_u8; 88_200];
    let (rate, size) = (44_100_u32, u32::try_from(data.len()).unwrap());
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((size + 36).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16_u32.to_le_bytes());
    wav.extend([1_u16, 1].iter().flat_map(|n| n.to_le_bytes()));
    wav.extend([rate, rate * 2].iter().flat_map(|n| n.to_le_bytes()));
    wav.extend([2_u16, 16].iter().flat_map(|n| n.to_le_bytes()));
    wav.extend(b"data");
    wav.extend(size.to_le_bytes());
    wav.extend(data);
    wav
}

/// A guest hears the owner's file of a song at once, and no page says so: it is a stream like the next one, which the
/// library doesn't have. One of another length isn't the song they were shown.
#[tokio::test]
async fn the_owners_file_plays_for_a_guest_as_a_stream() {
    const OGG: &[u8] = b"OggS";
    let play = async |w: &World, track: &Value, range: Option<&str>| {
        let mut r = Request::builder().uri(track["stream_url"].as_str().unwrap());
        if let Some(range) = range {
            r = r.header(header::RANGE, range);
        }
        let answer = w.app.clone().oneshot(r.body(Body::empty()).unwrap()).await.unwrap();
        let (status, headers) = (answer.status(), answer.headers().clone());
        (status, headers, answer.into_body().collect().await.unwrap().to_bytes().to_vec())
    };
    let file_in = |w: &World| {
        let at = w.dir.path().join("lib/Sync/Burial/Untrue");
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("02.opus"), quiet()).unwrap();
    };
    let w = World::new().await;
    file_in(&w);
    let (held, not) = (w.open(&w.guest, "Archangel").await, w.open(&w.guest, "Karma Police").await);
    let fields = |t: &Value| t.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(fields(&held), fields(&not));
    for field in ["streamed", "codec", "codec_known", "loudness"] {
        assert_eq!(held[field], not[field], "{field}");
    }

    let (status, headers, bytes) = play(&w, &held, None).await;
    assert!(status.is_success() && bytes.starts_with(OGG), "{status} {:?}", bytes.get(..4));
    for tells in [header::LAST_MODIFIED, header::ETAG, header::CONTENT_DISPOSITION] {
        assert!(!headers.contains_key(&tells), "{tells}");
    }
    let at = format!("/api/library/tracks/{}/waveform", held["id"].as_str().unwrap());
    let drawn = w.ok(&w.guest, "GET", &at, None).await;
    assert_eq!(drawn, w.ok(&w.owner, "GET", &at, None).await, "drawn as for anybody");
    assert!(w.kept.kept(&"ytmusic:4IJI6soiQhI".parse().unwrap()).is_none(), "the provider wasn't asked");
    assert_eq!(play(&w, &held, None).await.2, bytes, "made once");

    let w = World::of(&[("4IJI6soiQhI", "Archangel", "Burial", 203)]).await;
    file_in(&w);
    let other = w.open(&w.guest, "Archangel").await;
    assert!(!play(&w, &other, None).await.2.starts_with(OGG), "the provider's own bytes");
}

/// A song somebody loves that only the owner has a file of, with no stream known, plays from that file (2026-12-27: it was
/// "track not found", and the player went on to the next). A file that can't be read is still no song to play.
#[tokio::test]
async fn a_loved_song_without_a_stream_plays_from_the_owners_file() {
    let w = World::new().await;
    let (song, track) = w.hidden[0];
    let (song, track) = (w.store.uid_of(song).await.unwrap().unwrap(), w.store.uid_of(track).await.unwrap().unwrap());
    let page = format!("/api/library/tracks/{track}");
    assert_eq!(w.ask(&w.guest, "GET", &page, None).await.0, StatusCode::NOT_FOUND, "not theirs yet: it is nowhere");
    w.ok(&w.guest, "PUT", &format!("/api/likes/{song}"), Some(json!({"feeling": "love"}))).await;
    let list = w.ok(&w.guest, "POST", "/api/playlists", Some(json!({"name": "Mine"}))).await;
    let list = format!("/api/playlists/{}", list["id"].as_str().unwrap());
    w.ok(&w.guest, "POST", &format!("{list}/entries"), Some(json!({"recordings": [song]}))).await;
    let loved = w.ok(&w.guest, "GET", "/api/likes", None).await[0]["song"]["track"].clone();
    let listed = w.ok(&w.guest, "GET", &list, None).await["entries"][0]["track"].clone();
    // The apps ask for the song by its address before they play it (2026-12-28: "track not found" there still).
    let asked = w.ok(&w.guest, "GET", &page, None).await;
    for shown in [&loved, &listed, &asked] {
        let is = (&shown["id"], &shown["streamed"], &shown["codec_known"], &shown["bitrate_kbps"]);
        assert_eq!(is, (&json!(track), &json!("ytmusic"), &json!(false), &Value::Null), "{shown}");
    }
    let url = asked["stream_url"].as_str().unwrap();
    let play = async || {
        let answer = w.app.clone().oneshot(Request::builder().uri(url).body(Body::empty()).unwrap()).await.unwrap();
        (answer.status(), answer.into_body().collect().await.unwrap().to_bytes())
    };
    assert_eq!(play().await.0, StatusCode::NOT_FOUND, "the file is away");
    let at = w.dir.path().join("lib/Sync/Burial/Untrue");
    std::fs::create_dir_all(&at).unwrap();
    std::fs::write(at.join("04.opus"), quiet()).unwrap();
    let (status, bytes) = play().await;
    assert!(status == StatusCode::OK && bytes.starts_with(b"OggS"), "{status} {:?}", bytes.get(..4));
}

/// Wherever an app takes a song from, one they love that only the owner has is there and plays, and the owner's others are
/// nowhere (2026-12-28: a list showed it, and what asked for it next was told that there is no such song).
#[tokio::test]
async fn a_loved_song_without_a_stream_is_there_wherever_an_app_asks() {
    let w = World::new().await;
    let mut ids = Vec::new();
    for (song, track) in w.hidden {
        let (song, track) =
            (w.store.uid_of(song).await.unwrap().unwrap(), w.store.uid_of(track).await.unwrap().unwrap());
        ids.push((song.to_string(), track.to_string()));
    }
    let [(song, track), (other_song, other)] = &ids[..] else { panic!("{ids:?}") };
    let love = async |song: &str| {
        w.ok(&w.guest, "PUT", &format!("/api/likes/{song}"), Some(json!({"feeling": "love"}))).await;
        w.state.search.refresh().await.unwrap();
    };
    let get = async |uri: &str| w.ok(&w.guest, "GET", uri, None).await;
    let of = |rows: &Value| -> Vec<String> {
        rows.as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap().to_owned()).collect()
    };
    love(song).await;
    let album = get(&format!("/api/library/tracks/{track}")).await["album_id"].as_str().unwrap().to_owned();
    let page = get(&format!("/api/library/albums/{album}")).await;
    assert_eq!((of(&page["tracks"]), &page["album"]["track_count"]), (vec![track.clone()], &json!(1)), "{page}");
    let around = format!("/api/library/mix-around?item={track}");
    for (uri, rows) in
        [("/api/search?q=ghost", "tracks"), ("/api/library/random-tracks", "items"), (around.as_str(), "items")]
    {
        let page = get(uri).await;
        assert_eq!(of(&page[rows]), std::slice::from_ref(track), "{uri}: {page}");
        let is = (&page[rows][0]["streamed"], &page[rows][0]["codec_known"], &page[rows][0]["bitrate_kbps"]);
        assert_eq!(is, (&json!("ytmusic"), &json!(false), &Value::Null), "{uri} tells of a file: {page}");
    }
    assert_eq!(get("/api/library/shuffled").await["tracks"], json!([track]));

    // The page a phone keeps of the album.
    let edition = get(&format!("/api/library/releases/{album}")).await;
    let printed: Vec<&Value> =
        edition["media"].as_array().unwrap().iter().flat_map(|m| m["tracks"].as_array().unwrap()).collect();
    let printed = |id: &str| *printed.iter().find(|t| t["id"] == id).unwrap();
    let is = |id: &str| (printed(id)["playable"].clone(), printed(id).get("streamed").cloned().unwrap_or_default());
    assert_eq!((is(track), is(other)), ((json!(true), json!("ytmusic")), (json!(false), Value::Null)), "{edition}");

    // Its words are looked for, and nobody learns from that what else is here.
    let asker = w.store.asker(w.guest_id).await.unwrap();
    let words = async |song: Id<Recording>| {
        chorus_store::within(asker, w.store.songs_to_play(&[song])).await.unwrap().remove(&song).map(|t| t.title)
    };
    assert_eq!((words(w.hidden[0].0).await.as_deref(), words(w.hidden[1].0).await), (Some("Ghost Hardware"), None));

    love(other_song).await;
    let radio = w.ok(&w.guest, "POST", "/api/radio", Some(json!({"item": track}))).await;
    assert_eq!(radio["tracks"][0], json!(track), "a radio from a song begins with it: {radio}");
    assert_eq!(get("/api/library/shuffled").await["tracks"].as_array().unwrap().len(), 2);
}

/// Who saves an album keeps its songs: those only the owner has are on it, in the lists and play, until it is taken out
/// again. An address kept from before plays nothing then.
#[tokio::test]
async fn a_saved_albums_songs_are_there_until_it_is_taken_out() {
    let w = World::new().await;
    let at = w.dir.path().join("lib/Sync/Burial/Untrue");
    std::fs::create_dir_all(&at).unwrap();
    std::fs::write(at.join("04.opus"), quiet()).unwrap();
    let track = w.store.uid_of(w.hidden[0].1).await.unwrap().unwrap().to_string();
    let page = format!("/api/library/tracks/{track}");
    let album = w.ok(&w.owner, "GET", &page, None).await["album_id"].as_str().unwrap().to_owned();
    let (star, all) = (format!("/api/stars/release/{album}"), "/api/library/tracks?all=true");
    let get = async |uri: &str| w.ok(&w.guest, "GET", uri, None).await;
    let play = async |url: &str| {
        w.app.clone().oneshot(Request::builder().uri(url).body(Body::empty()).unwrap()).await.unwrap().status()
    };
    let smart = async || {
        let asker = w.store.asker(w.guest_id).await.unwrap();
        let songs = w.store.smart_songs(w.guest_id, chorus_store::Asked::default());
        chorus_store::within(asker, songs).await.unwrap().len()
    };
    // What the log says of the album's page since the last look.
    let told = async |since: &Value| {
        let page = get(&format!("/api/sync?since={since}")).await;
        let of = page["changes"].as_array().unwrap().iter().find(|c| c["entity"] == "release" && c["id"] == *album);
        (of.map(|c| c["away"] == true), page["cursor"].clone())
    };
    assert_eq!((get(all).await["items"].clone(), smart().await), (json!([]), 0));
    let (_, cursor) = told(&json!(0)).await;

    w.ok(&w.guest, "PUT", &star, None).await;
    let shown = get(&format!("/api/library/albums/{album}")).await;
    assert_eq!((shown["tracks"].as_array().unwrap().len(), &shown["album"]["track_count"]), (3, &json!(3)), "{shown}");
    assert_eq!((get(all).await["items"].as_array().unwrap().len(), smart().await), (3, 3));
    let song = get(&page).await;
    assert_eq!((&song["streamed"], &song["codec_known"]), (&json!("ytmusic"), &json!(false)), "{song}");
    let url = song["stream_url"].as_str().unwrap();
    assert_eq!(play(url).await, StatusCode::OK);
    let (page_of, cursor) = told(&cursor).await;
    assert_eq!(page_of, Some(false), "a phone fetches the page anew");

    w.ok(&w.guest, "DELETE", &star, None).await;
    assert_eq!(w.ask(&w.guest, "GET", &page, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!((get(all).await["items"].clone(), smart().await), (json!([]), 0));
    assert_eq!(play(url).await, StatusCode::NOT_FOUND, "not theirs any more");
    assert_eq!(told(&cursor).await.0, Some(true), "and lets go of it");
}

/// The words in the owner's file are shown to a guest too: whose they are
/// isn't said, and what a person here wrote is theirs.
#[tokio::test]
async fn a_guest_reads_the_words_of_the_owners_file() {
    let w = World::new().await;
    w.words_in_file("Sync/Burial/Untrue/02.opus", "[00:01.00] holding you").await;
    let song = w.open(&w.guest, "Archangel").await["recording"].as_str().unwrap().to_owned();
    let at = format!("/api/library/recordings/{song}/lyrics");
    w.ok(&w.owner, "PUT", &format!("{at}/own"), Some(json!({"text": "my own words"}))).await;
    let shown = w.ok(&w.guest, "GET", &at, None).await;
    assert!(shown.to_string().contains("holding you"), "{shown}");
    assert_eq!((shown["versions"].as_array().unwrap().len(), &shown["versions"][0]["source"]), (1, &json!("lrclib")));
    let fetched = w.ok(&w.guest, "POST", &format!("{at}/fetch"), None).await;
    assert_eq!(fetched["lyrics"], shown);
}

/// The cover that lies with the owner's files is shown to a guest too: its address was given, and
/// answered that there was none (2026-12-25).
#[tokio::test]
async fn a_guest_sees_the_cover_of_the_owners_album() {
    const PICTURE: &[u8] = b"\xff\xd8\xffcover";
    let w = World::new().await;
    let at = w.dir.path().join("lib/Sync/Burial/Untrue");
    std::fs::create_dir_all(&at).unwrap();
    std::fs::write(at.join("cover.jpg"), PICTURE).unwrap();
    for who in [&w.owner, &w.guest] {
        let song = w.open(who, "Archangel").await;
        let r = Request::builder().uri(song["cover_url"].as_str().unwrap()).body(Body::empty()).unwrap();
        let answer = w.app.clone().oneshot(r).await.unwrap();
        assert_eq!(answer.status(), StatusCode::OK);
        assert_eq!(answer.into_body().collect().await.unwrap().to_bytes(), PICTURE);
    }
}

/// A guest's app signs itself out like anybody's.
#[tokio::test]
async fn a_guests_app_signs_out() {
    let w = World::new().await;
    let phone = scopes::key(&w.store, w.guest_id, "phone", Scope::ALL).await;
    assert_eq!(w.ask(&phone, "GET", "/api/me", None).await.0, StatusCode::OK);
    assert_eq!(w.ask(&phone, "POST", "/api/device/sign-out", None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(w.ask(&phone, "GET", "/api/me", None).await.0, StatusCode::UNAUTHORIZED);
}

/// A guest takes back the deletion of their own playlist, and sees nobody else's.
#[tokio::test]
async fn a_guests_deleted_playlist_comes_back_to_them_alone() {
    let w = World::new().await;
    let mut deleted = Vec::new();
    for (who, name) in [(&w.owner, "Theirs"), (&w.guest, "Mine")] {
        let track = w.open(who, "Archangel").await;
        let list = w.ok(who, "POST", "/api/playlists", Some(json!({"name": name}))).await;
        let at = format!("/api/playlists/{}", list["id"].as_str().unwrap());
        w.ok(who, "POST", &format!("{at}/entries"), Some(json!({"recordings": [track["recording"]]}))).await;
        w.ok(who, "DELETE", &at, None).await;
        deleted.push(list["id"].as_str().unwrap().to_owned());
    }
    let there = w.ok(&w.guest, "GET", "/api/playlists/deleted", None).await;
    let names: Vec<_> = there.as_array().unwrap().iter().map(|d| (&d["name"], &d["id"])).collect();
    assert_eq!(names, [(&json!("Mine"), &json!(deleted[1]))]);
    let restore = |id: &str| format!("/api/playlists/deleted/{id}/restore");
    assert_eq!(w.ask(&w.guest, "POST", &restore(&deleted[0]), None).await.0, StatusCode::NOT_FOUND);
    w.ok(&w.guest, "POST", &restore(&deleted[1]), None).await;
    let back = w.ok(&w.guest, "GET", &format!("/api/playlists/{}", deleted[1]), None).await;
    assert_eq!(
        (&back["entries"][0]["track"]["title"], back["entries"].as_array().unwrap().len()),
        (&json!("Archangel"), 1)
    );
}

/// Made a guest, a member's queue doesn't hold on to songs that play nothing any more; said again, it
/// takes nothing from them.
#[tokio::test]
async fn who_becomes_a_guest_starts_with_an_empty_queue() {
    let w = World::new().await;
    let mut tx = w.store.write().await.unwrap();
    tx.set_guest(w.guest_id, false).await.unwrap();
    tx.commit().await.unwrap();
    let hidden = w.store.uid_of(w.hidden[0].1).await.unwrap().unwrap();
    let play = async |track: Value| {
        let version = w.ok(&w.guest, "GET", "/api/queue", None).await["version"].clone();
        let edit = json!({"expect": version, "op": {"op": "replace", "tracks": [track], "start": 0}});
        w.ok(&w.guest, "POST", "/api/queue", Some(edit)).await["entries"].as_array().unwrap().len()
    };
    let queued = async || w.ok(&w.guest, "GET", "/api/queue", None).await["entries"].as_array().unwrap().len();
    let uid = w.store.user_by_id(w.guest_id).await.unwrap().unwrap().uid;
    let make = async || {
        w.ok(&w.owner, "PUT", &format!("/api/admin/users/{uid}/guest"), Some(json!({"guest": true}))).await;
    };
    assert_eq!(play(json!(hidden)).await, 1);
    make().await;
    assert_eq!(queued().await, 0);
    let track = w.open(&w.guest, "Karma Police").await;
    assert_eq!(play(track["id"].clone()).await, 1);
    make().await;
    assert_eq!(queued().await, 1);
}
