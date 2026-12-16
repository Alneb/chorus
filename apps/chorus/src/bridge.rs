//! The page's `fetch`, answered by the core (docs/design/APP.md §3; the page's side is
//! `web/src/lib/app.ts`). The request comes as raw bytes with its method, path and content type
//! in IPC headers. The answer goes back as two bytes of status, one byte of content-type length,
//! the content type, then the body.
//!
//! Without the server, a mirrored GET is answered from the mirror (`reads::answer`, held equal to
//! the server's answers by the parity test), and so are the song, album and artist pages made of
//! it (`flat::answer`). A change that can wait (`Op::asked`: hearts, stars, ratings, hides, songs in
//! and out of a playlist) is queued and answered with a 202. A batch of reads (`/api/batch`) goes as it
//! is; without the server each of its paths is answered from the mirror like a read by itself. Anything else gets a 503 the page shows.

use std::sync::Arc;

use chorus_client_core::api::{Failure, RawAnswer};
use chorus_client_core::flat;
use chorus_client_core::reads::{self, ReadError};
use chorus_client_core::writes::Op;
use chorus_wire::batch::Batch;
use reqwest::{Method, StatusCode};
use tauri::State;
use tauri::ipc::{InvokeBody, Request, Response};

use crate::{Core, Shared};

#[tauri::command]
pub async fn api(request: Request<'_>, shared: State<'_, Arc<Shared>>) -> Result<Response, String> {
    let header = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or_default();
    let method = Method::from_bytes(header("x-method").as_bytes()).map_err(|e| e.to_string())?;
    let path = header("x-path").to_owned();
    let content_type = Some(header("x-content-type")).filter(|t| !t.is_empty()).map(str::to_owned);
    let body = match request.body() {
        InvokeBody::Raw(bytes) => bytes.clone(),
        InvokeBody::Json(_) => Vec::new(),
    };
    let Some(core) = shared.core().await else {
        return Ok(Response::new(encode(&refusal(StatusCode::UNAUTHORIZED, "This app isn't signed in."))));
    };
    if path == BATCH {
        return Ok(Response::new(encode(&batch(&core, content_type.as_deref(), body).await)));
    }
    let read = method == Method::GET;
    if !read && let Some(op) = Op::asked(&method, &path, &body) {
        return Ok(Response::new(encode(&change(&core, op, (method, &path, content_type.as_deref(), body)).await)));
    }
    let answer = match core.session.client.api().raw(method, &path, content_type.as_deref(), body).await {
        // A proxy in front answering for a server that is down counts as no answer; the server's
        // own 502 (its `{"error": …}`, e.g. a provider that failed) is an answer.
        Ok(a) if read && matches!(a.status.as_u16(), 502..=504) && !chorus_answered(&a) => offline(&core, &path).await,
        Ok(answer) => answer,
        Err(Failure::Unreachable(e)) => {
            tracing::debug!(%path, error = %e, "the server can't be reached");
            if read { offline(&core, &path).await } else { unreachable() }
        }
        Err(e) => refusal(StatusCode::BAD_GATEWAY, &e.to_string()),
    };
    Ok(Response::new(encode(&answer)))
}

/// Many reads in one request (docs/design/API.md).
const BATCH: &str = "/api/batch";

async fn batch(core: &Core, kind: Option<&str>, body: Vec<u8>) -> RawAnswer {
    match core.session.client.api().raw(Method::POST, BATCH, kind, body.clone()).await {
        Ok(a) if matches!(a.status.as_u16(), 502..=504) && !chorus_answered(&a) => {}
        Ok(answer) => return answer,
        Err(Failure::Unreachable(e)) => tracing::debug!(error = %e, "the server can't be reached"),
        Err(e) => return refusal(StatusCode::BAD_GATEWAY, &e.to_string()),
    }
    let Ok(ask) = serde_json::from_slice::<Batch>(&body) else {
        return refusal(StatusCode::BAD_REQUEST, "not a batch");
    };
    let mut lines = Vec::new();
    for (i, path) in ask.get.iter().enumerate() {
        let one = offline(core, path).await;
        lines.extend(format!("{{\"i\":{i},\"status\":{},\"body\":", one.status.as_u16()).into_bytes());
        lines.extend(if one.body.is_empty() { b"null".to_vec() } else { one.body });
        lines.extend(b"}\n");
    }
    RawAnswer { status: StatusCode::OK, content_type: Some("application/x-ndjson".into()), body: lines }
}

