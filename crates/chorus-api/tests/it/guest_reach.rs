//! What a guest is told of songs they never reached (docs/design/GUESTS.md §What a guest is not told): the same as of
//! songs that are nowhere. And that what is theirs stays theirs when others touch the same rows.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_domain::audio::Codec;
use chorus_domain::entity::{Recording, Track};
use chorus_domain::id::{Id, UserId};
use chorus_domain::lyrics::{LyricsKind, Version};
use chorus_domain::scope::Scope;
use chorus_domain::user::UserName;
use chorus_services::discover::{Canned, Discover, StreamCache};
use chorus_services::library::GUEST_SONGS_AN_HOUR;
use chorus_store::testutil::{DIR, add_file, file};
use chorus_store::{Actor, Decision, MergeKind, Store};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common::{self, req};
use crate::{discover, scopes};

/// The owner's library (one song of it is at the provider too) and a guest beside it.
struct World {
    app: Router,
    store: Store,
    owner: String,
    guest: String,
    guest_id: UserId,
    kept: StreamCache,
    /// The library's songs the provider doesn't have.
    hidden: [(Id<Recording>, Id<Track>); 2],
    dir: tempfile::TempDir,
}

impl World {
    async fn new() -> Self {
        let songs = [("4IJI6soiQhI", "Archangel", "Burial", 200), ("1lyu1KKwC74", "Karma Police", "Radiohead", 264)];
        Self::of(&songs).await
    }

    async fn of(songs: &[(&str, &str, &str, u64)]) -> Self {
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
        state.discover = Discover::new(vec![Arc::new(Canned::ytmusic(songs).playing(url, "webm", Vec::new()))], None);
        let kept = StreamCache::new(dir.path().join("kept"), 1_000_000).unwrap();
        state.discover.keep_streams(kept.clone());
        Self { app: router(Arc::new(state)), store, owner, guest, guest_id, kept, hidden, dir }
    }

    async fn ask(&self, who: &str, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (status, text) = common::call(&self.app, req(method, uri, who, body.as_ref())).await;
        (status, if text.is_empty() { Value::Null } else { common::json_of(&text) })
    }

