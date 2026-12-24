//! The Last.fm client against a local mock server (never the real service, never real keys):
//! signed form posts, batches of 50, per-scrobble ignores, error codes, web auth and the tags.

use crate::mock;
use std::collections::BTreeMap;

use axum::http::StatusCode;
use chorus_domain::listen::ListenText;
use chorus_domain::outbox::Outcome;
use chorus_domain::retry::RetryClass;
use chorus_domain::secret::Secret;
use chorus_domain::time::UnixMs;
use chorus_providers::lastfm::{ApiAccount, LastFm, SimilarArtist, Titled, Whom, sign};
use chorus_providers::scrobble::{ScrobbleSink, SinkListen};
use mock::{Mock, Seen, ok};

const SECRET: &str = "test-shared-secret";

fn client(m: &Mock, session: bool) -> LastFm {
    let account = ApiAccount { api_key: Secret::new("test-api-key".into()), shared_secret: Secret::new(SECRET.into()) };
    let sk = session.then(|| Secret::new("test-session-key".to_owned()));
    LastFm::new(&format!("{}/2.0/", m.base), "https://auth.example.invalid/api/auth/", account, sk).unwrap()
}

fn listen(i: i64) -> SinkListen {
    let mut text = ListenText::new("Artist", &format!("Song {i}"), Some("Album")).unwrap();
    text.duration = Some(chorus_domain::time::DurationMs(215_400));
    SinkListen { at: UnixMs((1_700_000_000 + i * 300) * 1000), text }
}

/// The request's signature checks out with the shared secret.
fn signature_ok(s: &Seen) -> bool {
    let form: BTreeMap<String, String> = s.form().into_iter().filter(|(k, _)| k != "api_sig").collect();
    s.param("api_sig") == Some(sign(&form, SECRET))
}

/// A `track.scrobble` answer accepting `n` scrobbles, ignoring those whose index is in `ignore`.
fn scrobble_answer(n: usize, ignore: &[(usize, u8)]) -> String {
    let items: Vec<serde_json::Value> = (0..n)
        .map(|i| {
            let code = ignore.iter().find(|(j, _)| *j == i).map_or(0, |(_, c)| *c);
            serde_json::json!({"track": {"#text": "x", "corrected": "0"}, "ignoredMessage": {"code": code.to_string(), "#text": ""}})
        })
        .collect();
    let scrobble = if n == 1 { items[0].clone() } else { serde_json::Value::Array(items) };
    serde_json::json!({"scrobbles": {"scrobble": scrobble, "@attr": {"accepted": n - ignore.len(), "ignored": ignore.len()}}})
        .to_string()
}

#[tokio::test]
async fn scrobbles_are_signed_form_posts_in_batches_of_50() {
    let m = Mock::start(|s| {
        let n = s.form().iter().filter(|(k, _)| k.starts_with("artist[")).count();
        ok(&scrobble_answer(n, &[(1, 3)]))
    })
    .await;
    let listens: Vec<_> = (0..60).map(listen).collect();
    let out = client(&m, true).submit(&listens).await;
    assert_eq!(out.len(), 60);
    assert_eq!(out[0], Outcome::Accepted);
    assert!(matches!(&out[1], Outcome::Refused { class: RetryClass::Permanent, reason } if reason.contains("past")));
    assert!(matches!(&out[51], Outcome::Refused { class: RetryClass::Permanent, .. }), "index 1 of the second batch");
    assert_eq!(out.iter().filter(|o| **o == Outcome::Accepted).count(), 58);

    let seen = m.seen();
    assert_eq!(seen.len(), 2);
    let first = &seen[0];
    assert_eq!((first.method.as_str(), first.path.as_str()), ("POST", "/2.0/"));
    assert_eq!(first.header("content-type").as_deref(), Some("application/x-www-form-urlencoded"));
    assert!(first.query.is_empty(), "everything in the body, nothing in the URL");
    assert_eq!(first.param("method").as_deref(), Some("track.scrobble"));
    assert_eq!(first.param("sk").as_deref(), Some("test-session-key"));
    assert_eq!(first.param("format").as_deref(), Some("json"));
    assert_eq!(first.param("artist[49]").as_deref(), Some("Artist"));
    assert_eq!(first.param("track[0]").as_deref(), Some("Song 0"));
    assert_eq!(first.param("timestamp[1]").as_deref(), Some("1700000300"));
    assert_eq!(first.param("duration[0]").as_deref(), Some("215"));
    assert_eq!(first.param("album[0]").as_deref(), Some("Album"));
    assert!(first.param("artist[50]").is_none());
    assert!(signature_ok(first), "api_sig matches the documented recipe");
    assert_eq!(seen[1].form().iter().filter(|(k, _)| k.starts_with("artist[")).count(), 10);
    assert!(first.header("user-agent").unwrap().starts_with("chorus/"));
}

