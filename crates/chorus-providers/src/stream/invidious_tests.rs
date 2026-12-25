use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::header::{CONTENT_RANGE, LOCATION, RETRY_AFTER};
use axum::response::{IntoResponse, Response as Answered};
use axum::routing::get;
use reqwest::header::{CONTENT_TYPE, HeaderMap};

use super::answer::ListedFormat;
use super::*;

impl Mirrors {
    /// Made-up sites on this machine.
    pub(in crate::stream) fn at(addresses: &[String]) -> Self {
        let urls: Vec<Url> = addresses.iter().map(|a| Url::parse(a).unwrap()).collect();
        let client = || Client::builder().user_agent(USER_AGENT);
        let api = client().timeout(ANSWER).build().unwrap();
        Self::with_clients(urls.iter(), api, client().read_timeout(SILENCE).build().unwrap())
    }

    /// Those waited for this long where there are cookies.
    pub(in crate::stream) fn cookies_after(self, cookies_wait: Duration) -> Self {
        Self { cookies_wait, ..self }
    }
}

const AT: UnixMs = UnixMs(1_800_000_000_000);
const SONG_LEN: usize = 50_000;

fn at(seconds: i64) -> UnixMs {
    UnixMs(AT.0 + seconds * 1000)
}

fn video() -> StreamRef {
    StreamRef::parse(ProviderId::YouTube, "4IJI6soiQhI").unwrap()
}

/// What a made-up site does when it is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Site {
    Works,
    /// Its proxy fails for Opus.
    NoOpus,
    Down,
    /// It fails the first time only.
    Hiccup,
    /// It wants a person.
    BotCheck,
    /// It says when to come back.
    Busy,
    /// It doesn't have the video.
    NoSuchSong,
    /// YouTube told it that the video is gone.
    Removed,
    /// YouTube refuses it as well.
    Refused,
    /// Its audio is shorter than it lists.
    Cut,
}

#[derive(Debug, Clone)]
struct Seen {
    does: Site,
    videos: Arc<AtomicUsize>,
    audio: Arc<AtomicUsize>,
}

async fn api(State(seen): State<Seen>, Path(id): Path<String>) -> Answered {
    let before = seen.videos.fetch_add(1, Ordering::SeqCst);
    assert_eq!(id, "4IJI6soiQhI");
    match seen.does {
        Site::Down => StatusCode::BAD_GATEWAY.into_response(),
        Site::Hiccup if before == 0 => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        Site::BotCheck => axum::response::Html("<p>Are you a person?</p>").into_response(),
        Site::Busy => (StatusCode::TOO_MANY_REQUESTS, [(RETRY_AFTER, "3600")]).into_response(),
        Site::NoSuchSong => {
            (StatusCode::NOT_FOUND, axum::Json(serde_json::json!({ "error": "no such video" }))).into_response()
        }
        Site::Removed | Site::Refused => {
            let why = if seen.does == Site::Removed {
                "This video is private"
            } else {
                "Sign in to confirm you're not a bot"
            };
            (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(serde_json::json!({ "error": why }))).into_response()
        }
        Site::Works | Site::Hiccup | Site::NoOpus | Site::Cut => {
            let listed = if seen.does == Site::Cut { SONG_LEN + 1 } else { SONG_LEN };
            axum::Json(serde_json::json!({
                "lengthSeconds": 4,
                "adaptiveFormats": [
                    { "itag": "137", "type": "video/mp4; codecs=\"avc1\"", "bitrate": "4000000", "clen": "9" },
                    { "itag": "140", "type": "audio/mp4; codecs=\"mp4a.40.2\"", "bitrate": "130000",
                      "clen": listed.to_string() },
                    { "itag": "251", "type": "audio/webm; codecs=\"opus\"", "bitrate": "120000",
                      "clen": listed.to_string() },
                ],
            }))
            .into_response()
        }
    }
}

