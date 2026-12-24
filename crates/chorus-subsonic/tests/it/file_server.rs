//! What a provider's stream plays in a test. Shared: chorus-jellyfin's tests include this file.

use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;

/// A file server on this machine: `bytes`, whole or from a place on.
pub async fn serve(bytes: Vec<u8>) -> String {
    let file = move |headers: HeaderMap| {
        let bytes = bytes.clone();
        async move {
            let range =
                headers.get(header::RANGE).and_then(|r| r.to_str().ok()?.strip_prefix("bytes=")?.split_once('-'));
            let Some((from, to)) = range else { return bytes.into_response() };
            let last = bytes.len() - 1;
            let (from, to) = (from.parse::<usize>().unwrap(), to.parse::<usize>().map_or(last, |t| t.min(last)));
            let place = format!("bytes {from}-{to}/{}", bytes.len());
            (StatusCode::PARTIAL_CONTENT, [(header::CONTENT_RANGE, place)], bytes[from..=to].to_vec()).into_response()
        }
    };
    let app = axum::Router::new().route("/song.webm", axum::routing::get(file));
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/song.webm", socket.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(socket, app).await });
    url
}
