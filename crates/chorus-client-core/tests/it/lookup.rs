//! The app's own look-ups [G-450] against a stand-in that is the server, YouTube and YouTube's file
//! server at once. The last test asks the real one, by hand.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use chorus_client_core::api::Api;
use chorus_client_core::audio::{Hears, LastWay, StreamUrl};
use chorus_client_core::lookup::LookUps;
use chorus_domain::id::{TrackUid, Uid};
use chorus_domain::stream::ProviderId;
use serde_json::{Value, json};

#[derive(Debug, Default)]
struct Fake {
    url: String,
    /// Every request to YouTube: the operation, or the visitor a video was asked as.
    asked: Vec<String>,
    /// Visitors it has had enough of.
    refused: Vec<String>,
    visitors: u32,
    /// The `playabilityStatus` it answers.
    status: Option<Value>,
    /// The host the server names.
    host: Option<&'static str>,
    /// What the file server answers.
    file: Option<StatusCode>,
    /// The best sound's length, when it says it.
    length: Option<&'static str>,
    /// How often the file server was asked.
    files: u32,
    /// Whether the last look-up came with the header that spares the server.
    looks_up: bool,
    /// The listener's quality setting wants every song converted.
    converts: bool,
    /// The song is Bandcamp's, and the server tells its address.
    sound: Option<String>,
}

type Shared = Arc<Mutex<Fake>>;

async fn how(State(f): State<Shared>, Query(q): Query<HashMap<String, String>>, headers: HeaderMap) -> Json<Value> {
    let mut f = f.lock().unwrap();
    f.looks_up = headers.contains_key(chorus_wire::library::LOOKS_UP_HEADER);
    if f.converts && q.get("as_it_is").is_none_or(|v| v != "true") {
        return Json(json!({"video": null, "clients": []}));
    }
    if let Some(sound) = &f.sound {
        return Json(json!({"video": null, "clients": [], "sound": sound}));
    }
    let context = json!({"client": {"clientName": "VISIONOS", "clientVersion": "1.02", "userAgent": "a browser"}});
    let host = f.host.unwrap_or("www.youtube.com");
    Json(json!({"video": "4IJI6soiQhI", "clients": [{"name_id": 101, "host": host, "context": context}]}))
}

/// The queue's edits carry the header too: the server prepares what plays next from them.
async fn queue(State(f): State<Shared>, headers: HeaderMap) -> StatusCode {
    f.lock().unwrap().looks_up = headers.contains_key(chorus_wire::library::LOOKS_UP_HEADER);
    StatusCode::SERVICE_UNAVAILABLE
}

async fn youtube(
    State(f): State<Shared>,
    Path(what): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Json<Value> {
    let mut f = f.lock().unwrap();
    let said = |h: &str| headers.get(h).map(|v| v.to_str().unwrap().to_owned());
    assert_eq!(said("x-youtube-client-name").as_deref(), Some("101"));
    assert_eq!(said("x-youtube-client-version").as_deref(), Some("1.02"));
    assert_eq!(said("user-agent").as_deref(), Some("a browser"));
    assert_eq!(said("authorization"), None, "the server's key stays with the server");
    if what == "visitor_id" {
        f.visitors += 1;
        f.asked.push(what);
        return Json(json!({"responseContext": {"visitorData": format!("v{}", f.visitors)}}));
    }
    assert_eq!((what.as_str(), &body["videoId"]), ("player", &json!("4IJI6soiQhI")));
    let visitor = body["context"]["client"]["visitorData"].as_str().unwrap().to_owned();
    assert_eq!(said("x-goog-visitor-id").as_ref(), Some(&visitor));
    f.asked.push(visitor.clone());
    if f.refused.contains(&visitor) {
        let why = "Sign in to confirm you\u{2019}re not a bot";
        return Json(json!({"playabilityStatus": {"status": "LOGIN_REQUIRED", "reason": why}}));
    }
    let sound = |mime: &str, bitrate: u64, at: &str| json!({"mimeType": mime, "bitrate": bitrate, "url": at});
    let opus = "audio/webm; codecs=\"opus\"";
    let mut best = sound(opus, 135_000, &format!("{}/best", f.url));
    if let Some(length) = f.length {
        best["contentLength"] = json!(length);
    }
    let flat = json!({"mimeType": opus, "bitrate": 160_000, "isDrc": true, "url": format!("{}/flat", f.url)});
    Json(json!({
        "playabilityStatus": f.status.clone().unwrap_or(json!({"status": "OK"})),
        "streamingData": {"adaptiveFormats": [
            sound("video/mp4; codecs=\"avc1\"", 900_000, &format!("{}/film", f.url)),
            sound("audio/mp4; codecs=\"mp4a.40.2\"", 130_000, &format!("{}/aac", f.url)),
            sound(opus, 51_000, &format!("{}/small", f.url)),
            best,
            sound(opus, 999_000, "https://elsewhere.example/not-youtube"),
            flat,
        ]},
    }))
}

async fn file(State(f): State<Shared>) -> Response {
    let mut f = f.lock().unwrap();
    f.files += 1;
    match f.file {
        Some(status) => status.into_response(),
        None => (StatusCode::PARTIAL_CONTENT, [(header::CONTENT_RANGE, "bytes 0-0/3433755")], "x").into_response(),
    }
}

/// The stand-in, an app signed in to it, and the app's look-ups.
async fn start() -> (Shared, Api, LookUps) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let fake = Arc::new(Mutex::new(Fake { url: url.clone(), ..Fake::default() }));
    let app = axum::Router::new()
        .route("/api/library/tracks/{id}/look-up", get(how))
        .route("/api/queue", post(queue))
        .route("/youtubei/v1/{what}", post(youtube))
        .fallback(get(file))
        .with_state(fake.clone());
    tokio::spawn(async move { axum::serve(l, app).await });
    let api = Api::new(&url, "key".to_owned()).unwrap();
    (fake, api, LookUps::at(&url))
}

