//! The radio in the queue (docs/design/RADIO.md): it begins once the queue plays its songs, the next three
//! stay whatever is skipped, the later ones follow, and a guest's plays nothing as the library's.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::ports::Ports;
use chorus_api::router;
use chorus_auth::register_device;
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::user::UserName;
use chorus_metadata::map::{MapArtist, MapFuture, MapName, MapSong, MusicMap, Surroundings};
use chorus_services::discover::{Canned, Discover};
use chorus_store::Store;
use chorus_store::testutil::{add_file, artist, file, store};
use serde_json::{Value, json};

use crate::common::{self, req};

/// Everybody is near everybody. The library has the first [`HERE`]; the rest only a service has.
const ARTISTS: [&str; 14] = [
    "Alder", "Birch", "Cedar", "Dogwood", "Elm", "Fir", "Ginkgo", "Hazel", "Ivy", "Juniper", "Kapok", "Larch", "Maple",
    "Nettle",
];
/// Songs of a service, by people nobody is known to be near: one has several, the other this one.
const UNKNOWN: [(&str, &str, &str, u64); 5] = [
    ("quince00001", "Quince Jam", "Quince", 200),
    ("quince00002", "Quince Pie", "Quince", 210),
    ("quince00003", "Quince Tea", "Quince", 220),
    ("quince00004", "Quince Tree", "Quince", 230),
    ("rowan000001", "Rowan Alone", "Rowan", 200),
];
const HERE: usize = 8;
const SONGS_EACH: usize = 5;

#[derive(Debug)]
struct Forest {
    /// Whether it knows a song of each, by which one the library lacks is looked for.
    songs: bool,
}

impl MusicMap for Forest {
    fn around<'a>(&'a self, start: &'a [MapName], _most: usize) -> MapFuture<'a> {
        Box::pin(async move {
            let artist = |name: &&str| MapArtist {
                mbid: None,
                key: name.to_lowercase(),
                name: (*name).to_owned(),
                genres: vec!["folk rock".to_owned()],
                languages: vec!["en".to_owned()],
                songs: self.songs.then(|| MapSong { title: format!("{name} Song") }).into_iter().collect(),
            };
            let places = |k: &MapName| ARTISTS.iter().position(|a| a.to_lowercase() == k.key);
            let near =
                (0..ARTISTS.len()).flat_map(|a| (0..ARTISTS.len()).filter(move |b| *b != a).map(move |b| (a, b, 0.7)));
            Ok(Surroundings {
                artists: ARTISTS.iter().map(artist).collect(),
                near: near.collect(),
                start: start.iter().filter_map(places).collect(),
            })
        })
    }
}

struct Server {
    app: axum::Router,
    store: Store,
    key: String,
    _dir: tempfile::TempDir,
}

impl Server {
    /// The library of the first artists, and `owner`'s phone, or a guest's.
    async fn start(guest: bool) -> Self {
        Self::with(guest, Some(Arc::new(Forest { songs: true }))).await
    }

