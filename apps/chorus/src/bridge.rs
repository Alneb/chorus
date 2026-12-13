//! The page's `fetch`, answered by the core (docs/design/APP.md §3; the page's side is
//! `web/src/lib/app.ts`). The request comes as raw bytes with its method, path and content type
//! in IPC headers. The answer goes back as two bytes of status, one byte of content-type length,
//! the content type, then the body.
//!
//! Without the server, a mirrored GET is answered from the mirror (`reads::answer`, held equal to
//! the server's answers by the parity test); anything else gets a 503 the page shows.

use std::sync::Arc;

use chorus_client_core::api::{Failure, RawAnswer};
use chorus_client_core::reads::{self, ReadError};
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
    let read = method == Method::GET;
    let answer = match core.session.client.api().raw(method, &path, content_type.as_deref(), body).await {
        // A proxy in front answering for a server that is down counts as no answer.
        Ok(a) if read && matches!(a.status.as_u16(), 502..=504) => offline(&core, &path).await,
        Ok(answer) => answer,
        Err(Failure::Unreachable(e)) => {
            tracing::debug!(%path, error = %e, "the server can't be reached");
            if read { offline(&core, &path).await } else { unreachable() }
        }
        Err(e) => refusal(StatusCode::BAD_GATEWAY, &e.to_string()),
    };
    Ok(Response::new(encode(&answer)))
}

/// Without the server: the mirror answers what it holds, as the server would.
async fn offline(core: &Core, path: &str) -> RawAnswer {
    match reads::answer(core.session.client.reads(), path).await {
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
