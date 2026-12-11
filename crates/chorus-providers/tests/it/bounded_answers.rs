//! Answers are read bounded (`http::read_body`, docs/design/SINKS-IMPORTS.md §Bounded answers):
//! an oversized success body is an error of its call kind's class, an oversized error body is cut
//! and classified by its status. Every oversized body is generated here, against local servers.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::mock;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::http::StatusCode;
use chorus_domain::id::Mbid;
use chorus_domain::listen::ListenText;
use chorus_domain::outbox::Outcome;
use chorus_domain::retry::RetryClass;
use chorus_domain::secret::Secret;
use chorus_domain::time::UnixMs;
use chorus_providers::http::Answer;
use chorus_providers::lastfm::{ApiAccount, LastFm};
use chorus_providers::listenbrainz::ListenBrainz;
use chorus_providers::musicbrainz::MusicBrainz;
use chorus_providers::scrobble::SinkListen;
use mock::{Mock, ok};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// A JSON string body of `n` bytes (valid JSON, so only the size can refuse it).
fn huge(n: usize) -> String {
    format!("\"{}\"", "x".repeat(n.saturating_sub(2)))
}

fn listen() -> SinkListen {
    SinkListen { at: UnixMs(1_700_000_000_000), text: ListenText::new("Artist", "Song", Some("Album")).unwrap() }
}

fn lb(base: &str) -> ListenBrainz {
    ListenBrainz::new(base, Secret::new("test-token".into())).unwrap()
}

fn lastfm(m: &Mock) -> LastFm {
    let account = ApiAccount { api_key: Secret::new("k".into()), shared_secret: Secret::new("s".into()) };
    LastFm::new(&format!("{}/2.0/", m.base), "https://auth.example.invalid/", account, Some(Secret::new("sk".into())))
        .unwrap()
}

#[tokio::test]
async fn an_oversized_write_acknowledgement_is_transient() {
    let m = Mock::start(|_| ok(&huge(Answer::Ack.limit() + 1))).await;
    let out = lb(&m.base).submit_listens(&[listen()]).await;
    assert!(
        matches!(&out[0], Outcome::Refused { class: RetryClass::Transient, reason } if reason.contains("larger than")),
        "{out:?}"
    );
    let out = lastfm(&m).scrobble(&[listen()]).await;
    assert!(matches!(&out[0], Outcome::Refused { class: RetryClass::Transient, .. }), "{out:?}");
}

#[tokio::test]
async fn an_answer_at_the_limit_is_read() {
    let m = Mock::start(|_| ok(&format!("{{\"status\":\"ok\",\"pad\":{}}}", huge(Answer::Ack.limit() - 30)))).await;
    assert_eq!(lb(&m.base).submit_listens(&[listen()]).await, vec![Outcome::Accepted]);
}

#[tokio::test]
async fn an_oversized_page_is_permanent() {
    let m = Mock::start(|_| ok(&huge(Answer::Page.limit() + 1))).await;
    let e = lb(&m.base).find_msid("u", UnixMs(1_700_000_000_000), "A", "T").await.unwrap_err();
    assert_eq!(e.class, RetryClass::Permanent, "{e}");
    let e = lastfm(&m).recent_tracks_page("u", 1, None, None).await.unwrap_err();
    assert_eq!(e.class, RetryClass::Permanent, "{e}");
}

#[tokio::test]
async fn an_oversized_musicbrainz_answer_is_permanent() {
    let m = Mock::start(|_| ok(&huge(Answer::Catalogue.limit() + 1))).await;
    let c = MusicBrainz::new(&m.base, None, Duration::ZERO).unwrap();
    let e = c.recording(Mbid::parse("4c6a6a3e-61c9-4f7a-8dd4-07c7f0bd2c4e").unwrap()).await.unwrap_err();
    assert_eq!(e.class, RetryClass::Permanent, "{e}");
    assert!(e.message.contains("larger than 16384 KiB"), "{e}");
}

#[tokio::test]
async fn a_huge_error_page_is_cut_and_classified_by_its_status() {
    let m = Mock::start(|_| (StatusCode::BAD_GATEWAY, Vec::new(), huge(64 << 20))).await;
    let out = lb(&m.base).submit_listens(&[listen()]).await;
    assert!(matches!(&out[0], Outcome::Refused { class: RetryClass::Transient, .. }), "{out:?}");
    let m = Mock::start(|_| (StatusCode::UNAUTHORIZED, Vec::new(), huge(64 << 20))).await;
    let out = lb(&m.base).submit_listens(&[listen()]).await;
    assert!(matches!(&out[0], Outcome::Refused { class: RetryClass::Auth, .. }), "{out:?}");
}

/// A server that sends no `Content-Length` and streams up to 64 MiB until the client hangs up;
/// the client must stop at its limit, so far fewer bytes leave the server.
#[tokio::test]
async fn a_body_without_a_length_is_cut_while_streaming() {
    const TOTAL: usize = 64 << 20;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let sent = Arc::new(AtomicUsize::new(0));
    let counter = sent.clone();
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut req = Vec::new();
        let mut b = [0u8; 4096];
        while !req.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = sock.read(&mut b).await.unwrap();
            req.extend_from_slice(&b[..n]);
        }
        let head = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n";
        sock.write_all(head.as_bytes()).await.unwrap();
        let chunk = vec![b' '; 1 << 20];
        while counter.load(Ordering::Relaxed) < TOTAL {
            if sock.write_all(&chunk).await.is_err() {
                break;
            }
            counter.fetch_add(chunk.len(), Ordering::Relaxed);
        }
    });
    let e = lb(&base).validate_token().await.unwrap_err();
    assert_eq!(e.class, RetryClass::Permanent, "{e}");
    // Give the server a moment to notice the hang-up; socket buffers absorb a few MiB at most.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let n = sent.load(Ordering::Relaxed);
    assert!(n < TOTAL / 2, "the client kept reading: {n} bytes sent");
}
