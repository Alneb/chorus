//! The ListenBrainz sink against a local mock server (never the real service, never a real
//! token): request shapes, batching and bisecting, and how every failure is classified.

use crate::mock;
use axum::http::StatusCode;
use chorus_domain::listen::ListenText;
use chorus_domain::outbox::Outcome;
use chorus_domain::retry::RetryClass;
use chorus_domain::secret::Secret;
use chorus_domain::time::UnixMs;
use chorus_providers::listenbrainz::{Feedback, FeedbackTarget, ListenBrainz, TokenStatus};
use chorus_providers::scrobble::{ScrobbleSink, SinkListen};
use mock::{Mock, ok};

const TOKEN: &str = "test-token-not-real";

fn lb(m: &Mock) -> ListenBrainz {
    ListenBrainz::new(&m.base, Secret::new(TOKEN.to_owned())).unwrap()
}

fn listen(i: i64, title: &str) -> SinkListen {
    SinkListen { at: UnixMs((1_700_000_000 + i * 300) * 1000), text: ListenText::new("Artist", title, None).unwrap() }
}

fn refused_class(o: &Outcome) -> RetryClass {
    match o {
        Outcome::Refused { class, .. } => *class,
        Outcome::Accepted => panic!("accepted"),
    }
}

#[tokio::test]
async fn one_listen_is_single_and_several_are_an_import() {
    let m = Mock::start(|_| ok(r#"{"status":"ok"}"#)).await;
    let c = lb(&m);
    assert_eq!(c.submit(&[listen(0, "One")]).await, [Outcome::Accepted]);
    let three: Vec<_> = (1..=3).map(|i| listen(i, "Many")).collect();
    assert_eq!(c.submit(&three).await, vec![Outcome::Accepted; 3]);
    let seen = m.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].path, "/1/submit-listens");
    assert_eq!(seen[0].header("authorization").as_deref(), Some("Token test-token-not-real"));
    let ua = seen[0].header("user-agent").unwrap();
    assert!(ua.starts_with("chorus/") && ua.ends_with("( https://github.com/Alneb/chorus )"), "{ua}");
    let body = seen[0].json();
    assert_eq!(body["listen_type"], "single");
    assert_eq!(body["payload"][0]["listened_at"], 1_700_000_000);
    assert_eq!(body["payload"][0]["track_metadata"]["track_name"], "One");
    assert_eq!(seen[1].json()["listen_type"], "import");
    assert_eq!(seen[1].json()["payload"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn a_bad_listen_in_a_batch_is_isolated_by_halving() {
    let m = Mock::start(|s| {
        if s.body.contains("BAD") {
            (StatusCode::BAD_REQUEST, Vec::new(), r#"{"code":400,"error":"bad listen"}"#.to_owned())
        } else {
            ok(r#"{"status":"ok"}"#)
        }
    })
    .await;
    let listens: Vec<_> = (0..8).map(|i| listen(i, if i == 5 { "BAD" } else { "good" })).collect();
    let out = lb(&m).submit(&listens).await;
    for (i, o) in out.iter().enumerate() {
        if i == 5 {
            assert_eq!(refused_class(o), RetryClass::Permanent);
            assert!(matches!(o, Outcome::Refused { reason, .. } if reason.contains("bad listen")), "{o:?}");
        } else {
            assert_eq!(*o, Outcome::Accepted, "listen {i}");
        }
    }
    // 8 → 4+4 → (2+2) → (1+1): at most 2·log2(8)+1 requests.
    let n = m.seen().len();
    assert!((4..=7).contains(&n), "{n} requests");
    // Each good listen was accepted exactly once.
    let accepted: usize = m
        .seen()
        .iter()
        .filter(|s| !s.body.contains("BAD"))
        .map(|s| s.json()["payload"].as_array().unwrap().len())
        .sum();
    assert_eq!(accepted, 7);
}

#[tokio::test]
async fn failures_are_classified() {
    for (status, want) in [
        (StatusCode::UNAUTHORIZED, RetryClass::Auth),
        (StatusCode::SERVICE_UNAVAILABLE, RetryClass::Transient),
        (StatusCode::BAD_REQUEST, RetryClass::Permanent),
    ] {
        let m = Mock::start(move |_| (status, Vec::new(), r#"{"code":0,"error":"x"}"#.to_owned())).await;
        let out = lb(&m).submit(&[listen(0, "a"), listen(1, "b")]).await;
        let want_n = if want == RetryClass::Permanent { 3 } else { 1 };
        assert_eq!(m.seen().len(), want_n, "{status}: a permanent batch failure is bisected, others aren't");
        assert!(out.iter().all(|o| refused_class(o) == want), "{status}: {out:?}");
    }
    // Too old for LB: refused without a request.
    let m = Mock::start(|_| ok("{}")).await;
    let old = SinkListen { at: UnixMs(1_000_000), text: ListenText::new("A", "T", None).unwrap() };
    assert_eq!(refused_class(&lb(&m).submit(&[old]).await[0]), RetryClass::Permanent);
    assert!(m.seen().is_empty());
}

/// 2026-12-13: api.listenbrainz.org answered a client it blocks with 200 and a browser check.
/// Counting that as delivered would lose the listen.
#[tokio::test]
async fn a_web_page_with_status_200_is_not_an_acknowledgement() {
    for body in ["<!doctype html><title>Verifying your browser</title>", "", "[]", r#"{"status":"queued?"}"#] {
        let m = Mock::start(move |_| ok(body)).await;
        let c = lb(&m);
        let out = c.submit(&[listen(0, "a"), listen(1, "b")]).await;
        assert!(out.iter().all(|o| refused_class(o) == RetryClass::Transient), "{body}: {out:?}");
        assert_eq!(m.seen().len(), 1, "not bisected: the listens are fine");
        let mut loved = listen(0, "Loved").text;
        loved.recording_mbid = Some(chorus_domain::id::Mbid::parse("8f3471b5-7e6a-48da-86a9-c1c07a0f47ae").unwrap());
        assert_eq!(c.set_love(&loved, true).await.unwrap_err().class, RetryClass::Transient, "{body}");
        assert_eq!(c.delete_listen(UnixMs(0), "msid").await.unwrap_err().class, RetryClass::Transient, "{body}");
    }
    let m = Mock::start(|_| ok("<html>")).await;
    let e = lb(&m).validate_token().await.unwrap_err();
    assert!(
        e.class == RetryClass::Transient && e.message.contains("blocked or down") && e.message.contains("'<html>'"),
        "{e}"
    );
}

#[tokio::test]
async fn rate_limits_are_respected_without_sending() {
    // A 429 with Reset-In: the listen waits until then, and the next call isn't even sent.
    let m = Mock::start(|_| (StatusCode::TOO_MANY_REQUESTS, vec![("x-ratelimit-reset-in", "30".into())], "{}".into()))
        .await;
    let c = lb(&m);
    let before = chorus_providers::http::now();
    let out = c.submit(&[listen(0, "a")]).await;
    let RetryClass::RateLimited { until } = refused_class(&out[0]) else { panic!("{out:?}") };
    assert!(until.0 >= before.0 + 29_000 && until.0 <= before.0 + 32_000, "{until:?}");
    assert!(
        matches!(c.playing_now(&listen(0, "b").text).await, Err(e) if matches!(e.class, RetryClass::RateLimited { .. }))
    );
    assert_eq!(m.seen().len(), 1, "the second call was refused locally");

    // A success that used up the window also closes it.
    let m = Mock::start(|_| {
        (StatusCode::OK, vec![("x-ratelimit-remaining", "0".into()), ("x-ratelimit-reset-in", "5".into())], "{}".into())
    })
    .await;
    let c = lb(&m);
    assert_eq!(c.submit(&[listen(0, "a")]).await, [Outcome::Accepted]);
    assert!(matches!(refused_class(&c.submit(&[listen(1, "b")]).await[0]), RetryClass::RateLimited { .. }));
    assert_eq!(m.seen().len(), 1);
}

#[tokio::test]
async fn redirects_are_not_followed() {
    let m = Mock::start(|_| {
        (StatusCode::TEMPORARY_REDIRECT, vec![("location", "http://127.0.0.1:9/x".into())], String::new())
    })
    .await;
    let out = lb(&m).submit(&[listen(0, "a")]).await;
    assert_eq!(refused_class(&out[0]), RetryClass::Permanent);
    assert!(matches!(&out[0], Outcome::Refused { reason, .. } if reason.contains("base URL")));
    assert_eq!(m.seen().len(), 1);
}

#[tokio::test]
async fn now_playing_feedback_delete_and_token_checks() {
    let m = Mock::start(|s| match s.path.as_str() {
        "/1/validate-token" => ok(r#"{"code":200,"message":"Token valid.","valid":true,"user_name":"synthetic"}"#),
        _ => ok(r#"{"status":"ok"}"#),
    })
    .await;
    let c = lb(&m);
    c.playing_now(&listen(0, "Now").text).await.unwrap();
    let mut loved = listen(0, "Loved").text;
    assert_eq!(c.set_love(&loved, true).await.unwrap_err().class, RetryClass::Permanent, "no MBID");
    loved.recording_mbid = Some(chorus_domain::id::Mbid::parse("8f3471b5-7e6a-48da-86a9-c1c07a0f47ae").unwrap());
    c.set_love(&loved, true).await.unwrap();
    c.feedback(&FeedbackTarget::Msid("msid-1".into()), Feedback::Hate).await.unwrap();
    c.delete_listen(UnixMs(1_700_000_000_000), "msid-1").await.unwrap();
    assert_eq!(c.validate_token().await.unwrap(), TokenStatus::Valid { user_name: "synthetic".into() });

    let seen = m.seen();
    let now = seen[0].json();
    assert_eq!(now["listen_type"], "playing_now");
    assert!(now["payload"][0].get("listened_at").is_none(), "playing_now has no timestamp");
    assert_eq!(seen[1].path, "/1/feedback/recording-feedback");
    assert_eq!(seen[1].json()["recording_mbid"], "8f3471b5-7e6a-48da-86a9-c1c07a0f47ae");
    assert_eq!(seen[1].json()["score"], 1);
    assert_eq!(
        (seen[2].json()["recording_msid"].as_str(), seen[2].json()["score"].as_i64()),
        (Some("msid-1"), Some(-1))
    );
    assert_eq!(seen[3].path, "/1/delete-listen");
    assert_eq!(seen[3].json()["listened_at"], 1_700_000_000);
    assert_eq!(seen[4].method, "GET");
    assert_eq!(seen[4].header("authorization").as_deref(), Some("Token test-token-not-real"));

    let invalid = Mock::start(|_| ok(r#"{"code":200,"message":"Token invalid.","valid":false}"#)).await;
    assert_eq!(lb(&invalid).validate_token().await.unwrap(), TokenStatus::Invalid);
}

#[tokio::test]
async fn a_listen_to_delete_is_found_by_time_and_text() {
    let m = Mock::start(|s| {
        assert_eq!(s.path, "/1/user/synthetic%20user/listens");
        ok(r#"{"payload":{"count":3,"user_id":"synthetic user","listens":[
            {"listened_at":1700000000,"recording_msid":"msid-other","track_metadata":{"artist_name":"Artist","track_name":"Other"}},
            {"listened_at":1700000000,"recording_msid":"msid-right","track_metadata":{"artist_name":"ARTIST","track_name":"Song!"}},
            {"listened_at":1699999000,"recording_msid":"msid-old","track_metadata":{"artist_name":"Artist","track_name":"Song"}}]}}"#)
    })
    .await;
    let c = lb(&m);
    let at = UnixMs(1_700_000_000_500);
    assert_eq!(c.find_msid("synthetic user", at, "Artist", "Song").await.unwrap().as_deref(), Some("msid-right"));
    assert_eq!(c.find_msid("synthetic user", at, "Artist", "Missing").await.unwrap(), None);
    let seen = m.seen();
    assert_eq!(seen[0].param("max_ts").as_deref(), Some("1700000001"), "exclusive bound just after the listen");
    assert_eq!(seen[0].header("authorization").as_deref(), Some("Token test-token-not-real"));
}
