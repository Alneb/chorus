//! Many reads in one request: a page opens with a dozen of them, and a gate in front of the server
//! counts requests (owner, 2026-12-16: "send more information in a single request").
//!
//! Each path goes through the same router with the same credentials and address, so it answers
//! exactly as it would alone, its scope checked as ever. The answers are lines of JSON
//! ([`BatchAnswer`]), each sent when it is ready: a slow one holds nothing up.

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, Extension, Request};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use chorus_domain::scope::LibraryScope;
use chorus_wire::batch::Batch;
use futures_util::StreamExt;
use serde::Serialize;
use std::convert::Infallible;
use std::net::SocketAddr;
use tower::ServiceExt;

use crate::extract::Json;
use crate::{ApiError, Authed, ErrorBody};

/// More than any page asks for.
const MOST: usize = 64;
/// Answered at the same time.
const TOGETHER: usize = 8;
/// An answer above this is asked for by itself.
const LARGEST: usize = 8 * 1024 * 1024;
/// Merged-away ids lead on to the survivor, as a browser would follow them.
const HOPS: usize = 3;

/// The routes a batch reads from (all but the batch itself).
#[derive(Debug, Clone)]
pub(crate) struct Reads(pub(crate) Router);

/// One answer: a line of JSON, sent as soon as it is ready, in whatever order they come.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct BatchAnswer {
    /// Which path of the request, counted from 0.
    pub i: usize,
    /// The status the path alone would have answered with.
    pub status: u16,
    /// Its body, `null` when it had none.
    pub body: serde_json::Value,
}

/// Read several paths at once. Every line of the answer is one path's own status and body.
#[utoipa::path(post, path = "/api/batch", tag = "sync", operation_id = "batch", request_body = Batch,
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = BatchAnswer, content_type = "application/x-ndjson", description = "one line per path"),
        (status = 400, body = ErrorBody)))]
pub async fn batch(
    _auth: Authed<LibraryScope>,
    Extension(Reads(reads)): Extension<Reads>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Json(ask): Json<Batch>,
) -> Result<Response, ApiError> {
    if ask.get.len() > MOST {
        return Err(ApiError::BadRequest("at most 64 paths at once"));
    }
    let headers = forwarded(headers);
    let peer = peer.map(|Extension(p)| p);
    let reading = ask.get.into_iter().enumerate().map(move |(i, path)| {
        let (reads, headers) = (reads.clone(), headers.clone());
        async move { Ok::<_, Infallible>(line(i, read(reads, path, headers, peer).await)) }
    });
    let lines = futures_util::stream::iter(reading).buffer_unordered(TOGETHER);
    let kind = [(header::CONTENT_TYPE, "application/x-ndjson"), (header::CACHE_CONTROL, "no-store")];
    let mut answer = (kind, Body::from_stream(lines)).into_response();
    // nginx would otherwise keep the lines until the last one is there.
    answer.headers_mut().insert("x-accel-buffering", HeaderValue::from_static("no"));
    Ok(answer)
}

/// The caller's headers less those about this request's own body.
fn forwarded(mut headers: HeaderMap) -> HeaderMap {
    for h in [
        header::CONTENT_LENGTH,
        header::CONTENT_TYPE,
        header::TRANSFER_ENCODING,
        header::ACCEPT_ENCODING,
        header::IF_NONE_MATCH,
        header::IF_MODIFIED_SINCE,
        header::RANGE,
    ] {
        headers.remove(h);
    }
    headers
}

/// A path of the JSON API; media and the socket are no reads.
fn readable(path: &str) -> Option<Uri> {
    let uri: Uri = path.parse().ok()?;
    let here = uri.authority().is_none() && uri.path().starts_with("/api/");
    (here && !matches!(uri.path(), "/api/batch" | "/api/events")).then_some(uri)
}

async fn read(
    reads: Router,
    mut path: String,
    headers: HeaderMap,
    peer: Option<ConnectInfo<SocketAddr>>,
) -> (StatusCode, Bytes) {
    for _ in 0..HOPS {
        let Some(uri) = readable(&path) else { return refused(StatusCode::BAD_REQUEST, "not a path of the API") };
        let mut req = Request::new(Body::empty());
        *req.uri_mut() = uri;
        *req.headers_mut() = headers.clone();
        if let Some(p) = peer {
            req.extensions_mut().insert(p);
        }
        let resp = match reads.clone().oneshot(req).await {
            Ok(resp) => resp,
            Err(never) => match never {},
        };
        let status = resp.status();
        let next = resp.headers().get(header::LOCATION).and_then(|v| v.to_str().ok()).map(str::to_owned);
        if status.is_redirection()
            && let Some(next) = next
        {
            path = next;
            continue;
        }
        let json =
            resp.headers().get(header::CONTENT_TYPE).is_none_or(|v| v.as_bytes().starts_with(b"application/json"));
        if !json {
            return refused(StatusCode::NOT_ACCEPTABLE, "this path doesn't answer JSON; ask for it by itself");
        }
        return match axum::body::to_bytes(resp.into_body(), LARGEST).await {
            Ok(body) => (status, body),
            Err(_) => refused(StatusCode::PAYLOAD_TOO_LARGE, "too much for a batch; ask for it by itself"),
        };
    }
    refused(StatusCode::LOOP_DETECTED, "moved too often")
}

fn refused(status: StatusCode, why: &str) -> (StatusCode, Bytes) {
    (status, serde_json::json!({ "error": why }).to_string().into())
}

/// [`BatchAnswer`] as it is sent: the body goes in as it came, not parsed and written again. JSON has
/// no line break but between tokens, so one can be a space.
fn line(i: usize, (status, body): (StatusCode, Bytes)) -> Bytes {
    let mut out = format!("{{\"i\":{i},\"status\":{},\"body\":", status.as_u16()).into_bytes();
    if body.is_empty() {
        out.extend_from_slice(b"null");
    } else {
        out.extend(body.iter().map(|b| if matches!(b, b'\n' | b'\r') { b' ' } else { *b }));
    }
    out.extend_from_slice(b"}\n");
    out.into()
}
