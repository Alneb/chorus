//! `stream::fetch` against a local server that misbehaves the way providers do: a URL that stops
//! working, a connection cut half-way, a server that ignores ranges.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use chorus_domain::stream::{AlbumRef, ArtistRef, ProviderId, StreamRef};
use chorus_domain::time::UnixMs;
use chorus_providers::http::now;
use chorus_providers::stream::fetch::{self, ByteRange, FetchError, Opened, RemoteAudio};
use chorus_providers::stream::{
    BoxFuture, Kinds, ProviderHealth, ProviderState, RemoteAlbum, RemoteArtist, RemoteHit, Resolved, SearchQuery,
    StreamError, StreamProvider, Transport,
};

const LEN: usize = 100_000;

fn song() -> Vec<u8> {
    (0..LEN).map(|i| u8::try_from(i % 251).unwrap()).collect()
}

/// Requests seen, so a test knows how often the server was asked.
type Asked = Arc<AtomicUsize>;

/// The bytes asked for, but the connection dies after 30,000 of them.
async fn cut(State(asked): State<Asked>, headers: HeaderMap) -> Response {
    asked.fetch_add(1, Ordering::SeqCst);
    let Some(ByteRange::From { start, end }) =
        headers.get(header::RANGE).and_then(|r| ByteRange::parse(r.to_str().unwrap()))
    else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let start = usize::try_from(start).unwrap();
    if start >= LEN {
        return (StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, format!("bytes */{LEN}"))])
            .into_response();
    }
    let end = end.map_or(LEN, |e| usize::try_from(e).unwrap() + 1).min(LEN);
    let sent = end.min(start + 30_000);
    let (tx, body) = tokio::sync::mpsc::channel(2);
    tokio::spawn(async move {
        tx.send(Ok(Bytes::from(song()[start..sent].to_vec()))).await.unwrap();
        if sent < end {
            // Once the bytes are out: an error at once would drop them with the connection.
            tokio::time::sleep(Duration::from_millis(50)).await;
            let _ = tx.send(Err(std::io::Error::other("cut"))).await;
        }
    });
    let range = format!("bytes {start}-{}/{LEN}", end - 1);
    (
        StatusCode::PARTIAL_CONTENT,
        [(header::CONTENT_RANGE, range)],
        Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(body)),
    )
        .into_response()
}

/// Refused twice, then the song.
async fn third(State(asked): State<Asked>) -> Response {
    if asked.fetch_add(1, Ordering::SeqCst) < 2 {
        StatusCode::FORBIDDEN.into_response()
    } else {
        song().into_response()
    }
}

/// Longer than one request asks for.
fn long_song() -> Vec<u8> {
    (0..=fetch::PART + 70_000).map(|i| u8::try_from(i % 251).unwrap()).collect()
}

/// The bytes asked for, without saying how long the file is.
async fn untold(headers: HeaderMap) -> Response {
    let song = long_song();
    let Some(ByteRange::From { start, end: Some(end) }) =
        headers.get(header::RANGE).and_then(|r| ByteRange::parse(r.to_str().unwrap()))
    else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let (start, end) = (usize::try_from(start).unwrap(), usize::try_from(end).unwrap().min(song.len() - 1));
    if start >= song.len() {
        return (StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, "bytes */*")]).into_response();
    }
    let range = format!("bytes {start}-{end}/*");
    (StatusCode::PARTIAL_CONTENT, [(header::CONTENT_RANGE, range)], song[start..=end].to_vec()).into_response()
}

/// The first 30,000 bytes of the song, then nothing more under this address.
async fn half(headers: HeaderMap) -> Response {
    if headers.get(header::RANGE).is_none_or(|r| !r.to_str().unwrap().starts_with("bytes=0-")) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let range = format!("bytes 0-29999/{LEN}");
    (StatusCode::PARTIAL_CONTENT, [(header::CONTENT_RANGE, range)], song()[..30_000].to_vec()).into_response()
}

/// The first 30,000 bytes of the song; then it is away for three requests.
async fn away(State(asked): State<Asked>, headers: HeaderMap) -> Response {
    let Some(ByteRange::From { start, .. }) =
        headers.get(header::RANGE).and_then(|r| ByteRange::parse(r.to_str().unwrap()))
    else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let start = usize::try_from(start).unwrap();
    let end = match asked.fetch_add(1, Ordering::SeqCst) {
        0 => 30_000,
        1..=3 => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        _ => LEN,
    };
    let range = format!("bytes {start}-{}/{LEN}", end - 1);
    (StatusCode::PARTIAL_CONTENT, [(header::CONTENT_RANGE, range)], song()[start..end].to_vec()).into_response()
}

