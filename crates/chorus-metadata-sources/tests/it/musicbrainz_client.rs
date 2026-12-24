//! The MusicBrainz client against a local mock server (never the real service): request shapes,
//! the User-Agent, the one-request-per-interval gate, 503 retries and how failures are classified.

use crate::mock;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use chorus_domain::id::{Isrc, Mbid};
use chorus_domain::retry::RetryClass;
use chorus_metadata_sources::musicbrainz::{FAILURES, MAX_RETRIES, MAX_RETRY_AFTER, MusicBrainz, SHARED_RETRIES};
use chorus_providers::http::Answer;
use chorus_providers::stream::budget::{Who, asked_by};
use mock::{Mock, ok};

const ARCHANGEL: &str = r#"{"id":"4c6a6a3e-61c9-4f7a-8dd4-07c7f0bd2c4e","score":"100","title":"Archangel","length":238000,
    "artist-credit":[{"name":"Burial","joinphrase":""}],"releases":[{"title":"Untrue"}],"isrcs":[{"id":"GBAYE0601498"}]}"#;

fn mb(m: &Mock, interval_ms: u64) -> MusicBrainz {
    MusicBrainz::new(&m.base, Some("https://chorus.example.invalid"), Duration::from_millis(interval_ms)).unwrap()
}