async fn latest(State(seen): State<Seen>, Query(q): Query<Vec<(String, String)>>) -> Answered {
    let itag = q.iter().find(|(k, _)| k == "itag").map(|(_, v)| v.clone()).unwrap();
    if seen.does == Site::NoOpus && itag == "251" {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    (StatusCode::FOUND, [(LOCATION, format!("/sound/{itag}?expire=4102444800"))]).into_response()
}

async fn sound(State(seen): State<Seen>, headers: axum::http::HeaderMap) -> Answered {
    seen.audio.fetch_add(1, Ordering::SeqCst);
    assert_eq!(headers.get(RANGE).unwrap(), "bytes=0-0");
    let range = format!("bytes 0-0/{SONG_LEN}");
    (
        StatusCode::PARTIAL_CONTENT,
        [(CONTENT_TYPE.as_str(), "audio/webm"), (CONTENT_RANGE.as_str(), range.as_str())],
        vec![1u8],
    )
        .into_response()
}

async fn site(does: Site) -> (String, Seen) {
    let seen = Seen { does, videos: Arc::default(), audio: Arc::default() };
    let app = Router::new()
        .route("/api/v1/videos/{id}", get(api))
        .route("/latest_version", get(latest))
        .route("/sound/{itag}", get(sound))
        .with_state(seen.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await });
    (base, seen)
}

#[test]
fn an_address_is_https_and_a_public_name() {
    let of = |s: &str| s.parse::<Address>().map(|a| a.0.to_string());
    assert_eq!(of("https://a.example.org"), Ok("https://a.example.org/".into()));
    assert_eq!(of(" https://a.example.org:8443/inv/ "), Ok("https://a.example.org:8443/inv/".into()));
    for (bad, why) in [
        ("a.example.org", BadAddress::NotOne),
        ("", BadAddress::NotOne),
        ("http://a.example.org", BadAddress::NotHttps),
        ("https://192.0.2.1", BadAddress::NoName),
        ("https://[2001:db8::1]", BadAddress::NoName),
        ("https://localhost", BadAddress::NoName),
        ("https://me:word@a.example.org", BadAddress::TooMuch),
        ("https://a.example.org/?x=1", BadAddress::TooMuch),
    ] {
        assert_eq!(of(bad), Err(why), "{bad}");
    }
}

#[test]
fn a_site_is_left_alone_longer_each_time() {
    let mut r = Rest::default();
    assert_eq!(r.begin(AT, &Trouble::Song("none".into())), None, "nothing against the site");
    let down = Trouble::Down("HTTP 502".into());
    for wait in AGAIN_AFTER.iter().chain(AGAIN_AFTER.last()) {
        assert_eq!(r.begin(AT, &down), Some(after(AT, *wait)));
    }
    let of = |t: &Trouble| Rest::default().begin(AT, t).unwrap();
    assert_eq!(of(&Trouble::Wait("HTTP 429".into(), None)), after(AT, ASKED_TO_WAIT));
    assert_eq!(of(&Trouble::Wait("HTTP 429".into(), Some(at(3600)))), at(3600));
    assert_eq!(of(&Trouble::Wait("HTTP 429".into(), Some(at(9_000_000)))), after(AT, TURNED_AWAY));
    assert_eq!(of(&Trouble::TurnedAway("a login".into())), after(AT, TURNED_AWAY));
}

#[test]
fn songs_are_asked_for_slowly_and_downloads_more_so() {
    let mut p = Pace::default();
    for s in 0..3 {
        assert_eq!(p.full(at(s), Who::Later), None);
        p.count(at(s), Who::Later);
    }
    assert_eq!(p.full(at(3), Who::Later), Some(at(60)), "a minute after the first of the three");
    assert_eq!(p.full(at(3), Who::Person), None, "somebody who waits has some left");
    for s in 3..6 {
        p.count(at(s), Who::Person);
    }
    assert_eq!(p.full(at(6), Who::Person), Some(at(60)));
    assert_eq!(p.full(at(61), Who::Person), None);

    let mut p = Pace::default();
    for i in 0..40 {
        p.count(at(i * 60), Who::Later);
    }
    assert_eq!(p.full(at(2460), Who::Later), Some(at(3600)), "enough for this hour");
    assert_eq!(p.full(at(2460), Who::Person), None);
}