    async fn ok(&self, who: &str, method: &str, uri: &str, body: Option<Value>) -> Value {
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

    /// `who` opens the song called `title`: its track.
    async fn open(&self, who: &str, title: &str) -> Value {
        let hit = self.hit(who, title).await;
        self.ok(who, "POST", "/api/discover/materialise", Some(hit)).await["track"].clone()
    }

    /// The library's one album.
    async fn owners_album(&self) -> String {
        let track = self.store.track(self.hidden[0].1).await.unwrap().unwrap();
        self.store.uid_of(track.album_id).await.unwrap().unwrap().to_string()
    }

    async fn merge(&self, kind: MergeKind, from: i64, into: i64) {
        let why = Decision { actor: Actor::Scan, evidence: vec![], confidence: None, scorer: None, features: None };
        let mut tx = self.store.write().await.unwrap();
        tx.merge(kind, from, into, &why).await.unwrap();
        tx.commit().await.unwrap();
    }
}

const NOWHERE: &str = "01890000-0000-7000-8000-000000000001";

/// An id of the library's and one that is nowhere get the same answer, word for word, from everything that
/// takes a song's id; so does one that was merged away.
#[tokio::test]
async fn a_song_out_of_reach_reads_like_one_that_is_nowhere() {
    let w = World::new().await;
    let mine = w.ok(&w.guest, "POST", "/api/playlists", Some(json!({"name": "Mine"}))).await;
    let into = format!("/api/playlists/{}/entries", mine["id"].as_str().unwrap());
    let [there, gone] = w.hidden;
    let song = w.store.uid_of(there.0).await.unwrap().unwrap().to_string();
    let track = w.store.uid_of(there.1).await.unwrap().unwrap().to_string();
    let (gone_song, gone_track) =
        (w.store.uid_of(gone.0).await.unwrap().unwrap(), w.store.uid_of(gone.1).await.unwrap().unwrap());
    w.merge(MergeKind::Recording, gone.0.raw(), there.0.raw()).await;

    let now = chorus_services::scrobble::now().0;
    let play = json!({"play": "00000000-0000-4000-8000-000000000009", "track": "ID", "seq": 0, "at": now,
        "event": {"kind": "started", "at": 0}});
    let of_songs = [
        ("GET", "/api/library/recordings/ID/lyrics", None),
        ("POST", "/api/library/recordings/ID/lyrics/fetch", None),
        ("PUT", "/api/likes/ID", Some(json!({"feeling": "love"}))),
        ("DELETE", "/api/likes/ID", None),
        ("POST", into.as_str(), Some(json!({"recordings": ["ID"]}))),
    ];
    let of_tracks = [
        ("GET", "/api/library/tracks/ID", None),
        ("GET", "/api/library/tracks/ID/look-up", None),
        ("GET", "/api/library/tracks/ID/skips", None),
        ("GET", "/api/library/tracks/ID/waveform", None),
        ("POST", "/api/queue", Some(json!({"expect": 0, "op": {"op": "append", "tracks": ["ID"]}}))),
        ("POST", "/api/plays", Some(json!({"events": [play]}))),
    ];
    let answer = async |(method, uri, body): &(&str, &str, Option<Value>), id: &str| {
        let body = body.as_ref().map(|b| common::json_of(&b.to_string().replace("ID", id)));
        let (status, text) = common::call(&w.app, req(method, &uri.replace("ID", id), &w.guest, body.as_ref())).await;
        (status, text.replace(id, "ID"))
    };
    let (gone_song, gone_track) = (gone_song.to_string(), gone_track.to_string());
    let asked = of_songs.iter().map(|op| (op, [&song, &gone_song]));
    let mut told = Vec::new();
    for (op, ids) in asked.chain(of_tracks.iter().map(|op| (op, [&track, &gone_track]))) {
        let nowhere = answer(op, NOWHERE).await;
        assert!(nowhere.0.is_client_error(), "{} {}: {nowhere:?}", op.0, op.1);
        for id in ids {
            let here = answer(op, id).await;
            if here != nowhere {
                told.push(format!("{} {}: {here:?}, and nowhere {nowhere:?}", op.0, op.1));
            }
        }
    }
    assert!(told.is_empty(), "{}", told.join("\n"));
}

/// A song they did reach goes on under the id they have when it is merged into one of the library's.
#[tokio::test]
async fn a_guests_own_song_is_followed_through_a_merge() {
    let w = World::new().await;
    let track = w.open(&w.guest, "Karma Police").await;
    let song = track["recording"].as_str().unwrap();
    let id =
        w.store.resolve_uid(chorus_domain::id::Uid::<Recording>::parse(song).unwrap()).await.unwrap().id().unwrap();
    w.merge(MergeKind::Recording, id.raw(), w.hidden[0].0.raw()).await;
    let into = w.store.uid_of(w.hidden[0].0).await.unwrap().unwrap();

    let old = req("PUT", &format!("/api/likes/{song}"), &w.guest, Some(&json!({"feeling": "love"})));
    let answer = w.app.clone().oneshot(old).await.unwrap();
    assert_eq!(answer.status(), StatusCode::PERMANENT_REDIRECT);
    assert_eq!(answer.headers()[header::LOCATION].to_str().unwrap(), format!("/api/likes/{into}"));
    w.ok(&w.guest, "PUT", &format!("/api/likes/{into}"), Some(json!({"feeling": "love"}))).await;
    let likes = w.ok(&w.guest, "GET", "/api/likes", None).await;
    assert_eq!((&likes[0]["title"], &likes[0]["artist"]), (&json!("Karma Police"), &json!("Radiohead")));
}

/// What was done to a guest's playlist is told in the names they know, whatever the library calls the songs.
#[tokio::test]
async fn a_playlists_history_names_songs_as_the_guest_found_them() {
    let w = World::new().await;
    let track = w.open(&w.guest, "Archangel").await;
    let other = w.open(&w.guest, "Karma Police").await;
    let corrected = format!("/api/library/recordings/{}", track["recording"].as_str().unwrap());
    w.ok(&w.owner, "PATCH", &corrected, Some(json!({"title": "What the owner calls it"}))).await;

    let mine = w.ok(&w.guest, "POST", "/api/playlists", Some(json!({"name": "Mine"}))).await;
    let mine = format!("/api/playlists/{}", mine["id"].as_str().unwrap());
    let both = json!({"recordings": [track["recording"], other["recording"]]});
    w.ok(&w.guest, "POST", &format!("{mine}/entries"), Some(both)).await;
    let first = w.ok(&w.guest, "GET", &mine, None).await["entries"][0]["id"].clone();
    w.ok(&w.guest, "POST", &format!("{mine}/entries/move"), Some(json!({"entry": first}))).await;
    let said = async || {
        let history = w.ok(&w.guest, "GET", &format!("{mine}/history"), None).await;
        let items = history["items"].as_array().unwrap().clone();
        items.iter().map(|e| (e["op"].clone(), e["song"].clone())).collect::<Vec<_>>()
    };
    let found = json!("Archangel");
    assert_eq!(said().await, [(json!("moved"), found.clone()), (json!("added"), found.clone())]);
    w.ok(&w.guest, "POST", &format!("{mine}/entries/remove"), Some(json!({"entries": [first]}))).await;
    assert_eq!(said().await[0], (json!("removed"), found));
}

/// The hour's songs are counted one by one, also when all are asked for at the same moment.
#[tokio::test]
async fn a_guests_songs_are_counted_when_asked_for_all_at_once() {
    let many = GUEST_SONGS_AN_HOUR + 10;
    let named: Vec<_> = (0..many).map(|n| (format!("heapsong{n:03}"), format!("Heap song {n:03}"))).collect();
    let songs: Vec<_> = named.iter().map(|(id, title)| (id.as_str(), title.as_str(), "Many Songs", 200)).collect();
    let w = World::of(&songs).await;
    let mut hits = Vec::new();
    for (_, title) in &named {
        hits.push(w.hit(&w.guest, title).await);
    }
    let asked = hits.into_iter().map(|hit| w.ask(&w.guest, "POST", "/api/discover/materialise", Some(hit)));
    let answers = futures_util::future::join_all(asked).await;
    let count = |s: StatusCode| answers.iter().filter(|(status, _)| *status == s).count();
    assert_eq!(
        (count(StatusCode::OK), count(StatusCode::CONFLICT)),
        (usize::try_from(GUEST_SONGS_AN_HOUR).unwrap(), 10)
    );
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
    for field in ["streamed", "codec", "codec_known", "bitrate_kbps", "loudness", "artist_id", "number"] {
        assert_eq!(held[field], not[field], "{field}");
    }
    assert_ne!(held["album_id"], json!(w.owners_album().await), "nor which album of the library it is on");

    let (status, headers, bytes) = play(&w, &held, None).await;
    assert!(status.is_success() && bytes.starts_with(OGG), "{status} {:?}", bytes.get(..4));
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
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

/// The words in the owner's file are shown to a guest too: with them there, nobody is asked for others. Whose they are
/// isn't said, and what a person here wrote is theirs.
#[tokio::test]
async fn a_guest_reads_the_words_of_the_owners_file() {
    let w = World::new().await;
    let words = |t: &str| Version::from_text(t, LyricsKind::Original, None).unwrap();
    let scan = w.store.begin_scan(DIR).await.unwrap();
    let mut tx = w.store.write().await.unwrap();
    let path = file("Sync/Burial/Untrue/02.opus", "Archangel", 2, Codec::Opus).path;
    tx.replace_embedded_lyrics(scan, &path, &[words("[00:01.00] holding you")]).await.unwrap();
    tx.commit().await.unwrap();
    let song = w.open(&w.guest, "Archangel").await["recording"].as_str().unwrap().to_owned();
    let at = format!("/api/library/recordings/{song}/lyrics");
    w.ok(&w.owner, "PUT", &format!("{at}/own"), Some(json!({"text": "my own words"}))).await;
    let shown = w.ok(&w.guest, "GET", &at, None).await;
    assert!(shown.to_string().contains("holding you"), "{shown}");
    assert_eq!((shown["versions"].as_array().unwrap().len(), &shown["versions"][0]["source"]), (1, &json!("lrclib")));
    let fetched = w.ok(&w.guest, "POST", &format!("{at}/fetch"), None).await;
    assert_eq!((&fetched["outcome"], &fetched["lyrics"]), (&json!("has_synced"), &shown));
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