fn song() -> TrackUid {
    Uid::from_uuid(uuid::Uuid::new_v4())
}

async fn finds(l: &LookUps, api: &Api) -> bool {
    l.find(api, song(), ProviderId::YtMusic).await.is_some()
}

fn asked(f: &Shared) -> Vec<String> {
    std::mem::take(&mut f.lock().unwrap().asked)
}

#[tokio::test]
async fn bandcamps_sound_is_read_where_the_server_says_and_nowhere_else() {
    let (fake, api, l) = start().await;
    let at = format!("{}/sound", fake.lock().unwrap().url);
    fake.lock().unwrap().sound = Some(at.clone());
    let found = l.find(&api, song(), ProviderId::Bandcamp).await.unwrap();
    assert_eq!((found.url.as_str(), found.bytes), (at.as_str(), 3_433_755));
    assert!(asked(&fake).is_empty(), "YouTube isn't asked");

    for _ in 0..4 {
        fake.lock().unwrap().file = Some(StatusCode::FORBIDDEN);
        assert!(l.find(&api, song(), ProviderId::Bandcamp).await.is_none(), "the server is asked instead");
    }
    {
        let mut f = fake.lock().unwrap();
        (f.file, f.sound) = (None, None);
    }
    assert!(finds(&l, &api).await, "Bandcamp's trouble isn't YouTube's");

    fake.lock().unwrap().sound = Some("https://elsewhere.example/sound".into());
    assert!(LookUps::new().find(&api, song(), ProviderId::Bandcamp).await.is_none(), "only Bandcamp's own servers");
}

#[tokio::test]
async fn a_song_is_found_without_the_server() {
    let (fake, api, l) = start().await;
    let found = l.find(&api, song(), ProviderId::YtMusic).await.unwrap();
    let best = format!("{}/best", fake.lock().unwrap().url);
    assert_eq!((found.url.as_str(), found.bytes), (best.as_str(), 3_433_755), "the best Opus, from YouTube's hosts");
    assert!(!format!("{found:?}").contains("http"), "the address names the listener's IP");
    assert!(!fake.lock().unwrap().looks_up);
    assert!(finds(&l, &api).await);
    assert!(fake.lock().unwrap().looks_up, "the server needn't prepare them any more");
    fake.lock().unwrap().looks_up = false;
    let next = chorus_domain::queue::QueueOp::Append { tracks: vec![song()] };
    assert!(api.edit_queue(chorus_domain::queue::QueueVersion(1), &next).await.is_err());
    assert!(fake.lock().unwrap().looks_up, "nor what an edit of the queue plays next");
    assert_eq!(asked(&fake), ["visitor_id", "v1", "v1"], "one visitor for every song");
    assert!(l.find(&api, song(), ProviderId::SoundCloud).await.is_none());
    assert_eq!(asked(&fake), [""; 0]);
}