async fn serve(asked: Asked) -> String {
    let app = Router::new()
        .route("/untold", get(untold))
        .route("/half", get(half))
        .route("/another", get(|| async { vec![7u8; LEN + 5_000] }))
        .route("/cut", get(cut))
        .route("/away", get(away))
        .route("/gone", get(|| async { StatusCode::FORBIDDEN }))
        .route("/third", get(third))
        .route("/whole", get(|| async { song() }))
        .route("/mirror/page", get(|| async { axum::response::Html("<p>Are you a person?</p>") }))
        .route("/mirror/down", get(|| async { StatusCode::BAD_GATEWAY }))
        .route("/mirror/song", get(|| async { ([(header::CONTENT_TYPE, "audio/webm")], song()) }))
        .with_state(asked);
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await });
    base
}

/// Answers `first` until told to forget it, then `then`.
#[derive(Debug)]
struct Urls {
    first: String,
    then: String,
    forgotten: AtomicUsize,
    available_at: Option<UnixMs>,
}

impl StreamProvider for Urls {
    fn id(&self) -> ProviderId {
        ProviderId::YtMusic
    }
    fn search<'a>(&'a self, _: &'a SearchQuery, _: Kinds) -> BoxFuture<'a, Result<Vec<RemoteHit>, StreamError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn resolve<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, Result<Resolved, StreamError>> {
        let url = if self.forgotten.load(Ordering::SeqCst) == 0 { &self.first } else { &self.then };
        Box::pin(async move {
            Ok(Resolved {
                stream: r.clone(),
                url: url.clone(),
                format_id: None,
                container: Some("webm".into()),
                codec: None,
                bitrate_kbps: None,
                sample_rate: None,
                size: None,
                transport: Transport::File,
                headers: vec![("Range".into(), "bytes=0-0".into())],
                expires_at: None,
                available_at: self.available_at,
                duration_ms: None,
                skips: Vec::new(),
                tags: Vec::new(),
                mirror: url.contains("/mirror/").then(|| "invidious.example.org".to_owned()),
            })
        })
    }
    fn forget(&self, _: &StreamRef, _: &str) {
        self.forgotten.fetch_add(1, Ordering::SeqCst);
    }
    fn album<'a>(&'a self, _: &'a AlbumRef) -> BoxFuture<'a, Result<RemoteAlbum, StreamError>> {
        Box::pin(async { Err(StreamError::NotFound) })
    }
    fn artist<'a>(&'a self, _: &'a ArtistRef) -> BoxFuture<'a, Result<RemoteArtist, StreamError>> {
        Box::pin(async { Err(StreamError::NotFound) })
    }
    fn health(&self) -> BoxFuture<'_, ProviderHealth> {
        Box::pin(async { ProviderHealth { provider: ProviderId::YtMusic, state: ProviderState::Ok, extractor: None } })
    }
}

async fn open(first: String, then: String, range: ByteRange) -> Result<Opened, FetchError> {
    open_at(first, then, range, None).await
}

async fn open_at(first: String, then: String, range: ByteRange, at: Option<UnixMs>) -> Result<Opened, FetchError> {
    let p = Arc::new(Urls { first, then, forgotten: AtomicUsize::new(0), available_at: at });
    let r: StreamRef = "ytmusic:4IJI6soiQhI".parse().unwrap();
    RemoteAudio::resolve(p, fetch::client().unwrap(), &r).await.unwrap().open(range).await
}

async fn read(mut o: Opened) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    while let Some(b) = o.body.recv().await {
        out.extend_from_slice(&b?);
    }
    Ok(out)
}

#[tokio::test]
async fn a_dead_url_and_cut_connections_still_give_the_whole_song() {
    let asked = Asked::default();
    let base = serve(asked.clone()).await;
    let o = open(format!("{base}/gone"), format!("{base}/cut"), ByteRange::WHOLE).await.unwrap();
    assert_eq!((o.start, o.end, o.total), (0, Some(LEN as u64), Some(LEN as u64)));
    assert_eq!(o.content_type, "audio/webm");
    assert_eq!(read(o).await.unwrap(), song());
    assert_eq!(asked.load(Ordering::SeqCst), 4, "100,000 bytes at 30,000 a connection");

    // A URL that is dead and stays dead is an error, not a loop.
    let e = open(format!("{base}/gone"), format!("{base}/gone"), ByteRange::WHOLE).await.unwrap_err();
    assert!(matches!(e, FetchError::Refused(StatusCode::FORBIDDEN)), "{e}");
}

