//! A login gate's header reaches the server on every kind of request: the API client, the login
//! client and the audio engine's streams (each builds its own HTTP client).

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;

use chorus_client_core::api::Api;
use chorus_client_core::audio::{Source, StreamUrl, source};
use chorus_client_core::gate::Gate;
use chorus_client_core::login::Server;

/// A server that answers every request 401 and hands back each request's header lines.
fn listen() -> (String, std::sync::mpsc::Receiver<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let lines: Vec<String> = BufReader::new(&stream)
                .lines()
                .map_while(Result::ok)
                .take_while(|l| !l.is_empty())
                .map(|l| l.to_ascii_lowercase())
                .collect();
            let _ = stream.write_all(b"HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
            if tx.send(lines).is_err() {
                return;
            }
        }
    });
    (url, rx)
}

fn carries_gate(lines: &[String]) -> bool {
    lines.iter().any(|l| l == "x-latchkey-token: lk_test")
}

#[tokio::test]
async fn the_gate_header_goes_with_every_kind_of_request() {
    let (url, seen) = listen();
    let gate = || Some(Gate::parse("X-Latchkey-Token: lk_test").unwrap());

    let api = Api::gated(&url, "chk_x".into(), gate()).unwrap();
    assert!(api.fetch_signed("cover/1").await.is_err());
    assert!(carries_gate(&seen.recv().unwrap()), "the API client");

    assert!(Server::gated(&url, gate()).unwrap().methods().await.is_err());
    assert!(carries_gate(&seen.recv().unwrap()), "the login client");

    let stream = Source::Url(StreamUrl { gate: gate(), ..format!("{url}stream/1").into() });
    tokio::task::spawn_blocking(move || assert!(source::open(&stream, Arc::new(|| source::Wait::Quietly)).is_err()))
        .await
        .unwrap();
    assert!(carries_gate(&seen.recv().unwrap()), "the audio engine");

    // Without a gate, nothing extra is sent.
    let plain = Api::new(&url, "chk_x".into()).unwrap();
    assert!(plain.fetch_signed("cover/1").await.is_err());
    assert!(!seen.recv().unwrap().iter().any(|l| l.starts_with("x-latchkey-token")));
}

#[tokio::test]
async fn a_raw_request_keeps_its_query_and_never_leaves_the_server() {
    let (url, seen) = listen();
    let api = Api::gated(&url, "chk_x".into(), None).unwrap();
    let answer = api.raw(reqwest::Method::GET, "/api/search?q=a%20b", None, Vec::new()).await.unwrap();
    assert_eq!(answer.status, reqwest::StatusCode::UNAUTHORIZED, "any status is an answer");
    let lines = seen.recv().unwrap();
    assert!(lines[0].starts_with("get /api/search?q=a%20b "), "{lines:?}");
    assert!(lines.iter().any(|l| l == "authorization: bearer chk_x"));

    for elsewhere in ["https://example.com/api/me", "//example.com/api/me"] {
        let refused = api.raw(reqwest::Method::GET, elsewhere, None, Vec::new()).await;
        if elsewhere.starts_with("//") {
            // Leading slashes are dropped: a path on this server, never another host.
            assert!(refused.is_ok());
            assert!(seen.recv().unwrap()[0].starts_with("get /example.com/api/me "));
        } else {
            assert!(matches!(refused, Err(chorus_client_core::api::Failure::BadUrl(_))), "{elsewhere}");
        }
    }
    assert!(seen.try_recv().is_err(), "nothing else was sent");
}
