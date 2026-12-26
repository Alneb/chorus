//! Whether the server can be reached (`line.rs`), against a server that can be told how to behave: silence, a
//! proxy's 502, a login page, a connection that died without a word.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use chorus_client_core::api::{Admission, Api, Failure};
use chorus_client_core::gate::Gate;
use chorus_client_core::line::{Reach, Why};
use chorus_client_core::player::{ServerSource, TrackSource};
use chorus_domain::id::TrackUid;
use reqwest::Method;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const FINE: u8 = 0;
const SILENT: u8 = 1;
const PROXY: u8 = 2;
const GATE: u8 = 3;
/// Traefik, while the container behind it restarts.
const NO_ROUTE: u8 = 4;

#[derive(Default)]
struct Front {
    mode: AtomicU8,
    asked: AtomicU32,
    /// The first connection goes silent after its first answer, as when a phone changes networks.
    first_dies: AtomicBool,
}

impl Front {
    fn be(&self, mode: u8) {
        self.mode.store(mode, Ordering::SeqCst);
    }
}

async fn server() -> (Api, Arc<Front>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api = Api::new(&format!("http://{}", listener.local_addr().unwrap()), "chk_x".into()).unwrap();
    let front = Arc::new(Front::default());
    let it = front.clone();
    tokio::spawn(async move {
        let mut number = 0;
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let front = it.clone();
            number += 1;
            let first = number == 1;
            tokio::spawn(async move {
                let mut buffer = [0; 4096];
                let mut answers = 0;
                while let Ok(n @ 1..) = socket.read(&mut buffer).await {
                    let dead = first && answers > 0 && front.first_dies.load(Ordering::SeqCst);
                    if dead || front.mode.load(Ordering::SeqCst) == SILENT {
                        std::future::pending::<()>().await;
                    }
                    front.asked.fetch_add(1, Ordering::SeqCst);
                    answers += 1;
                    if buffer[..n].starts_with(b"GET /api/late") {
                        tokio::time::sleep(Duration::from_secs(5)).await;
                    }
                    let passed = String::from_utf8_lossy(&buffer[..n]).contains("cookie: gate=ok");
                    let (status, kind, body) = match front.mode.load(Ordering::SeqCst) {
                        PROXY => ("502 Bad Gateway", "text/html", "<html>502"),
                        NO_ROUTE => ("404 Not Found", "text/plain; charset=utf-8", "404 page not found\n"),
                        GATE if !passed => ("200 OK", "text/html", "<html>Sign in"),
                        _ => ("200 OK", "application/json", "{}"),
                    };
                    let head =
                        format!("HTTP/1.1 {status}\r\ncontent-type: {kind}\r\ncontent-length: {}\r\n\r\n", body.len());
                    socket.write_all(format!("{head}{body}").as_bytes()).await.unwrap();
                }
            });
        }
    });
    (api, front)
}

async fn becomes(api: &Api, wanted: Reach) {
    let mut reach = api.line().reach();
    let arrived = tokio::time::timeout(Duration::from_secs(12), reach.wait_for(|r| *r == wanted)).await.is_ok();
    assert!(arrived, "waited for {wanted:?}, it is {:?}", *api.line().reach().borrow());
}

async fn read(api: &Api) -> Result<u16, Failure> {
    api.raw(Method::GET, "/api/library/albums", None, Vec::new()).await.map(|a| a.status.as_u16())
}

#[tokio::test]
async fn a_server_that_is_gone_is_away_and_comes_back_by_itself() {
    let (api, front) = server().await;
    let _watch = api.watch().unwrap();
    becomes(&api, Reach::Here).await;

    front.be(PROXY);
    assert_eq!(read(&api).await.unwrap(), 502, "the first one finds out");
    becomes(&api, Reach::Away(Why::NoAnswer)).await;
    let before = front.asked.load(Ordering::SeqCst);
    let at = Instant::now();
    for _ in 0..20 {
        assert!(matches!(read(&api).await, Err(Failure::Away(Why::NoAnswer))));
    }
    assert!(at.elapsed() < Duration::from_millis(500), "not asked, so not waited for");
    assert!(front.asked.load(Ordering::SeqCst) <= before + 1);

    front.be(FINE);
    becomes(&api, Reach::Here).await;
    assert_eq!(read(&api).await.unwrap(), 200);

    front.be(GATE);
    assert!(matches!(read(&api).await, Err(Failure::Away(Why::LoginPage))), "a login page is not an answer");
    becomes(&api, Reach::Away(Why::LoginPage)).await;
}

/// chorus was restarted behind its proxy as a song was asked for: that song isn't at fault, so it is waited for.
#[tokio::test]
async fn a_song_refused_by_the_proxy_alone_waits_for_the_server() {
    for proxy in [PROXY, NO_ROUTE] {
        let (api, front) = server().await;
        let _watch = api.watch().unwrap();
        becomes(&api, Reach::Here).await;
        let source = ServerSource::new(api.clone());
        front.be(proxy);
        let why = source.source(TrackUid::from_u128(7)).await.unwrap_err();
        assert!(why.contains("chorus can't be reached"), "{why}");
        assert!(source.kept_while_away().await.is_some(), "the server is away, not the song");
    }
}