#[tokio::test]
async fn search_sends_a_lucene_query_and_a_contactable_user_agent() {
    let m = Mock::start(|_| ok(&format!(r#"{{"count":1,"offset":0,"recordings":[{ARCHANGEL}]}}"#))).await;
    let hits = mb(&m, 0).search("Burial", r#"Arch "angel""#).await.unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].title, "Archangel");
    let seen = m.seen();
    assert_eq!(seen[0].path, "/ws/2/recording");
    assert_eq!(seen[0].param("query").unwrap(), r#"recording:"Arch \"angel\"" AND artist:"Burial""#);
    assert_eq!(seen[0].param("fmt").as_deref(), Some("json"));
    assert_eq!(seen[0].param("limit").as_deref(), Some("10"));
    let ua = seen[0].header("user-agent").unwrap();
    assert!(ua.starts_with("chorus/") && ua.ends_with("( https://chorus.example.invalid )"), "{ua}");
}

#[tokio::test]
async fn lookups_follow_the_documented_paths_and_404_means_none() {
    let m = Mock::start(|s| match s.path.as_str() {
        "/ws/2/recording/4c6a6a3e-61c9-4f7a-8dd4-07c7f0bd2c4e" => ok(ARCHANGEL),
        "/ws/2/isrc/GBAYE0601498" => ok(&format!(r#"{{"isrc":"GBAYE0601498","recordings":[{ARCHANGEL}]}}"#)),
        _ => (StatusCode::NOT_FOUND, Vec::new(), r#"{"error":"Not Found"}"#.to_owned()),
    })
    .await;
    let c = mb(&m, 0);
    let known = Mbid::parse("4c6a6a3e-61c9-4f7a-8dd4-07c7f0bd2c4e").unwrap();
    assert_eq!(c.recording(known).await.unwrap().unwrap().artist, "Burial");
    let unknown = Mbid::parse("00000000-0000-4000-8000-000000000001").unwrap();
    assert_eq!(c.recording(unknown).await.unwrap(), None);
    assert_eq!(c.by_isrc(&Isrc::parse("GBAYE0601498").unwrap()).await.unwrap().len(), 1);
    assert_eq!(c.by_isrc(&Isrc::parse("USRC17607839").unwrap()).await.unwrap().len(), 0);
    assert_eq!(m.seen()[0].param("inc").as_deref(), Some("artist-credits+releases+isrcs"));
}

#[tokio::test]
async fn requests_are_spaced_by_the_interval() {
    let times = Arc::new(Mutex::new(Vec::new()));
    let t = times.clone();
    let m = Mock::start(move |_| {
        t.lock().unwrap().push(Instant::now());
        ok(r#"{"recordings":[]}"#)
    })
    .await;
    let c = Arc::new(mb(&m, 150));
    // Three concurrent callers still go one at a time.
    let calls: Vec<_> = (0..3)
        .map(|_| {
            let c = c.clone();
            tokio::spawn(async move { c.search("a", "b").await.unwrap() })
        })
        .collect();
    for h in calls {
        h.await.unwrap();
    }
    let times = times.lock().unwrap().clone();
    assert_eq!(times.len(), 3);
    for w in times.windows(2) {
        let gap = w[1] - w[0];
        assert!(gap >= Duration::from_millis(140), "requests only {gap:?} apart");
    }
}

#[tokio::test]
async fn a_503_is_retried_then_left_alone_for_a_while() {
    let calls = Arc::new(Mutex::new(0u32));
    let n = calls.clone();
    let m = Mock::start(move |_| {
        let mut n = n.lock().unwrap();
        *n += 1;
        if *n == 1 {
            (StatusCode::SERVICE_UNAVAILABLE, vec![("retry-after", "0".to_owned())], String::new())
        } else {
            ok(r#"{"recordings":[]}"#)
        }
    })
    .await;
    assert!(mb(&m, 0).search("a", "b").await.unwrap().is_empty(), "the second try answers");
    assert_eq!(*calls.lock().unwrap(), 2);

    let always = Mock::start(|_| (StatusCode::SERVICE_UNAVAILABLE, Vec::new(), String::new())).await;
    let e = mb(&always, 0).search("a", "b").await.unwrap_err();
    assert!(matches!(e.class, RetryClass::RateLimited { .. }), "{e:?}");
    assert_eq!(always.seen().len(), 1 + MAX_RETRIES as usize, "{e}");
}

/// 2026-12-16: MusicBrainz's clients together were over its limit for days, and giving up after three
/// refusals ended nearly every pass after a few songs.
#[tokio::test]
async fn the_limit_everybody_shares_is_waited_out_longer_than_our_own() {
    let refused = |zone: &str| {
        let headers = vec![("retry-after", "1".to_owned()), ("x-ratelimit-zone", zone.to_owned())];
        (StatusCode::SERVICE_UNAVAILABLE, headers, String::new())
    };
    let calls = Arc::new(Mutex::new(0u32));
    let n = calls.clone();
    let m = Mock::start(move |_| {
        let mut n = n.lock().unwrap();
        *n += 1;
        if *n <= MAX_RETRIES + 3 { refused("global") } else { ok(r#"{"recordings":[]}"#) }
    })
    .await;
    assert!(mb(&m, 1).search("a", "b").await.unwrap().is_empty(), "it answers in the end");

    let always = Mock::start(move |_| refused("search")).await;
    let c = mb(&always, 1);
    let before = chorus_providers::http::now();
    let RetryClass::RateLimited { until } = c.search("a", "b").await.unwrap_err().class else { panic!() };
    assert_eq!(always.seen().len(), 1 + SHARED_RETRIES as usize);
    assert!(until.0 - before.0 > 60_000, "then a real pause, not the second it asks for per request");
}

#[tokio::test]
async fn other_failures_are_classified() {
    let bad = Mock::start(|_| (StatusCode::BAD_REQUEST, Vec::new(), r#"{"error":"Invalid query"}"#.to_owned())).await;
    let e = mb(&bad, 0).search("a", "b").await.unwrap_err();
    assert_eq!(e.class, RetryClass::Permanent);
    assert!(e.message.contains("Invalid query"), "{e}");
    let garbage = Mock::start(|_| ok("<html>maintenance</html>")).await;
    assert_eq!(mb(&garbage, 0).search("a", "b").await.unwrap_err().class, RetryClass::Transient);
    let changed = Mock::start(|_| ok(r#"{"recordings":[{"id":7}]}"#)).await;
    let e = mb(&changed, 0).search("a", "b").await.unwrap_err();
    assert_eq!(e.class, RetryClass::Permanent, "asked again it is the same: {e}");
    let moved =
        Mock::start(|_| (StatusCode::MOVED_PERMANENTLY, vec![("location", "https://x".to_owned())], String::new()))
            .await;
    assert_eq!(mb(&moved, 0).search("a", "b").await.unwrap_err().class, RetryClass::Permanent);
}

/// A long `Retry-After` is not waited out inside the call: one request, a `RateLimited` answer
/// clamped to an hour, and no request at all until then.
#[tokio::test]
async fn a_long_retry_after_pauses_lookups_clamped_to_an_hour() {
    let m =
        Mock::start(|_| (StatusCode::SERVICE_UNAVAILABLE, vec![("retry-after", "86400".to_owned())], String::new()))
            .await;
    let c = mb(&m, 0);
    let before = chorus_providers::http::now();
    let t = Instant::now();
    let e = c.search("a", "b").await.unwrap_err();
    assert!(t.elapsed() < Duration::from_secs(5), "waited inside the call");
    let RetryClass::RateLimited { until } = e.class else { panic!("{e:?}") };
    let max = i64::try_from(MAX_RETRY_AFTER.as_millis()).unwrap();
    let wait = until.0 - before.0;
    assert!(wait <= max + 1_000 && wait >= max - 5_000, "clamped to an hour: {wait} ms");
    let again = c.search("a", "b").await.unwrap_err();
    assert!(matches!(again.class, RetryClass::RateLimited { .. }), "{again:?}");
    assert_eq!(m.seen().len(), 1, "no request while paused");

    // A 429 with a huge Retry-After is clamped the same way.
    let m =
        Mock::start(|_| (StatusCode::TOO_MANY_REQUESTS, vec![("retry-after", "999999999".to_owned())], String::new()))
            .await;
    let before = chorus_providers::http::now();
    let RetryClass::RateLimited { until } = mb(&m, 0).search("a", "b").await.unwrap_err().class else { panic!() };
    assert!(until.0 - before.0 <= max + 1_000);
}

#[tokio::test]
async fn an_oversized_musicbrainz_answer_is_permanent() {
    let m = Mock::start(|_| ok(&format!("\"{}\"", "x".repeat(Answer::Catalogue.limit())))).await;
    let c = MusicBrainz::new(&m.base, None, Duration::ZERO).unwrap();
    let e = c.recording(Mbid::parse("4c6a6a3e-61c9-4f7a-8dd4-07c7f0bd2c4e").unwrap()).await.unwrap_err();
    assert_eq!(e.class, RetryClass::Permanent, "{e}");
    assert!(e.message.contains("larger than 16384 KiB"), "{e}");
}

/// An id merged into another answers with a redirect to the survivor (14 of them in a night's log).
#[tokio::test]
async fn a_merged_id_leads_to_the_survivor_and_many_ids_are_one_request() {
    let old = "00000000-0000-4000-8000-000000000001";
    let m = Mock::start(move |s| {
        if s.path.ends_with(old) {
            let to = "/ws/2/recording/4c6a6a3e-61c9-4f7a-8dd4-07c7f0bd2c4e?inc=isrcs&fmt=json".to_owned();
            return (StatusCode::MOVED_PERMANENTLY, vec![("location", to)], String::new());
        }
        if s.path == "/ws/2/recording" {
            return ok(&format!(r#"{{"recordings":[{ARCHANGEL}]}}"#));
        }
        ok(ARCHANGEL)
    })
    .await;
    let c = mb(&m, 0);
    assert_eq!(c.recording(Mbid::parse(old).unwrap()).await.unwrap().unwrap().title, "Archangel");
    let ids = [Mbid::parse(old).unwrap(), Mbid::parse("4c6a6a3e-61c9-4f7a-8dd4-07c7f0bd2c4e").unwrap()];
    assert_eq!(c.recordings(&ids).await.unwrap().len(), 1);
    let last = m.seen().pop().unwrap();
    assert_eq!(last.param("query").unwrap(), format!("rid:({} OR {})", ids[0], ids[1]));
}

/// 2026-12-23: an error of the server or a lost connection ended nearly every pass that stopped early.
#[tokio::test]
async fn an_error_of_the_server_is_tried_again() {
    let calls = Arc::new(Mutex::new(0u32));
    let n = calls.clone();
    let m = Mock::start(move |_| {
        let mut n = n.lock().unwrap();
        *n += 1;
        if *n == 1 { (StatusCode::GATEWAY_TIMEOUT, Vec::new(), String::new()) } else { ok(r#"{"recordings":[]}"#) }
    })
    .await;
    assert!(mb(&m, 0).search("a", "b").await.unwrap().is_empty());
    assert_eq!(*calls.lock().unwrap(), 2);

    let down = Mock::start(|_| (StatusCode::INTERNAL_SERVER_ERROR, Vec::new(), String::new())).await;
    let e = asked_by(Who::Itself, mb(&down, 0).search("a", "b")).await.unwrap_err();
    assert_eq!(e.class, RetryClass::Transient);
    assert_eq!(down.seen().len(), 1 + FAILURES as usize);
    // Somebody waits: told sooner.
    mb(&down, 0).search("a", "b").await.unwrap_err();
    assert_eq!(down.seen().len(), 1 + FAILURES as usize + 2);
}

#[tokio::test]
async fn somebody_who_waits_goes_before_what_nobody_waits_for() {
    let m = Mock::start(|_| ok(r#"{"recordings":[]}"#)).await;
    let c = Arc::new(mb(&m, 60));
    let by_itself: Vec<_> = (0..6)
        .map(|_| {
            let c = c.clone();
            tokio::spawn(asked_by(Who::Itself, async move { c.search("later", "b").await.unwrap() }))
        })
        .collect();
    tokio::time::sleep(Duration::from_millis(20)).await;
    c.search("now", "b").await.unwrap();
    for h in by_itself {
        h.await.unwrap();
    }
    let seen = m.seen();
    let at = seen.iter().position(|s| s.param("query").unwrap().contains("now")).unwrap();
    assert!(at <= 2 && seen.len() == 7, "it was number {at} of {}", seen.len());
}

#[tokio::test]
async fn several_songs_are_one_request_unless_a_page_cannot_hold_them() {
    let songs = |n: usize| vec![("Burial".to_owned(), "Archangel".to_owned()); n];
    let m = Mock::start(|_| ok(&format!(r#"{{"count":1,"recordings":[{ARCHANGEL}]}}"#))).await;
    assert_eq!(mb(&m, 0).search_any(&songs(2)).await.unwrap().unwrap().len(), 1);
    let one = r#"(recording:"Archangel" AND artist:"Burial")"#;
    assert_eq!(m.seen()[0].param("query").unwrap(), format!("{one} OR {one}"));
    assert_eq!(mb(&m, 0).search_any(&songs(200)).await.unwrap(), None, "too long for an address");
    assert_eq!(m.seen().len(), 1);
    let many = Mock::start(|_| ok(&format!(r#"{{"count":170,"recordings":[{ARCHANGEL}]}}"#))).await;
    assert_eq!(mb(&many, 0).search_any(&songs(2)).await.unwrap(), None);
}