    async fn with(guest: bool, map: Option<Arc<dyn MusicMap>>) -> Self {
        let (store, dir) = store().await;
        for (a, name) in ARTISTS.iter().take(HERE).enumerate() {
            for n in 1..=SONGS_EACH {
                let mut f = file(
                    &format!("Sync/{name}/{n}.opus"),
                    &format!("{name} {n}"),
                    u32::try_from(n).unwrap(),
                    Codec::Opus,
                );
                // A taste is of artists MusicBrainz knows.
                let mbid = chorus_domain::id::Mbid::parse(&format!("{a:08}-1111-4111-8111-111111111111")).ok();
                let by = chorus_store::TagArtist { mbid, ..artist(name) };
                f.tags.artists = vec![by.clone()];
                f.tags.album_artists = vec![by];
                f.tags.album = format!("Rings {a}");
                // The last two play something else.
                f.tags.genres = vec![if a < HERE - 2 { "Folk Rock" } else { "Techno" }.to_owned()];
                add_file(&store, &f).await;
            }
        }
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&UserName::parse("owner").unwrap(), true).await.unwrap();
        let friend = tx.create_user(&UserName::parse("friend").unwrap(), false).await.unwrap();
        tx.set_guest(friend, true).await.unwrap();
        tx.commit().await.unwrap();
        let who = if guest { friend } else { owner };
        let phone = register_device(&store, who, "phone", DeviceKind::ChorusApp).await.unwrap();
        let ids: Vec<String> = (0..ARTISTS.len()).map(|i| format!("songsong{i:03}")).collect();
        let titles: Vec<String> = ARTISTS.iter().map(|a| format!("{a} Song")).collect();
        let rows: Vec<(&str, &str, &str, u64)> =
            ARTISTS.iter().enumerate().map(|(i, a)| (ids[i].as_str(), titles[i].as_str(), *a, 200)).collect();
        let rows: Vec<_> = rows.into_iter().chain(UNKNOWN).collect();
        let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
        state.discover = Discover::new(vec![Arc::new(Canned::ytmusic(&rows))], None);
        state.ports = Ports::none().with_map(map);
        Self { app: router(Arc::new(state)), store, key: phone.api_key.expose().to_owned(), _dir: dir }
    }

    async fn ask(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (status, text) = common::call(&self.app, req(method, uri, &self.key, body.as_ref())).await;
        (status, if text.is_empty() { Value::Null } else { common::json_of(&text) })
    }

    async fn ok(&self, method: &str, uri: &str, body: Option<Value>) -> Value {
        let (status, answer) = self.ask(method, uri, body).await;
        assert!(status.is_success(), "{method} {uri}: {status} {answer}");
        answer
    }

    /// As an app does: the radio may have added songs since the queue was read, so a stale edit is made again.
    async fn edit(&self, op: Value) -> Value {
        for _ in 0..20 {
            let version = self.ok("GET", "/api/queue", None).await["version"].clone();
            let edit = json!({"expect": version, "op": op});
            let (status, answer) = self.ask("POST", "/api/queue", Some(edit)).await;
            if status != StatusCode::CONFLICT {
                assert!(status.is_success(), "{op}: {status} {answer}");
                return answer;
            }
        }
        panic!("the queue never stood still for {op}");
    }

    /// Start a radio around the first song of the library, as an app does.
    async fn play(&self, item: &str) -> Value {
        let plan = self.ok("POST", "/api/radio", Some(json!({"item": item}))).await;
        let source = json!({"kind": "mix"});
        self.edit(json!({"op": "play_context", "source": source, "tracks": plan["tracks"], "start": 0, "seed": 1}))
            .await;
        plan
    }

    async fn track(&self, title: &str) -> String {
        let all = self.store.tracks_page(200, 0).await.unwrap();
        all.iter().find(|t| t.title == title).unwrap().uid.to_string()
    }

    /// Titles in the queue from the playing song on.
    async fn queue(&self) -> Vec<String> {
        let q = self.ok("GET", "/api/queue", None).await;
        let entries = q["entries"].as_array().unwrap();
        let at = entries.iter().position(|e| e["id"] == q["current"]).unwrap();
        entries[at..].iter().map(|e| e["track"].as_str().unwrap().to_owned()).collect()
    }

    /// The playing song ends as `reason`, `heard` seconds in, and the queue moves on.
    async fn ends(&self, reason: &str, heard: i64) {
        let track = self.queue().await.remove(0);
        let play = uuid::Uuid::now_v7();
        let t = i64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis())
            .unwrap()
            - heard * 1000;
        let ev = |seq: u32, at: i64, event: Value| json!({"play": play, "track": track, "seq": seq, "at": at, "event": event});
        let events = json!({"events": [
            ev(0, t, json!({"kind": "started", "at": 0})),
            ev(1, t + heard * 1000, json!({"kind": "ended", "at": heard * 1000, "reason": reason})),
        ]});
        self.ok("POST", "/api/plays", Some(events)).await;
        let from = self.ok("GET", "/api/queue", None).await["current"].clone();
        self.edit(json!({"op": "advance", "from": from})).await;
    }

    /// Wait until the background work made `what` true.
    async fn until(&self, says: &str, what: impl AsyncFn(&Self) -> bool) {
        for _ in 0..200 {
            if what(self).await {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("never: {says}");
    }

    async fn artist_of(&self, track: &str) -> String {
        // Asked as an app does: a song only a service has is not among the library's own.
        let song = self.ok("GET", &format!("/api/library/tracks/{track}"), None).await;
        song["artist"].as_str().unwrap().to_owned()
    }
}

#[tokio::test]
async fn a_radio_begins_with_its_song_and_goes_on_by_itself() {
    let s = Server::start(false).await;
    let song = s.track("Alder 1").await;
    assert_eq!(s.ok("GET", "/api/radio", None).await["radio"], Value::Null);
    let plan = s.play(&song).await;
    assert_eq!((&plan["of"]["name"], &plan["tracks"][0]), (&json!("Alder 1"), &json!(song)));
    let radio = s.ok("GET", "/api/radio", None).await["radio"].clone();
    assert_eq!(radio["of"]["kind"], "song", "the queue plays it, so it runs: {radio}");
    let songs = radio["songs"].as_array().unwrap();
    let fixed: Vec<bool> = songs.iter().map(|x| x["fixed"].as_bool().unwrap()).collect();
    assert_eq!(fixed.iter().filter(|f| **f).count(), 3, "{fixed:?}");

    let before = s.queue().await;
    s.ends("completed", 200).await;
    s.until("a song is added for the one that played", async |s| s.queue().await.len() >= before.len()).await;
    assert_eq!(s.queue().await[..3], before[1..4], "the next three stay");
    let all = s.queue().await;
    assert_eq!(all.iter().collect::<BTreeSet<_>>().len(), all.len(), "no song twice");
}

/// "Start radio" on an album and on an artist page.
#[tokio::test]
async fn a_radio_begins_around_an_album_or_an_artist() {
    let s = Server::start(false).await;
    let track = s.track("Alder 1").await;
    let song = s.ok("GET", &format!("/api/library/tracks/{track}"), None).await;
    for (id, kind, name) in [("album_id", "album", "album"), ("artist_id", "artist", "artist")] {
        let plan = s.play(song[id].as_str().unwrap()).await;
        assert_eq!((&plan["of"]["kind"], &plan["of"]["name"]), (&json!(kind), &song[name]));
        assert!(!s.queue().await.is_empty(), "{kind}: {plan}");
    }
}

/// "Start radio" on an area of the map.
#[tokio::test]
async fn a_radio_begins_among_artists_who_belong_together() {
    let s = Server::start(false).await;
    let mut artists = Vec::new();
    for name in ["Alder", "Cedar", "Elm"] {
        let song = s.ok("GET", &format!("/api/library/tracks/{}", s.track(&format!("{name} 1")).await), None).await;
        artists.push(song["artist_id"].clone());
    }
    let plan = s.ok("POST", "/api/radio", Some(json!({"artists": artists}))).await;
    assert_eq!(plan["of"]["kind"], "artist", "{plan}");
    assert!(artists.contains(&plan["of"]["item"]), "{plan}");
    assert!(plan["of"]["name"].as_str().unwrap().ends_with(" and more"), "{plan}");
    assert!(plan["tracks"].as_array().is_some_and(|t| !t.is_empty()), "{plan}");
    let nobody = json!({"artists": [uuid::Uuid::now_v7()]});
    assert_eq!(s.ask("POST", "/api/radio", Some(nobody)).await.0, StatusCode::NOT_FOUND);
}

/// Owner, 2026-12-24: a radio for finding music that isn't around any song.
#[tokio::test]
async fn a_radio_of_new_music_begins_from_the_whole_taste() {
    let s = Server::start(false).await;
    let (status, why) = s.ask("POST", "/api/radio", Some(json!({}))).await;
    assert_eq!(status, StatusCode::CONFLICT, "{why}");
    assert!(why["error"].as_str().unwrap().contains("Play or love a few songs"), "{why}");

    for name in ["Alder", "Cedar", "Elm"] {
        let song = s.ok("GET", &format!("/api/library/tracks/{}", s.track(&format!("{name} 1")).await), None).await;
        s.ok("PUT", &format!("/api/stars/artist/{}", song["artist_id"].as_str().unwrap()), None).await;
    }
    let plan = s.ok("POST", "/api/radio", Some(json!({}))).await;
    assert_eq!((&plan["of"]["kind"], &plan["controls"]["fresh"]), (&json!("taste"), &json!(90)), "{plan}");
    let first = s.artist_of(plan["tracks"][0].as_str().unwrap()).await;
    assert!(["Alder", "Cedar", "Elm"].contains(&first.as_str()), "it begins with one they like: {first}");
    let source = json!({"kind": "mix"});
    s.edit(json!({"op": "play_context", "source": source, "tracks": plan["tracks"], "start": 0, "seed": 1})).await;
    s.ends("completed", 200).await;
    s.until("it goes on", async |s| s.ok("GET", "/api/radio", None).await["radio"]["of"]["kind"] == "taste").await;
    s.until("a song only a service has comes", async |s| {
        for track in s.queue().await {
            if !ARTISTS[..HERE].contains(&s.artist_of(&track).await.as_str()) {
                return true;
            }
        }
        false
    })
    .await;
    // The next one around a song is as they had it.
    let plan = s.play(&s.track("Birch 1").await).await;
    assert_eq!(plan["controls"]["fresh"], 35);
}

/// Owner, 2026-12-24: a list plays as that list; a song from no list goes on as a radio.
#[tokio::test]
async fn a_song_played_by_itself_goes_on_as_a_radio_and_a_list_does_not() {
    let s = Server::start(false).await;
    let song = s.track("Alder 1").await;
    let play = |source: Value| json!({"op": "play_context", "source": source, "tracks": [song], "start": 0, "seed": 1});
    s.edit(play(json!({"kind": "liked"}))).await;
    s.edit(play(json!({"kind": "search", "query": "alder"}))).await;
    s.until("songs follow it", async |s| s.queue().await.len() > 3).await;
    assert_eq!(s.queue().await[0], song, "it is still the one that plays");
    let radio = s.ok("GET", "/api/radio", None).await["radio"].clone();
    assert_eq!((&radio["of"]["kind"], &radio["of"]["name"]), (&json!("song"), &json!("Alder 1")));
    s.ok("DELETE", "/api/radio", None).await;
    s.edit(play(json!({"kind": "liked"}))).await;
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    assert_eq!(s.queue().await.len(), 1, "the loved songs are a list, though there is one");
}

#[tokio::test]
async fn one_planned_while_another_plays_isnt_forgotten() {
    let s = Server::start(false).await;
    s.play(&s.track("Alder 1").await).await;
    let birch = s.track("Birch 1").await;
    let plan = s.ok("POST", "/api/radio", Some(json!({"item": birch}))).await;
    // The first one goes on before the app plays the second.
    s.ends("skipped", 5).await;
    s.ok("PUT", "/api/radio", Some(json!({"wander": 80, "fresh": 20, "language": 0}))).await;
    let source = json!({"kind": "mix"});
    s.edit(json!({"op": "play_context", "source": source, "tracks": plan["tracks"], "start": 0, "seed": 1})).await;
    assert_eq!(s.ok("GET", "/api/radio", None).await["radio"]["of"]["name"], "Birch 1");
}

#[tokio::test]
async fn hiding_an_artist_takes_them_out_and_can_be_undone() {
    let s = Server::start(false).await;
    s.play(&s.track("Alder 1").await).await;
    let next = s.queue().await[1].clone();
    let name = s.artist_of(&next).await;
    let song = s.ok("GET", &format!("/api/library/tracks/{next}"), None).await;
    let who = song["artist_id"].as_str().unwrap();
    let uri = format!("/api/exclusions/artist/{who}");
    s.ok("PUT", &uri, None).await;
    s.until("nothing by them is left, though it was next", async |s| {
        for t in &s.queue().await[1..] {
            if s.artist_of(t).await == name {
                return false;
            }
        }
        true
    })
    .await;
    let taste = s.ok("GET", "/api/taste", None).await;
    assert_eq!((&taste["hidden"][0]["kind"], &taste["hidden"][0]["name"]), (&json!("artist"), &json!(name)));
    s.ok("DELETE", &uri, None).await;
    assert_eq!(s.ok("GET", "/api/taste", None).await["hidden"], json!([]));
}

#[tokio::test]
async fn what_is_said_of_an_artist_shows_and_can_be_forgotten() {
    let s = Server::start(false).await;
    s.play(&s.track("Alder 1").await).await;
    let song = s.ok("GET", &format!("/api/library/tracks/{}", s.queue().await[1]), None).await;
    let uri = format!("/api/taste/artists/{}", song["artist_id"].as_str().unwrap());
    s.ok("PUT", &uri, Some(json!({"say": 1}))).await;
    let taste = s.ok("GET", "/api/taste", None).await;
    assert_eq!((&taste["artists"][0]["name"], &taste["artists"][0]["say"]), (&song["artist"], &json!(1)));
    s.ok("DELETE", &uri, None).await;
    assert_eq!(s.ok("GET", "/api/taste", None).await["artists"], json!([]));

    s.ok("PUT", "/api/taste/genres", Some(json!({"genre": "Folk Rock", "say": -1}))).await;
    let taste = s.ok("GET", "/api/taste", None).await;
    assert_eq!((&taste["genres"][0]["name"], &taste["genres"][0]["say"]), (&json!("folk rock"), &json!(-1)));
    assert_eq!(
        s.ask("PUT", "/api/taste/genres", Some(json!({"genre": " ", "say": 1}))).await.0,
        StatusCode::BAD_REQUEST
    );

    // Taken back, an artist is as before; and all of it can be forgotten at once.
    s.ok("PUT", &uri, Some(json!({"say": 1, "recall": true}))).await;
    assert_eq!(s.ok("GET", "/api/taste", None).await["artists"][0]["say"], json!(1));
    s.ok("DELETE", "/api/taste", None).await;
    let taste = s.ok("GET", "/api/taste", None).await;
    assert_eq!((&taste["artists"], &taste["genres"]), (&json!([]), &json!([])));
}

#[tokio::test]
async fn its_controls_turn_and_it_stops_after_the_playing_song() {
    let s = Server::start(false).await;
    s.play(&s.track("Alder 1").await).await;
    let before = s.queue().await;
    let turned = s.ok("PUT", "/api/radio", Some(json!({"wander": 90, "fresh": 0, "language": 50}))).await;
    assert_eq!(turned["radio"]["controls"], json!({"wander": 90, "fresh": 0, "language": 50}));
    assert_eq!(s.queue().await[..4], before[..4], "the next three stay");
    let stopped = s.ok("DELETE", "/api/radio", None).await;
    assert_eq!((&stopped["radio"], s.queue().await), (&Value::Null, before[..1].to_vec()));
}

#[tokio::test]
async fn new_music_is_found_while_it_plays() {
    let s = Server::start(false).await;
    s.play(&s.track("Alder 1").await).await;
    s.ok("PUT", "/api/radio", Some(json!({"wander": 50, "fresh": 100, "language": 0}))).await;
    s.until("a song by an artist only a service has comes in", async |s| {
        for t in s.queue().await {
            if ARTISTS[HERE..].contains(&s.artist_of(&t).await.as_str()) {
                return true;
            }
        }
        false
    })
    .await;
}

/// Not only a radio's: the songs a shuffle still has to come go too. What was queued by hand stays.
#[tokio::test]
async fn an_artist_turned_away_leaves_the_shuffle_that_plays() {
    let s = Server::start(false).await;
    let mut tracks = Vec::new();
    for t in ["Alder 1", "Birch 1", "Alder 2", "Birch 2", "Alder 3", "Birch 3", "Cedar 1"] {
        tracks.push(s.track(t).await);
    }
    s.edit(json!({"op": "set_shuffle", "shuffle": "pure", "seed": 1})).await;
    let source = json!({"kind": "liked"});
    s.edit(json!({"op": "play_context", "source": source, "tracks": tracks, "start": 0, "seed": 2})).await;
    let queued = s.track("Birch 4").await;
    s.edit(json!({"op": "append", "tracks": [queued]})).await;
    let birch = s.ok("GET", &format!("/api/library/tracks/{queued}"), None).await;
    s.ok("PUT", &format!("/api/exclusions/artist/{}", birch["artist_id"].as_str().unwrap()), None).await;
    let mut left = Vec::new();
    for t in s.queue().await {
        left.push(s.artist_of(&t).await);
    }
    assert_eq!(left[..2], ["Alder", "Birch"], "what plays, then the one queued by hand");
    left[2..].sort_unstable();
    assert_eq!(left[2..], ["Alder", "Alder", "Cedar"]);
}

/// A menu offers each of them by name.
#[tokio::test]
async fn a_song_of_several_artists_names_each() {
    let s = Server::start(false).await;
    let mut f = file("Sync/Duo/1.opus", "Duet", 1, Codec::Opus);
    f.tags.artists = vec![artist("Alder"), artist("Birch")];
    add_file(&s.store, &f).await;
    let song = s.ok("GET", &format!("/api/library/tracks/{}", s.track("Duet").await), None).await;
    let names: Vec<&str> = song["artists"].as_array().unwrap().iter().map(|a| a["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Alder", "Birch"]);
    assert_eq!(song["artists"][0]["id"], song["artist_id"], "the main one first");
    let alone = s.ok("GET", &format!("/api/library/tracks/{}", s.track("Alder 1").await), None).await;
    assert_eq!(alone.get("artists"), None);
}

#[tokio::test]
async fn a_guests_radio_is_made_of_new_music() {
    let s = Server::start(true).await;
    let found = s.ok("GET", "/api/discover/search?q=alder", None).await;
    let song =
        s.ok("POST", "/api/discover/materialise", Some(json!({"hit": found["hits"][0]["hit"]}))).await["track"].clone();
    let plan = s.play(song["id"].as_str().unwrap()).await;
    assert_eq!(plan["of"]["name"], song["title"]);
    assert!(plan["tracks"].as_array().unwrap().len() >= 3, "songs near it were found for them: {plan}");
    s.until("more come while it plays", async |s| s.queue().await.len() > 7).await;
    for t in s.queue().await {
        let seen = s.ok("GET", &format!("/api/library/tracks/{t}"), None).await;
        assert_eq!(seen["streamed"], "ytmusic", "{seen}");
        assert!(seen["title"].as_str().unwrap().ends_with(" Song"), "never one of the library's: {seen}");
    }
    // One they reached they can turn away.
    let recording = song["recording"].as_str().unwrap();
    s.ok("PUT", &format!("/api/exclusions/recording/{recording}"), None).await;
    let taste = s.ok("GET", "/api/taste", None).await;
    assert_eq!(taste["hidden"][0]["title"], song["title"]);
}

/// Looking at the queue again changes nothing by itself: the radio knows what it began around, and what the queue had.
#[tokio::test]
async fn a_radio_after_a_list_or_a_song_stays_as_it_was_chosen() {
    // New music, whenever it comes in, would change the later songs.
    let s = Server::with(false, Some(Arc::new(Forest { songs: false }))).await;
    s.ok("PATCH", "/api/me/settings", Some(json!({"keep_playing": true}))).await;
    let titles = ["Alder 1", "Birch 1", "Cedar 1", "Dogwood 1"];
    let mut list = Vec::new();
    for t in titles {
        list.push(s.track(t).await);
    }
    for (source, tracks) in
        [(json!({"kind": "liked"}), &list[..]), (json!({"kind": "search", "query": "a"}), &list[..1])]
    {
        let start = tracks.len() - 1;
        s.edit(json!({"op": "play_context", "source": source, "tracks": tracks, "start": start, "seed": 1})).await;
        s.until("songs follow", async |s| s.queue().await.len() > 5).await;
        s.ok("PUT", "/api/radio", Some(json!({"wander": 35, "fresh": 0, "language": 30}))).await;
        let chosen = s.queue().await;
        for t in tracks {
            assert_eq!(chosen.iter().filter(|c| *c == t).count(), usize::from(*t == tracks[start]), "{chosen:?}");
        }
        s.ok("PUT", "/api/radio", Some(json!({"wander": 35, "fresh": 0, "language": 30}))).await;
        assert_eq!(s.queue().await, chosen);
        // Nor do songs of the list come later.
        for _ in 0..12 {
            s.ends("completed", 200).await;
            s.ok("PUT", "/api/radio", Some(json!({"wander": 35, "fresh": 0, "language": 30}))).await;
            let next = s.queue().await;
            assert!(!next.iter().any(|t| tracks.contains(t)), "{next:?}");
        }
    }
}

#[tokio::test]
async fn a_song_the_listener_adds_isnt_played_again_by_the_radio() {
    let s = Server::start(false).await;
    s.play(&s.track("Alder 1").await).await;
    let last = s.queue().await.pop().unwrap();
    s.edit(json!({"op": "append", "tracks": [last]})).await;
    s.until("the radio chooses another one", async |s| {
        let all = s.queue().await;
        all.iter().filter(|t| **t == last).count() == 1 && all.len() > 9
    })
    .await;
}

/// Asking what plays used to write down the radio it had read a moment before, over what was chosen meanwhile.
#[tokio::test]
async fn asking_for_the_radio_writes_nothing() {
    let s = Server::start(false).await;
    let song = s.track("Alder 1").await;
    let plan = s.ok("POST", "/api/radio", Some(json!({"item": song}))).await;
    let user = s.store.user_by_name("owner").await.unwrap().unwrap().id;
    let tracks = serde_json::from_value(plan["tracks"].clone()).unwrap();
    let op = chorus_domain::queue::QueueOp::Replace { tracks, start: 0 };
    let version = s.store.queue(user).await.unwrap().queue.version();
    let mut tx = s.store.write().await.unwrap();
    tx.edit_queue(user, version, op).await.unwrap().unwrap();
    tx.commit().await.unwrap();
    let before = s.store.radio(user).await.unwrap();
    assert_eq!(s.ok("GET", "/api/radio", None).await["radio"]["of"]["name"], "Alder 1", "the planned one plays");
    s.ok("GET", "/api/taste", None).await;
    assert_eq!(s.store.radio(user).await.unwrap(), before);
}

/// With fewer artists than a radio starts with, it still follows what is hidden.
#[tokio::test]
async fn what_is_hidden_goes_however_few_are_left() {
    let s = Server::start(false).await;
    s.play(&s.track("Alder 1").await).await;
    s.until("only four artists are left, and nobody hidden", async |s| {
        let mut all_gone = true;
        for t in &s.queue().await[1..] {
            let song = s.ok("GET", &format!("/api/library/tracks/{t}"), None).await;
            if !ARTISTS[..4].contains(&song["artist"].as_str().unwrap()) {
                all_gone = false;
                let who = song["artist_id"].as_str().unwrap();
                s.ok("PUT", &format!("/api/exclusions/artist/{who}"), None).await;
            }
        }
        all_gone
    })
    .await;
}

#[tokio::test]
async fn a_radio_from_a_song_begins_with_it_however_many_the_artist_has() {
    let s = Server::start(false).await;
    for n in 6..=60 {
        let mut f = file(&format!("Sync/Alder/{n}.opus"), &format!("Alder {n}"), n, Codec::Opus);
        f.tags.artists = vec![artist("Alder")];
        f.tags.album_artists = vec![artist("Alder")];
        f.tags.album = "Rings 0".to_owned();
        add_file(&s.store, &f).await;
    }
    let song = s.track("Alder 60").await;
    let plan = s.ok("POST", "/api/radio", Some(json!({"item": song}))).await;
    assert_eq!(plan["tracks"][0], json!(song));
}

#[tokio::test]
async fn nobody_turned_away_is_looked_for() {
    let s = Server::start(false).await;
    let birch = s.ok("GET", &format!("/api/library/tracks/{}", s.track("Birch 1").await), None).await;
    s.ok("PUT", &format!("/api/exclusions/artist/{}", birch["artist_id"].as_str().unwrap()), None).await;
    s.play(&s.track("Alder 1").await).await;
    // Whether the service's song of an artist got a place here.
    let has = async |s: &Server, artist: &str| {
        let at = ARTISTS.iter().position(|a| *a == artist).unwrap();
        let stream = format!("ytmusic:songsong{at:03}").parse().unwrap();
        s.store.recording_of_stream(&stream).await.unwrap().is_some()
    };
    // The nearest of those nobody here has come first; Birch would be before them all.
    s.until("new music is found", async |s| has(s, "Ivy").await).await;
    s.ok("PUT", "/api/radio", Some(json!({"wander": 50, "fresh": 100, "language": 0}))).await;
    s.until("all of it", async |s| has(s, "Nettle").await).await;
    assert!(!has(&s, "Birch").await, "who was turned away isn't looked for");
}

/// Songs queued by themselves, with no list behind them: the radio's are in the user queue then.
#[tokio::test]
async fn a_radio_behind_queued_songs_follows_too() {
    let s = Server::start(false).await;
    s.ok("PATCH", "/api/me/settings", Some(json!({"keep_playing": true}))).await;
    s.edit(json!({"op": "append", "tracks": [s.track("Alder 1").await]})).await;
    s.until("songs follow", async |s| s.queue().await.len() > 5).await;
    let before = s.queue().await;
    s.ends("completed", 200).await;
    s.until("a song is added for the one that played", async |s| s.queue().await.len() >= before.len()).await;
}

/// No map, no service that knows them, no plays: the songs of its genre are a radio too, that can be steered.
#[tokio::test]
async fn an_artist_nobody_knows_has_a_radio_of_its_genre() {
    let s = Server::with(false, None).await;
    let song = s.track("Alder 1").await;
    let plan = s.play(&song).await;
    let artists = async |tracks: &[String]| {
        let mut out = BTreeSet::new();
        for t in tracks {
            out.insert(s.artist_of(t).await);
        }
        out
    };
    let tracks: Vec<String> =
        plan["tracks"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_owned()).collect();
    assert_eq!(tracks[0], song);
    let (its, techno) = (artists(&tracks).await, artists(&[s.track("Ginkgo 1").await, s.track("Hazel 1").await]).await);
    assert!(its.len() >= 5, "{its:?}");
    assert!(its.is_disjoint(&techno), "{its:?} has {techno:?}");
    let radio = s.ok("GET", "/api/radio", None).await["radio"].clone();
    assert_eq!(radio["of"]["name"], json!("Alder 1"), "it runs as a radio: {radio}");
}

/// A song that only streams, by somebody nobody is known to be near: their other songs play. Of somebody with this one
/// song it is said that there is no radio; before, that song alone was started as one.
#[tokio::test]
async fn a_streamed_song_nobody_is_near_plays_its_artists_others_or_says_why_not() {
    for guest in [true, false] {
        let s = Server::with(guest, None).await;
        let streamed = async |title: &str| {
            let found = s.ok("GET", &format!("/api/discover/search?q={}", title.replace(' ', "%20")), None).await;
            let hit = found["hits"].as_array().unwrap().iter().find(|h| h["title"] == title).unwrap()["hit"].clone();
            let placed = s.ok("POST", "/api/discover/materialise", Some(json!({"hit": hit}))).await;
            placed["track"]["id"].as_str().unwrap().to_owned()
        };
        let jam = streamed("Quince Jam").await;
        let plan = s.play(&jam).await;
        let tracks = plan["tracks"].as_array().unwrap();
        assert_eq!((tracks.len(), &tracks[0]), (4, &json!(jam)), "guest={guest}: {plan}");
        for t in tracks {
            assert_eq!(s.artist_of(t.as_str().unwrap()).await, "Quince");
        }
        let alone = streamed("Rowan Alone").await;
        let (status, said) = s.ask("POST", "/api/radio", Some(json!({"item": alone}))).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "guest={guest}: {said}");
        assert!(said["error"].as_str().unwrap().contains("music around it"), "{said}");
    }
}