#[test]
fn an_answer_that_is_a_page_turns_chorus_away() {
    let judged = |status: u16, kind: &'static str, wanted| {
        let mut h = HeaderMap::new();
        h.insert(CONTENT_TYPE, reqwest::header::HeaderValue::from_static(kind));
        as_wanted(StatusCode::from_u16(status).unwrap(), &h, wanted)
    };
    assert_eq!(judged(200, "application/json", Wanted::Json), Ok(()));
    assert_eq!(judged(206, "audio/webm", Wanted::Audio), Ok(()));
    for (status, kind, wanted) in [
        (200, "text/html; charset=utf-8", Wanted::Json),
        (200, "text/html", Wanted::Audio),
        (403, "application/json", Wanted::Json),
        (401, "text/plain", Wanted::Audio),
    ] {
        assert!(matches!(judged(status, kind, wanted), Err(Trouble::TurnedAway(_))), "{status} {kind}");
    }
    assert!(matches!(judged(502, "text/html", Wanted::Json), Err(Trouble::Down(_))), "a proxy whose site is away");
    assert!(matches!(judged(403, "text/plain", Wanted::Audio), Err(Trouble::Down(_))), "only this address");
    assert!(matches!(judged(404, "application/json", Wanted::Json), Err(Trouble::Song(_))));
    assert!(matches!(judged(200, "application/json", Wanted::Audio), Err(Trouble::Down(_))));
    let mut h = HeaderMap::new();
    h.insert("cf-mitigated", reqwest::header::HeaderValue::from_static("challenge"));
    assert!(matches!(as_wanted(StatusCode::SERVICE_UNAVAILABLE, &h, Wanted::Json), Err(Trouble::TurnedAway(_))));
}

#[test]
fn the_best_opus_is_tried_first_then_the_best_other() {
    let listed = |itag: u64, kind: &str, bitrate: u64| ListedFormat {
        itag: itag.into(),
        kind: kind.to_owned(),
        bitrate: bitrate.into(),
        clen: serde_json::Value::Null,
    };
    let v = Video {
        formats: vec![
            listed(249, "audio/webm; codecs=\"opus\"", 50_000),
            listed(140, "audio/mp4; codecs=\"mp4a.40.2\"", 130_000),
            listed(18, "video/mp4; codecs=\"avc1\"", 500_000),
            listed(251, "audio/webm; codecs=\"opus\"", 120_000),
            listed(251, "audio/webm; codecs=\"opus\"", 110_000),
            listed(139, "audio/mp4; codecs=\"mp4a.40.5\"", 48_000),
        ],
        ..Video::default()
    };
    let itags: Vec<u64> = v.to_try().iter().map(|f| f.itag).collect();
    assert_eq!(itags, [251, 140, 249]);
}

#[test]
fn an_address_is_kept_no_longer_than_youtubes_own() {
    let of = |q: &str| expiry(&Url::parse(&format!("https://a.example.org/x?{q}")).unwrap(), AT);
    assert_eq!(of("expire=1800000100"), Some(at(100)));
    assert_eq!(of("expire=9999999999"), Some(at(6 * 3600)));
    assert_eq!(of("a=b"), None);
}

#[tokio::test]
async fn a_song_comes_from_the_first_site_that_has_it() {
    let (down, asked_down) = site(Site::Down).await;
    let (works, asked) = site(Site::Works).await;
    let m = Mirrors::at(&[down, works.clone(), works]);
    assert_eq!(m.sites().len(), 2, "one listed twice is one");
    let r = m.resolve(&video()).await.unwrap();
    assert!(r.url.ends_with("/sound/251?expire=4102444800"), "where the redirect led: {}", r.url);
    assert_eq!((r.container.as_deref(), r.codec.as_deref()), (Some("webm"), Some("opus")));
    assert_eq!((r.size, r.duration_ms, r.bitrate_kbps), (Some(SONG_LEN as u64), Some(4000), Some(100)));
    assert_eq!(r.mirror.as_deref(), Some("127.0.0.1"));
    // The one that was down is left alone.
    m.resolve(&video()).await.unwrap();
    assert_eq!(asked_down.videos.load(Ordering::SeqCst), 1);
    assert_eq!((asked.videos.load(Ordering::SeqCst), asked.audio.load(Ordering::SeqCst)), (2, 2));
}