#[tokio::test]
async fn ranges_are_answered_also_by_a_server_that_ignores_them() {
    let base = serve(Asked::default()).await;
    for path in ["cut", "whole"] {
        let url = format!("{base}/{path}");
        let range = ByteRange::From { start: 50_000, end: Some(50_999) };
        let o = open(url.clone(), url.clone(), range).await.unwrap();
        assert_eq!((o.start, o.end, o.total), (50_000, Some(51_000), Some(LEN as u64)), "{path}");
        assert_eq!(read(o).await.unwrap(), song()[50_000..51_000], "{path}");
        let past = ByteRange::From { start: LEN as u64, end: None };
        let e = open(url.clone(), url, past).await.unwrap_err();
        assert!(matches!(e, FetchError::PastEnd { total: Some(t) } if t == LEN as u64), "{path}: {e}");
    }
    let url = format!("{base}/whole");
    let o = open(url.clone(), url, ByteRange::Last(10)).await.unwrap();
    assert_eq!(read(o).await.unwrap(), song()[LEN - 10..]);
}

#[tokio::test]
async fn a_url_is_not_asked_before_it_is_available() {
    let base = serve(Asked::default()).await;
    let url = format!("{base}/whole");
    let t = Instant::now();
    let o = open_at(url.clone(), url, ByteRange::WHOLE, Some(UnixMs(now().0 + 400))).await.unwrap();
    assert!(t.elapsed() >= Duration::from_millis(350));
    assert_eq!(read(o).await.unwrap().len(), LEN);
}

#[tokio::test]
async fn a_song_whose_length_nobody_says_comes_to_its_end() {
    let url = format!("{}/untold", serve(Asked::default()).await);
    let o = open(url.clone(), url.clone(), ByteRange::WHOLE).await.unwrap();
    assert_eq!((o.start, o.end, o.total), (0, None, None));
    let got = read(o).await.unwrap();
    assert!(got == long_song(), "{} bytes of {}", got.len(), long_song().len());
    let past = ByteRange::From { start: 100, end: Some(fetch::PART * 3) };
    let got = read(open(url.clone(), url, past).await.unwrap()).await.unwrap();
    assert!(got == long_song()[100..], "{} bytes", got.len());
}

/// The address that takes over from a dead one may lead to another file (another format): its bytes
/// don't go on where the first one's stopped.
#[tokio::test]
async fn two_files_are_never_joined_into_one_song() {
    let base = serve(Asked::default()).await;
    let half = format!("{base}/half");
    let same = open(half.clone(), format!("{base}/cut"), ByteRange::WHOLE).await.unwrap();
    assert_eq!(read(same).await.unwrap(), song());
    let other = open(half, format!("{base}/another"), ByteRange::WHOLE).await.unwrap();
    assert!(read(other).await.is_err());
}

/// A server that is away for a moment in the middle of a song costs a wait, not the song.
#[tokio::test]
async fn a_song_waits_for_a_server_that_is_away_for_a_moment() {
    let asked = Asked::default();
    let url = format!("{}/away", serve(asked.clone()).await);
    let o = open(url.clone(), url, ByteRange::WHOLE).await.unwrap();
    assert_eq!(read(o).await.unwrap(), song());
    assert_eq!(asked.load(Ordering::SeqCst), 5);
}

/// The provider is asked for two fresh addresses, not for one after another.
#[tokio::test]
async fn an_address_that_is_refused_again_is_not_resolved_over_and_over() {
    let base = serve(Asked::default()).await;
    let (first, then) = (format!("{base}/half"), format!("{base}/gone"));
    let p = Arc::new(Urls { first, then, forgotten: AtomicUsize::new(0), available_at: None });
    let r: StreamRef = "ytmusic:4IJI6soiQhI".parse().unwrap();
    let audio = RemoteAudio::resolve(p.clone(), fetch::client().unwrap(), &r).await.unwrap();
    assert!(read(audio.open(ByteRange::WHOLE).await.unwrap()).await.is_err());
    assert_eq!(p.forgotten.load(Ordering::SeqCst), 2);
}

/// `YouTube` refuses an address and the fresh one after it, and takes the third (2026-12-29).
#[tokio::test]
async fn the_third_address_plays_when_two_were_refused() {
    let url = format!("{}/third", serve(Asked::default()).await);
    let o = open(url.clone(), url, ByteRange::WHOLE).await.unwrap();
    assert_eq!(read(o).await.unwrap(), song());
}

/// An Invidious site's proxy that fails, or shows a page, is given up for another address; the page is no song.
#[tokio::test]
async fn a_mirrors_proxy_that_fails_gives_way_to_another() {
    let base = serve(Asked::default()).await;
    let at = |path: &str| format!("{base}/mirror/{path}");
    for bad in ["down", "page"] {
        let o = open(at(bad), at("song"), ByteRange::WHOLE).await.unwrap();
        assert_eq!(read(o).await.unwrap(), song(), "{bad}");
    }
    let e = open(at("page"), at("page"), ByteRange::WHOLE).await.unwrap_err();
    assert!(matches!(e, FetchError::NotAudio), "{e}");
    let e = open(at("down"), at("down"), ByteRange::WHOLE).await.unwrap_err();
    assert!(matches!(e, FetchError::Refused(StatusCode::BAD_GATEWAY)), "{e}");
}