/// A change that can wait: sent now, or queued when the server can't be reached. With others still
/// waiting it joins them, so an older change never lands on top of a newer one.
async fn change(core: &Core, op: Op, (method, path, kind, body): (Method, &str, Option<&str>, Vec<u8>)) -> RawAnswer {
    let client = &core.session.client;
    let failed = |e: &dyn std::fmt::Display| refusal(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string());
    let waiting = match client.writes().pending().await {
        Ok(ops) => !ops.is_empty(),
        Err(e) => return failed(&e),
    };
    if !waiting {
        // The new entries' ids go along: an add whose answer was lost is the same add when it is
        // sent again.
        let body = match &op {
            Op::AddEntries { recordings, ids, .. } => {
                serde_json::json!({ "recordings": recordings, "ids": ids }).to_string().into_bytes()
            }
            _ => body,
        };
        match client.api().raw(method, path, kind, body).await {
            Ok(a) if matches!(a.status.as_u16(), 502..=504) && !chorus_answered(&a) => {}
            Ok(answer) => return answer,
            Err(Failure::Unreachable(e)) => tracing::debug!(%path, error = %e, "the change waits for the server"),
            Err(e) => return refusal(StatusCode::BAD_GATEWAY, &e.to_string()),
        }
    }
    match client.write(op).await {
        Ok(_) => RawAnswer {
            status: StatusCode::ACCEPTED,
            content_type: Some("application/json".into()),
            body: br#"{"queued":true}"#.to_vec(),
        },
        Err(e) => failed(&e),
    }
}

/// Whether the server itself said this: its errors are the JSON body `{"error": "…"}` (proxies
/// answer HTML). A 502/503/504 with one is the server's own answer, not a proxy's for a dead one.
fn chorus_answered(answer: &RawAnswer) -> bool {
    serde_json::from_slice::<serde_json::Value>(&answer.body)
        .ok()
        .is_some_and(|v| v.get("error").is_some_and(serde_json::Value::is_string))
}

/// Without the server: the mirror answers what it holds, as the server would.
async fn offline(core: &Core, path: &str) -> RawAnswer {
    let mirror = core.session.client.reads();
    let answer = match reads::answer(mirror, path).await {
        Some(answer) => Some(answer),
        None => flat::answer(mirror, path).await,
    };
    match answer {
        Some(Ok(body)) => RawAnswer { status: StatusCode::OK, content_type: Some("application/json".into()), body },
        Some(Err(ReadError::NotFound)) => refusal(StatusCode::NOT_FOUND, "Not in the library."),
        Some(Err(e)) => refusal(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
        None => unreachable(),
    }
}

fn unreachable() -> RawAnswer {
    refusal(StatusCode::SERVICE_UNAVAILABLE, "The server can't be reached.")
}

/// An answer made here, in the server's error shape (`{"error": …}`).
fn refusal(status: StatusCode, message: &str) -> RawAnswer {
    RawAnswer {
        status,
        content_type: Some("application/json".into()),
        body: serde_json::json!({ "error": message }).to_string().into_bytes(),
    }
}

fn encode(answer: &RawAnswer) -> Vec<u8> {
    let content_type = answer.content_type.as_deref().unwrap_or_default().as_bytes();
    // A content type longer than a byte can say is dropped rather than cut.
    let content_type = if content_type.len() > usize::from(u8::MAX) { &[][..] } else { content_type };
    let mut out = Vec::with_capacity(3 + content_type.len() + answer.body.len());
    out.extend_from_slice(&answer.status.as_u16().to_be_bytes());
    out.push(u8::try_from(content_type.len()).unwrap_or(0));
    out.extend_from_slice(content_type);
    out.extend_from_slice(&answer.body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(status: u16, body: &str) -> RawAnswer {
        RawAnswer {
            status: StatusCode::from_u16(status).unwrap(),
            content_type: Some("text/html".into()),
            body: body.as_bytes().to_vec(),
        }
    }

    #[test]
    fn a_server_error_body_is_the_servers_answer_and_a_proxy_page_is_not() {
        assert!(chorus_answered(&answer(502, r#"{"error":"the provider did not answer"}"#)));
        assert!(chorus_answered(&answer(503, r#"{"error":"the sign-in service can't be reached right now"}"#)));
        assert!(!chorus_answered(&answer(502, "<html><head><title>502 Bad Gateway</title>")));
        assert!(!chorus_answered(&answer(503, "")));
        assert!(!chorus_answered(&answer(503, r#"{"code":503}"#)));
    }

    #[test]
    fn answers_are_framed_as_the_page_reads_them() {
        let answer = RawAnswer {
            status: StatusCode::NOT_FOUND,
            content_type: Some("text/plain".into()),
            body: b"gone".to_vec(),
        };
        assert_eq!(encode(&answer), [&[1, 148, 10][..], b"text/plain", b"gone"].concat());
        let empty = RawAnswer { status: StatusCode::NO_CONTENT, content_type: None, body: vec![] };
        assert_eq!(encode(&empty), [0, 204, 0]);
    }
}