#[tokio::test]
async fn the_only_site_is_asked_twice_before_it_is_left_alone() {
    let (base, _) = site(Site::Hiccup).await;
    let m = Mirrors::at(&[base]);
    assert!(m.resolve(&video()).await.is_ok(), "one failure says little");
    let (base, seen) = site(Site::Down).await;
    let m = Mirrors::at(&[base]);
    for _ in 0..2 {
        assert!(matches!(m.resolve(&video()).await, Err(NoMirror::NotNow(_))));
    }
    assert_eq!(seen.videos.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_format_that_fails_gives_way_to_the_next() {
    let (base, _) = site(Site::NoOpus).await;
    let r = Mirrors::at(&[base]).resolve(&video()).await.unwrap();
    assert_eq!((r.format_id.as_deref(), r.container.as_deref()), (Some("140"), Some("m4a")));
}

#[tokio::test]
async fn a_site_that_shows_a_page_or_asks_to_wait_is_not_asked_again() {
    for (does, least) in [(Site::BotCheck, TURNED_AWAY), (Site::Busy, Duration::from_secs(3600))] {
        let (base, seen) = site(does).await;
        let m = Mirrors::at(&[base]);
        let before = now();
        for _ in 0..2 {
            let Err(NoMirror::NotNow(until)) = m.resolve(&video()).await else { panic!("{does:?}") };
            assert!(until >= after(before, least), "{does:?}");
        }
        assert_eq!(seen.videos.load(Ordering::SeqCst), 1, "{does:?}");
    }
}

#[tokio::test]
async fn a_song_a_site_does_not_have_is_no_reason_to_leave_it_alone() {
    for does in [Site::NoSuchSong, Site::Cut] {
        let (base, seen) = site(does).await;
        let m = Mirrors::at(&[base]);
        for _ in 0..2 {
            assert!(matches!(m.resolve(&video()).await, Err(NoMirror::NotThisSong(_))), "{does:?}");
        }
        assert_eq!(seen.videos.load(Ordering::SeqCst), 2, "{does:?}");
        assert_eq!(m.shut(Who::Person), None, "{does:?}");
    }
}

#[tokio::test]
async fn a_video_youtube_took_away_is_no_reason_either_but_a_refused_site_rests() {
    let (gone, _) = site(Site::Removed).await;
    let mirrors = Mirrors::at(&[gone]);
    assert_eq!(mirrors.resolve(&video()).await, Err(NoMirror::NotThisSong("This video is private".into())));
    assert_eq!(mirrors.shut(Who::Person), None, "the next song may be there");
    let (refused, _) = site(Site::Refused).await;
    let mirrors = Mirrors::at(&[refused]);
    assert!(matches!(mirrors.resolve(&video()).await, Err(NoMirror::NotNow(_))));
    assert!(mirrors.shut(Who::Person).is_some());
}

#[tokio::test]
async fn at_most_three_sites_are_asked_for_a_song() {
    let mut sites = Vec::new();
    for _ in 0..=MOST_ASKED {
        sites.push(site(Site::NoSuchSong).await);
    }
    let bases: Vec<String> = sites.iter().map(|(base, _)| base.clone()).collect();
    assert!(Mirrors::at(&bases).resolve(&video()).await.is_err());
    let asked: Vec<usize> = sites.iter().map(|(_, seen)| seen.videos.load(Ordering::SeqCst)).collect();
    assert_eq!(asked, [1, 1, 1, 0]);
}

/// The real clients only go to public addresses, over https, wherever a name leads.
#[tokio::test]
async fn the_real_client_does_not_ask_this_machine() {
    let (base, seen) = site(Site::Works).await;
    let m = Mirrors::new(&[]).unwrap();
    for client in [&m.api, &m.audio] {
        assert!(client.get(&base).send().await.is_err());
        assert!(client.get("https://localhost/").send().await.is_err());
    }
    assert_eq!(seen.videos.load(Ordering::SeqCst), 0);
}

#[test]
fn the_sites_change_and_one_that_stays_keeps_its_rest() {
    let list = |text: &str| addresses(text).unwrap();
    let m = Mirrors::new(&list("https://a.example.org\nhttps://b.example.org")).unwrap();
    m.sites()[0].note(&Trouble::Down("away".into()));
    m.ask_at(&list("https://c.example.org\nhttps://a.example.org"));
    assert_eq!(m.hosts(), ["c.example.org", "a.example.org"]);
    let resting: Vec<bool> = m.sites().iter().map(|s| s.resting(now()).is_some()).collect();
    assert_eq!(resting, [false, true]);
    m.ask_at(&[]);
    assert!(!m.has_sites());
    let refused = addresses("https://a.example.org http://b.example.org").unwrap_err();
    assert!(refused.starts_with("`http://b.example.org`: "), "{refused}");
}