/// Owner, 2026-12-26: "my brother tried to move things in a radio, but it was constantly changing and at some point the
/// move would not be applied". Every move had all songs after the third chosen again, the moved one too.
#[tokio::test]
async fn what_was_moved_stays_there_while_the_radio_goes_on() {
    for guest in [false, true] {
        let s = Server::start(guest).await;
        let song = if guest {
            let found = s.ok("GET", "/api/discover/search?q=alder", None).await;
            let hit = json!({"hit": found["hits"][0]["hit"]});
            let placed = s.ok("POST", "/api/discover/materialise", Some(hit)).await;
            placed["track"]["id"].as_str().unwrap().to_owned()
        } else {
            s.track("Alder 1").await
        };
        s.play(&song).await;
        s.until("songs to move", async |s| s.queue().await.len() > 7).await;
        // What new music it looks for at the start has come in.
        tokio::time::sleep(Duration::from_millis(500)).await;
        let q = s.ok("GET", "/api/queue", None).await;
        let id = |i: usize| q["entries"][i]["id"].clone();
        let tracks = s.queue().await;
        let mut wanted = tracks.clone();
        let moved = wanted.remove(7);
        wanted.insert(5, moved.clone());
        s.edit(json!({"op": "arrange", "entries": [id(7)], "beside": id(4), "after": true})).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(s.queue().await[..tracks.len()], wanted, "guest={guest}: a move changes nothing else");
        for skipped in 1..=3 {
            s.ends("skipped", 5).await;
            tokio::time::sleep(Duration::from_millis(300)).await;
            let now = s.queue().await;
            assert_eq!(now[..=5 - skipped], wanted[skipped..=5], "guest={guest}, after {skipped} skips");
        }
    }
}