#[tokio::test]
async fn turned_away_it_comes_back_as_somebody_new_and_then_leaves_youtube_alone() {
    let (fake, api, l) = start().await;
    assert!(finds(&l, &api).await);
    asked(&fake);
    fake.lock().unwrap().refused = vec!["v1".into()];
    assert!(finds(&l, &api).await);
    assert_eq!(asked(&fake), ["v1", "visitor_id", "v2"]);
    fake.lock().unwrap().refused = vec!["v2".into(), "v3".into()];
    assert!(!finds(&l, &api).await);
    assert_eq!(asked(&fake), ["v2", "visitor_id", "v3"]);
    assert!(!finds(&l, &api).await);
    assert_eq!(asked(&fake), [""; 0], "resting");
    let _ = api.track_look_up(song(), false).await.unwrap();
    assert!(!fake.lock().unwrap().looks_up, "the server prepares streams again");
}

#[tokio::test]
async fn one_song_that_cannot_be_had_stops_nothing_but_a_row_of_failures_does() {
    let (fake, api, l) = start().await;
    fake.lock().unwrap().status = Some(json!({"status": "LOGIN_REQUIRED", "reason": "Sign in to confirm your age"}));
    for _ in 0..5 {
        assert!(!finds(&l, &api).await);
    }
    assert_eq!(asked(&fake).len(), 6, "asked every time");
    fake.lock().unwrap().status = None;
    assert!(finds(&l, &api).await);
    asked(&fake);
    fake.lock().unwrap().file = Some(StatusCode::FORBIDDEN);
    for _ in 0..5 {
        assert!(!finds(&l, &api).await);
    }
    assert_eq!(asked(&fake).len(), 3);
}

#[tokio::test]
async fn an_address_is_asked_for_once_ahead_or_not_until_it_stops_working() {
    let (fake, api, l) = start().await;
    fake.lock().unwrap().length = Some("3433755");
    let song = song();
    l.soon(&api, song, ProviderId::YtMusic);
    let find = || l.find(&api, song, ProviderId::YtMusic);
    let (a, b) = tokio::join!(find(), find());
    assert_eq!((a.as_ref().map(|f| f.bytes), a == b), (Some(3_433_755), true));
    assert_eq!(asked(&fake), ["visitor_id", "v1"], "everybody waits for the one answer");
    assert_eq!(fake.lock().unwrap().files, 0, "YouTube said the length: nothing to try");
    let Hears(tell) = l.hears(song);
    tell(false);
    assert!(find().await.is_some());
    assert_eq!(asked(&fake), ["v1"], "the refused address is forgotten");
    // Read well, the failures start over; three in a row leave YouTube alone.
    for (well, asks) in [(true, 1), (false, 1), (false, 1), (false, 0)] {
        tell(well);
        assert_eq!(finds(&l, &api).await, asks > 0);
        assert_eq!(asked(&fake).len(), asks);
    }
}

/// The server has just said that it can't get `track`: what the player is given instead, or told.
async fn last(l: &LookUps, api: &Api, track: TrackUid) -> Result<StreamUrl, String> {
    let LastWay(way) = l.last_way(api, track, ProviderId::YtMusic).unwrap();
    tokio::task::spawn_blocking(move || way("YouTube is limiting this server")).await.unwrap()
}

const BOTH: &str = "YouTube is limiting this server. YouTube refuses this device too";

#[tokio::test]
async fn when_the_server_is_refused_too_the_app_asks_once_more_even_while_it_rests() {
    let (fake, api, l) = start().await;
    fake.lock().unwrap().refused = (1..=2).map(|n| format!("v{n}")).collect();
    assert!(!finds(&l, &api).await);
    assert!(!finds(&l, &api).await);
    assert_eq!(asked(&fake), ["visitor_id", "v1"], "it rests");

    fake.lock().unwrap().length = Some("3433755");
    fake.lock().unwrap().visitors = 2;
    let song = song();
    let url = last(&l, &api, song).await.unwrap();
    assert_eq!(asked(&fake), ["visitor_id", "v3"], "as somebody new");
    assert!(url.url.ends_with("/best") && url.part.is_some());
    assert_eq!(last(&l, &api, song).await.unwrap(), url);
    assert_eq!(asked(&fake), [""; 0], "the address is kept");
    assert!(!finds(&l, &api).await, "nothing was read yet");
    let Some(Hears(tell)) = url.hears else { panic!("nobody hears") };
    tell(true);
    assert!(finds(&l, &api).await, "YouTube sends songs again: the rest is over");
    assert_eq!(asked(&fake), ["v3"]);
}