#[tokio::test]
async fn error_codes_and_statuses_are_classified() {
    for (status, body, want) in [
        (StatusCode::FORBIDDEN, r#"{"error":9,"message":"Invalid session key - Please re-authenticate"}"#, "auth"),
        (StatusCode::OK, r#"{"error":11,"message":"Service Offline"}"#, "transient"),
        (StatusCode::SERVICE_UNAVAILABLE, r#"{"error":16,"message":"temporarily unavailable"}"#, "transient"),
        (StatusCode::TOO_MANY_REQUESTS, r#"{"error":29,"message":"Rate limit exceeded"}"#, "rate"),
        (StatusCode::BAD_REQUEST, r#"{"error":6,"message":"Invalid parameters"}"#, "permanent"),
        (StatusCode::BAD_GATEWAY, "<html>bad gateway</html>", "transient"),
        // The application's fault, or a block page: nobody's session is to blame.
        (StatusCode::FORBIDDEN, r#"{"error":10,"message":"Invalid API key"}"#, "transient"),
        (StatusCode::FORBIDDEN, r#"{"error":26,"message":"Suspended API key"}"#, "transient"),
        (StatusCode::FORBIDDEN, "<html>access denied</html>", "transient"),
    ] {
        let m = Mock::start(move |_| (status, Vec::new(), body.to_owned())).await;
        let out = client(&m, true).submit(&[listen(0), listen(1)]).await;
        for o in &out {
            let Outcome::Refused { class, reason } = o else { panic!("{body}: accepted") };
            let ok = match want {
                "auth" => *class == RetryClass::Auth,
                "transient" => *class == RetryClass::Transient,
                "rate" => matches!(class, RetryClass::RateLimited { .. }),
                _ => *class == RetryClass::Permanent,
            };
            assert!(ok, "{status} {body}: {class:?} {reason}");
            assert!(!reason.contains("test-session-key") && !reason.contains("test-api-key"), "{reason}");
        }
    }
}

#[tokio::test]
async fn daily_limit_waits_for_midnight_and_one_scrobble_is_an_object() {
    let m = Mock::start(|_| ok(&scrobble_answer(1, &[(0, 5)]))).await;
    let out = client(&m, true).submit(&[listen(0)]).await;
    let Outcome::Refused { class: RetryClass::RateLimited { until }, .. } = &out[0] else { panic!("{out:?}") };
    assert_eq!(until.0 % 86_400_000, 0, "a UTC midnight");
    assert!(until.0 > chorus_providers::http::now().0);
}

#[tokio::test]
async fn now_playing_and_love_and_no_session() {
    let m = Mock::start(|_| ok(r#"{"nowplaying": {}}"#)).await;
    let c = client(&m, true);
    let text = listen(0).text;
    c.now_playing(&text).await.unwrap();
    c.set_love(&text, true).await.unwrap();
    c.set_love(&text, false).await.unwrap();
    let methods: Vec<_> = m.seen().iter().map(|s| s.param("method").unwrap()).collect();
    assert_eq!(methods, ["track.updateNowPlaying", "track.love", "track.unlove"]);
    assert!(m.seen().iter().all(signature_ok));
    assert_eq!(m.seen()[0].param("artist").as_deref(), Some("Artist"), "no array notation outside batches");

    let m = Mock::start(|_| ok("{}")).await;
    let e = client(&m, false).now_playing(&text).await.unwrap_err();
    assert_eq!(e.class, RetryClass::Auth);
    assert!(m.seen().is_empty(), "nothing sent without a session");
}

#[tokio::test]
async fn what_last_fm_has_against_the_application_is_kept_apart() {
    let m = Mock::start(|s| match s.param("method").as_deref() {
        Some("track.love") => ok(r#"{"error":33,"message":"Pro Required"}"#),
        Some("track.updateNowPlaying") => ok(r#"{"nowplaying":{}}"#),
        _ => ok(r#"{"error":13,"message":"Invalid method signature supplied"}"#),
    })
    .await;
    let c = client(&m, true);
    let text = listen(0).text;
    assert_eq!(c.set_love(&text, true).await.unwrap_err().class, RetryClass::Permanent);
    assert!(c.standing().needs_pro().is_some() && c.standing().refusal().is_none());
    c.submit(&[listen(0)]).await;
    let refusal = c.standing().refusal().unwrap();
    assert!(refusal.reason.contains("error 13"), "{refusal:?}");
    // The connect flow and a new API account's check are told the truth: refused.
    assert_eq!(c.get_token().await.unwrap_err().class, RetryClass::Auth);
    // A write that goes through ends it.
    c.now_playing(&text).await.unwrap();
    assert!(c.standing().refusal().is_none());
    assert!(c.standing().needs_pro().is_some(), "now playing needs no Pro: it says nothing about loves");
}

#[tokio::test]
async fn web_auth_gets_a_session_key() {
    let m = Mock::start(|s| match s.param("method").as_deref() {
        Some("auth.getToken") => ok(r#"{"token":"test-request-token"}"#),
        Some("auth.getSession") => {
            ok(r#"{"session":{"name":"synthetic-user","key":"new-session-key","subscriber":0}}"#)
        }
        _ => ok("{}"),
    })
    .await;
    let c = client(&m, false);
    let token = c.get_token().await.unwrap();
    let url = c.auth_url(&token);
    assert_eq!(url, "https://auth.example.invalid/api/auth/?api_key=test-api-key&token=test-request-token");
    let session = c.poll_session(&token).await.unwrap().expect("approved");
    assert_eq!((session.name.as_str(), session.key.expose().as_str()), ("synthetic-user", "new-session-key"));
    let seen = m.seen();
    assert!(seen.iter().all(|s| s.method == "GET" && signature_ok(s)), "auth calls are signed GETs");
    assert_eq!(seen[1].param("token").as_deref(), Some("test-request-token"));
}

#[tokio::test]
async fn polling_waits_for_approval_and_stops_on_other_errors() {
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let n = calls.clone();
    let m = Mock::start(move |_| {
        // Not approved twice, then approved.
        if n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 2 {
            ok(r#"{"error":14,"message":"This token has not been authorized"}"#)
        } else {
            ok(r#"{"session":{"name":"synthetic-user","key":"new-session-key","subscriber":0}}"#)
        }
    })
    .await;
    let c = client(&m, false);
    let token = chorus_domain::secret::Secret::new("test-request-token".to_owned());
    assert!(c.poll_session(&token).await.unwrap().is_none());
    assert!(c.poll_session(&token).await.unwrap().is_none());
    assert_eq!(c.poll_session(&token).await.unwrap().unwrap().name, "synthetic-user");

    let expired = Mock::start(|_| ok(r#"{"error":15,"message":"This token has expired"}"#)).await;
    let e = client(&expired, false).poll_session(&token).await.unwrap_err();
    assert_eq!(e.class, chorus_domain::retry::RetryClass::Auth);
    assert!(e.message.contains("error 15"));
}

#[tokio::test]
async fn top_tags_are_unsigned_reads_with_how_much_each_is_used() {
    let m = Mock::start(|s| match s.param("method").as_deref() {
        Some("artist.getTopTags") => ok(r#"{"toptags":{"tag":[{"count":100,"name":"electronic","url":"x"},
            {"count":"87","name":" dubstep "},{"count":0,"name":"nobody uses it"},{"name":"no count"}],"@attr":{"artist":"Burial"}}}"#),
        Some("album.getTopTags") => ok(r#"{"toptags":{"tag":{"count":100,"name":"2-step"},"@attr":{"artist":"Burial"}}}"#),
        _ => ok(r#"{"toptags":{"tag":[],"@attr":{"artist":"Burial"}}}"#),
    })
    .await;
    let c = client(&m, false);
    let tags = |of: &[(&str, u32)]| of.iter().map(|(t, n)| ((*t).to_owned(), *n)).collect::<Vec<_>>();
    assert_eq!(c.top_tags("Burial", None).await.unwrap(), tags(&[("electronic", 100), ("dubstep", 87)]));
    assert_eq!(c.top_tags("Burial", Some(Titled::Album("Untrue"))).await.unwrap(), tags(&[("2-step", 100)]));
    assert_eq!(c.top_tags("Burial", Some(Titled::Track("Archangel"))).await.unwrap(), []);
    let seen = m.seen();
    assert!(seen.iter().all(|s| s.method == "GET" && s.param("api_sig").is_none() && s.param("sk").is_none()));
    assert_eq!(
        (seen[1].param("artist").as_deref(), seen[1].param("album").as_deref()),
        (Some("Burial"), Some("Untrue"))
    );
    assert_eq!(seen[2].param("track").as_deref(), Some("Archangel"));
}

#[tokio::test]
async fn unknown_music_has_no_tags_and_a_key_without_pro_is_refused() {
    let m = Mock::start(|s| match s.param("artist").as_deref() {
        Some("Nobody") => ok(r#"{"error":6,"message":"The artist you supplied could not be found"}"#),
        _ => ok(r#"{"error":33,"message":"Pro Required"}"#),
    })
    .await;
    let c = client(&m, false);
    assert_eq!(c.top_tags("Nobody", None).await.unwrap(), []);
    let e = c.top_tags("Burial", None).await.unwrap_err();
    assert_eq!(e.class, RetryClass::Auth);
    assert!(e.message.contains("error 33") && !e.message.contains("test-api-key"), "{}", e.message);
}

#[tokio::test]
async fn similar_artists_are_asked_by_id_or_name_and_read_with_what_they_have() {
    let m = Mock::start(|s| match (s.param("mbid").as_deref(), s.param("artist").as_deref()) {
        (Some("an-id"), None) => ok(r#"{"similarartists":{"artist":[{"name":"Kode9","mbid":"k","match":"1"},
            {"name":" Actress ","mbid":"","match":0.25},{"name":"Far","match":"0"},{"mbid":"x","match":"1"}],"@attr":{"artist":"Burial"}}}"#),
        (None, Some("Burial")) => ok(r#"{"similarartists":{"artist":{"name":"Kode9","match":"0.5"}}}"#),
        (Some("no-pro"), _) => ok(r#"{"error":33,"message":"Pro Required"}"#),
        _ => ok(r#"{"error":6,"message":"The artist you supplied could not be found"}"#),
    })
    .await;
    let c = client(&m, false);
    let near = |name: &str, mbid: Option<&str>, near| SimilarArtist {
        name: name.to_owned(),
        mbid: mbid.map(str::to_owned),
        near,
    };
    let by_id = c.similar(Whom::Id("an-id")).await.unwrap();
    assert_eq!(by_id, [near("Kode9", Some("k"), 1.0), near("Actress", None, 0.25)]);
    assert_eq!(c.similar(Whom::Name("Burial")).await.unwrap(), [near("Kode9", None, 0.5)], "one alone is no list");
    assert_eq!(c.similar(Whom::Id("another")).await.unwrap(), []);
    assert_eq!(c.similar(Whom::Id("no-pro")).await.unwrap_err().class, RetryClass::Auth);
    assert!(m.seen().iter().all(|s| s.method == "GET" && s.param("api_sig").is_none() && s.param("sk").is_none()));
}
