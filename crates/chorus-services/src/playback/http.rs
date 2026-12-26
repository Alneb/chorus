//! What was planned, as an HTTP answer: one conversion for every adapter.

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chorus_wire::error::ErrorBody;
use tower::ServiceExt;
use tower_http::services::ServeFile;

use super::Planned;
use crate::discover::{ByteRange, FetchError, StreamAudio};
use crate::stream_status::Watch;

/// How long a client may keep a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    /// A day: art only changes with a rescan (Subsonic's URLs, which say nothing of time).
    Day,
    /// Until its signed URL expires, unasked (`immutable`): within a window the URL repeats
    /// for the same picture (chorus-api `SignedKind::expiry`), so this is what lets every
    /// view after the first show it without the server.
    Until(std::time::Duration),
    /// This long, by anyone (`public, immutable`): the address names the picture itself (a
    /// provider's picture, a record's), whoever asked for it.
    Shared(std::time::Duration),
}

impl Keep {
    fn header(self) -> HeaderValue {
        match self {
            Self::Day => HeaderValue::from_static("public, max-age=86400"),
            // Private: the URL is one person's (or device's) signature.
            Self::Until(left) => HeaderValue::try_from(format!("private, max-age={}, immutable", left.as_secs()))
                .unwrap_or_else(|_| HeaderValue::from_static("private, no-cache")),
            Self::Shared(left) => HeaderValue::try_from(format!("public, max-age={}, immutable", left.as_secs()))
                .unwrap_or_else(|_| HeaderValue::from_static("public, no-cache")),
        }
    }
}

/// Serve a cover image (an art cache entry, `art`), to be kept as `keep` says.
pub async fn cover(path: std::path::PathBuf, req: Request, keep: Keep) -> Response {
    let mut resp = respond(Planned::File { path, content_type: None }, req).await;
    if resp.status().is_success() || resp.status() == StatusCode::NOT_MODIFIED {
        resp.headers_mut().insert(header::CACHE_CONTROL, keep.header());
    }
    resp
}

/// Whether `req` asks for a song from its first byte.
pub fn at_start(req: &Request) -> bool {
    let range = req.headers().get(header::RANGE).and_then(|v| ByteRange::parse(v.to_str().ok()?));
    range.is_none_or(|r| matches!(r, ByteRange::From { start: 0, .. }))
}

/// Turn a plan into a response. `req` supplies Range and conditional headers for files.
pub async fn respond(planned: Planned, req: Request) -> Response {
    match planned {
        Planned::File { path, content_type } => {
            let mut resp = match ServeFile::new(path).oneshot(req).await {
                Ok(r) => r.into_response(),
                Err(never) => match never {},
            };
            if let Some(ct) = content_type {
                resp.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(ct));
            }
            resp
        }
        Planned::Live { rx, content_type, watch } => {
            let body = Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(watched(rx, watch)));
            ([(header::CONTENT_TYPE, HeaderValue::from_static(content_type))], body).into_response()
        }
        Planned::Remote(audio, watch) => {
            let asked = req.headers().get(header::RANGE).and_then(|v| ByteRange::parse(v.to_str().ok()?));
            remote(*audio, asked, watch).await
        }
    }
}

/// Forward a body's pieces while telling `watch` how many bytes went by (and why it broke). It
/// ends with the body or with the client, whichever goes first, and so does `watch`.
fn watched<T: AsRef<[u8]> + Send + 'static>(
    mut rx: tokio::sync::mpsc::Receiver<std::io::Result<T>>,
    watch: Option<Watch>,
) -> tokio::sync::mpsc::Receiver<std::io::Result<T>> {
    let Some(watch) = watch else { return rx };
    let (tx, out) = tokio::sync::mpsc::channel(16);
    tokio::spawn(async move {
        loop {
            let piece = tokio::select! {
                piece = rx.recv() => piece,
                () = tx.closed() => return,
            };
            let Some(piece) = piece else { return };
            match &piece {
                Ok(bytes) => watch.add(bytes.as_ref().len() as u64),
                Err(e) => watch.fail(&format!("the song broke off: {e}")),
            }
            if tx.send(piece).await.is_err() {
                return;
            }
        }
    });
    out
}

/// A provider's stream as an HTTP answer: 200, or 206 for a `Range` request.
async fn remote(audio: StreamAudio, asked: Option<ByteRange>, watch: Option<Watch>) -> Response {
    let stream = audio.resolved().stream.clone();
    let o = match audio.open(asked.unwrap_or(ByteRange::WHOLE)).await {
        Ok(o) => o,
        Err(FetchError::PastEnd { total }) => {
            let total = total.map_or_else(|| "*".to_owned(), |t| t.to_string());
            return (StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, format!("bytes */{total}"))])
                .into_response();
        }
        Err(e) => {
            tracing::warn!(%stream, "the provider's stream did not open: {e}");
            let said = super::unopened(stream.provider(), e).said();
            if let Some(w) = &watch {
                w.fail(&said);
            }
            return (StatusCode::BAD_GATEWAY, axum::Json(ErrorBody::new(said))).into_response();
        }
    };
    if let Some(w) = &watch {
        w.fetching(o.total.or_else(|| o.end.map(|e| e.saturating_sub(o.start))));
    }
    let body = Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(watched(o.body, watch)));
    let mut resp = ([(header::CONTENT_TYPE, HeaderValue::from_static(o.content_type))], body).into_response();
    let headers = resp.headers_mut();
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if let Some(end) = o.end {
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(end - o.start));
        if let (Some(_), Some(total)) = (asked, o.total)
            && let Ok(v) = HeaderValue::from_str(&format!("bytes {}-{}/{total}", o.start, end.saturating_sub(1)))
        {
            headers.insert(header::CONTENT_RANGE, v);
            *resp.status_mut() = StatusCode::PARTIAL_CONTENT;
        }
    }
    resp
}