#[tokio::test]
async fn refused_everywhere_the_app_says_so_and_does_not_ask_again_at_once() {
    let (fake, api, l) = start().await;
    fake.lock().unwrap().refused = (1..9).map(|n| format!("v{n}")).collect();
    assert_eq!(last(&l, &api, song()).await.unwrap_err(), BOTH);
    assert_eq!(asked(&fake), ["visitor_id", "v1"]);
    for _ in 0..3 {
        assert_eq!(last(&l, &api, song()).await.unwrap_err(), BOTH, "still true");
    }
    assert!(!finds(&l, &api).await);
    assert_eq!(asked(&fake), [""; 0]);
    assert!(l.last_way(&api, song(), ProviderId::SoundCloud).is_none());

    // A song that nobody gets this way is no refusal.
    l.moved();
    fake.lock().unwrap().refused.clear();
    fake.lock().unwrap().status = Some(json!({"status": "UNPLAYABLE"}));
    let only_this = last(&l, &api, song()).await.unwrap_err();
    assert_eq!(only_this, "YouTube is limiting this server. This device can't get the song from YouTube either");
    fake.lock().unwrap().status = None;
    assert!(last(&l, &api, song()).await.is_ok());
}

#[tokio::test]
async fn another_network_starts_everything_over() {
    let (fake, api, l) = start().await;
    fake.lock().unwrap().length = Some("3433755");
    let song = song();
    let find = || l.find(&api, song, ProviderId::YtMusic);
    assert!(find().await.is_some());
    assert_eq!(asked(&fake), ["visitor_id", "v1"]);
    let Hears(of_the_old_one) = l.hears(song);
    l.moved();
    assert!(find().await.is_some());
    assert_eq!(asked(&fake), ["visitor_id", "v2"], "another address, asked for as somebody new");
    for _ in 0..3 {
        of_the_old_one(false);
    }
    assert!(find().await.is_some());
    assert_eq!(asked(&fake), [""; 0], "what the old network's address did says nothing here");

    fake.lock().unwrap().refused = (2..=3).map(|n| format!("v{n}")).collect();
    assert!(!finds(&l, &api).await);
    asked(&fake);
    assert!(!finds(&l, &api).await);
    assert_eq!(asked(&fake), [""; 0], "it rests");
    l.moved();
    assert!(finds(&l, &api).await, "the rest was the old network's");
    assert_eq!(asked(&fake), ["visitor_id", "v4"]);
}

#[tokio::test]
async fn a_song_the_server_converts_is_taken_as_it_is_only_when_that_is_wanted_or_nothing_else_is_left() {
    let (fake, api, l) = start().await;
    fake.lock().unwrap().converts = true;
    assert!(!finds(&l, &api).await);
    assert_eq!(asked(&fake), [""; 0]);
    assert!(l.find_as_it_is(&api, song(), ProviderId::YtMusic).await.is_some(), "a download says how it wants it");
    assert!(last(&l, &api, song()).await.is_ok(), "the server can't get it");
}

#[tokio::test]
async fn nothing_is_sent_to_a_host_that_is_not_youtubes() {
    for host in ["evil.example", "evil.example/.youtube.com", "evil.example#.youtube.com", "a@evil.example:1"] {
        let (fake, api, l) = start().await;
        fake.lock().unwrap().host = Some(host);
        assert!(!finds(&l, &api).await, "{host}");
        assert_eq!(asked(&fake), [""; 0], "{host}");
    }
}

/// By hand, never in CI: `CHORUS_LOOK_UP_CLIENTS` holds what `options.look_up_clients()` printed.
#[tokio::test]
#[ignore = "asks YouTube"]
async fn the_real_youtube_gives_a_song() {
    let clients: Value = serde_json::from_str(&std::env::var("CHORUS_LOOK_UP_CLIENTS").unwrap()).unwrap();
    let app = axum::Router::new().fallback(get(move || {
        let clients = clients.clone();
        async move { Json(json!({"video": "4IJI6soiQhI", "clients": clients})) }
    }));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api = Api::new(&format!("http://{}", l.local_addr().unwrap()), "key".to_owned()).unwrap();
    tokio::spawn(async move { axum::serve(l, app).await });
    let began = std::time::Instant::now();
    let found = LookUps::new().find(&api, song(), ProviderId::YtMusic).await.expect("YouTube gave the stream");
    println!("{} bytes in {:?}", found.bytes, began.elapsed());
    assert!(found.bytes > 1_000_000);
}