/// Taken for chorus's own word, it would have thrown away the likes and plays that wait, and the downloads.
#[tokio::test]
async fn a_proxy_that_knows_no_server_does_not_say_that_a_thing_is_gone() {
    let (api, front) = server().await;
    front.be(NO_ROUTE);
    let refused = api.track(TrackUid::from_u128(7)).await.unwrap_err();
    assert_eq!(refused.admission(), Admission::Retry, "{refused}");
    assert!(matches!(api.fetch_signed("cover/1").await, Err(Failure::Away(Why::NoAnswer))));
    assert!(matches!(api.open_signed("stream/1", 0).await, Err(Failure::Away(Why::NoAnswer))));
    front.be(GATE);
    assert!(matches!(api.open_signed("stream/1", 0).await, Err(Failure::Away(Why::LoginPage))));
}

#[tokio::test]
async fn silence_ends_a_read_and_a_change_still_gets_through_on_a_wrong_verdict() {
    let (api, front) = server().await;
    let _watch = api.watch().unwrap();
    becomes(&api, Reach::Here).await;
    front.be(SILENT);
    let at = Instant::now();
    assert!(matches!(read(&api).await, Err(Failure::Away(Why::NoAnswer))));
    assert!(at.elapsed() < Duration::from_secs(11), "{:?}, not the 30 s of a timeout", at.elapsed());

    front.be(FINE);
    let done = api.raw(Method::PUT, "/api/likes/1", None, Vec::new()).await.unwrap();
    assert_eq!(done.status.as_u16(), 200);
    assert_eq!(*api.line().reach().borrow(), Reach::Here, "its answer is proof enough");
}

#[tokio::test]
async fn a_connection_that_died_without_a_word_costs_seconds_not_the_timeout() {
    let (api, front) = server().await;
    assert_eq!(read(&api).await.unwrap(), 200);
    front.first_dies.store(true, Ordering::SeqCst);
    let at = Instant::now();
    assert_eq!(read(&api).await.unwrap(), 200, "asked again over a new one");
    assert!(at.elapsed() < Duration::from_secs(5), "{:?}", at.elapsed());
}

#[tokio::test]
async fn without_a_watcher_nothing_is_ever_away() {
    let (api, front) = server().await;
    front.be(PROXY);
    assert_eq!(read(&api).await.unwrap(), 502);
    assert_eq!(read(&api).await.unwrap(), 502);
    assert_eq!(api.line().away(), None);
}

#[tokio::test]
async fn a_line_that_is_only_slow_is_not_asked_twice() {
    let (api, front) = server().await;
    let late = api.raw(Method::GET, "/api/late", None, Vec::new());
    let others = async {
        for _ in 0..5 {
            assert_eq!(read(&api).await.unwrap(), 200);
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    };
    let (late, ()) = tokio::join!(late, others);
    assert_eq!(late.unwrap().status.as_u16(), 200);
    assert_eq!(front.asked.load(Ordering::SeqCst), 6, "each of them once");
}

#[tokio::test]
async fn without_a_network_the_server_is_away_at_once_and_back_with_it() {
    let (api, front) = server().await;
    let _watch = api.watch().unwrap();
    becomes(&api, Reach::Here).await;
    front.be(SILENT);
    let at = Instant::now();
    api.line().connected(false);
    assert!(matches!(read(&api).await, Err(Failure::Away(Why::NoNetwork))));
    assert!(at.elapsed() < Duration::from_millis(100), "{:?}, no question waited for", at.elapsed());

    front.be(FINE);
    api.line().connected(true);
    becomes(&api, Reach::Here).await;
    assert!(at.elapsed() < Duration::from_secs(2), "{:?}", at.elapsed());

    // A platform that is wrong about it is found out.
    api.line().connected(false);
    becomes(&api, Reach::Here).await;
}

/// Offline mode: nothing is sent, neither a read nor a change nor the question whether the server is there.
#[tokio::test]
async fn at_rest_nothing_is_asked_until_it_ends() {
    let (api, front) = server().await;
    let _watch = api.watch().unwrap();
    becomes(&api, Reach::Here).await;
    api.line().rest(true);
    let asked = front.asked.load(Ordering::SeqCst);
    assert!(matches!(read(&api).await, Err(Failure::Away(Why::Chosen))));
    api.line().connected(true);
    api.line().look();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(api.line().away(), Some(Why::Chosen), "a new network doesn't end it");
    assert_eq!(front.asked.load(Ordering::SeqCst), asked);
    api.line().rest(false);
    becomes(&api, Reach::Here).await;
    assert_eq!(read(&api).await.unwrap(), 200);
}

#[tokio::test]
async fn a_login_page_is_passed_from_the_moment_the_app_knows_how() {
    let (api, front) = server().await;
    front.be(GATE);
    let _watch = api.watch().unwrap();
    becomes(&api, Reach::Away(Why::LoginPage)).await;
    api.line().regate(Some(Gate::parse("Cookie: gate=ok").unwrap()));
    becomes(&api, Reach::Here).await;
    assert_eq!(read(&api).await.unwrap(), 200);
}
