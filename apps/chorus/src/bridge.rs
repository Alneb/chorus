//! The page's `fetch`, answered by the core (docs/design/APP.md §3; the page's side is
//! `web/src/lib/app.ts`). The request comes as raw bytes with its method, path and content type
//! in IPC headers. The answer goes back as two bytes of status, one byte of content-type length,
//! the content type, then the body.
//!
//! A read the mirror can answer waits [`GRACE`] for the server, then the mirror's copy is shown: on a
//! slow connection a page is there at once instead of after seconds (owner, 2026-12-16).
//!
//! While the core knows the server to be away (`chorus_client_core::line`) a read isn't sent at all.
//! Without the server, a mirrored GET is answered from the mirror (`reads::answer`, held equal to
//! the server's answers by the parity test), and so are the song, album and artist pages made of
//! it (`flat::answer`). A change that can wait (`Op::asked`: hearts, stars, ratings, hides, songs in
//! and out of a playlist) is queued and answered with a 202. A batch of reads (`/api/batch`) goes as it
//! is; without the server each of its paths is answered from the mirror like a read by itself. Anything else gets a 503 the page shows.

use std::sync::Arc;
use std::time::Duration;

use chorus_client_core::api::{Failure, RawAnswer};
use chorus_client_core::flat;
use chorus_client_core::line;
use chorus_client_core::lyrics;
use chorus_client_core::reads::{self, ReadError, Reads};
use chorus_client_core::sync::SyncError;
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
    let body = match bytes_of(request.body()) {
        Ok(body) => body,
        Err(e) => return Ok(Response::new(encode(&refusal(StatusCode::BAD_REQUEST, &e)))),
    };
    let Some(core) = shared.core().await else {
        return Ok(Response::new(encode(&refusal(StatusCode::UNAUTHORIZED, "This app isn't signed in."))));
    };
    let kind = content_type.as_deref();
    let answer = if path == BATCH {
        batch(&core, kind, body).await
    } else if method == Method::GET {
        read(&core, &path, kind, body).await
    } else if let Some(op) = Op::asked(&method, &path, &body) {
        change(&core, op, (method, &path, kind, body)).await
    } else {
        send(&core, (method, &path, kind, body)).await
    };
    Ok(Response::new(encode(&answer)))
}

/// A request of the page: method, path, content type and body.
type Sent<'a> = (Method, &'a str, Option<&'a str>, Vec<u8>);

/// A read: the server's answer, or the mirror's when the server is slow or away.
async fn read(core: &Core, path: &str, kind: Option<&str>, body: Vec<u8>) -> RawAnswer {
    let asked = core.session.client.api().raw(Method::GET, path, kind, body);
    match within_grace(asked, stays(path), async || mirrored(core, path).await).await {
        First::Mirror(answer) => answer,
        // A proxy in front answering for a server that is down counts as no answer; the server's
        // own 502 (its `{"error": …}`, e.g. a provider that failed) is an answer.
        First::Server(Ok(answer)) if nobody_there(&answer) => offline(core, path).await,
        First::Server(Ok(answer)) => heard(core, path, answer),
        First::Server(Err(e)) if lost(&e, path) => offline(core, path).await,
        First::Server(Err(e)) => refusal(StatusCode::BAD_GATEWAY, &e.to_string()),
    }
}

/// A change that can't wait for the server.
async fn send(core: &Core, (method, path, kind, body): Sent<'_>) -> RawAnswer {
    // By the core: one the server never heard of is deleted here alone, and nothing that waits for it is sent after.
    if method == Method::DELETE
        && let Some(Ok(id)) = path.strip_prefix("/api/playlists/").map(str::parse)
    {
        return match core.session.client.delete_playlist(id).await {
            Ok(()) => RawAnswer { status: StatusCode::NO_CONTENT, content_type: None, body: Vec::new() },
            Err(SyncError::Api(Failure::Status { status, message, .. })) => refusal(status, &message),
            Err(SyncError::Api(e)) if lost(&e, path) => unreachable(),
            Err(SyncError::Api(e)) => refusal(StatusCode::BAD_GATEWAY, &e.to_string()),
            Err(SyncError::Mirror(e)) => failed(&e),
        };
    }
    match core.session.client.api().raw(method, path, kind, body).await {
        Ok(answer) => heard(core, path, answer),
        Err(e) if lost(&e, path) => unreachable(),
        Err(e) => refusal(StatusCode::BAD_GATEWAY, &e.to_string()),
    }
}

/// `answer`, kept when it is a song's words.
fn heard(core: &Core, path: &str, answer: RawAnswer) -> RawAnswer {
    if answer.status.is_success() {
        core.session.lyrics.heard(path, &answer.body);
    }
    answer
}

/// Whether `e` says that the server can't be reached.
fn lost(e: &Failure, path: &str) -> bool {
    let lost = matches!(e, Failure::Unreachable(_) | Failure::Away(_));
    if lost {
        tracing::debug!(%path, error = %e, "the server can't be reached");
    }
    lost
}

/// The request's body. Android's web view can't hand bytes over: there Tauri sends them as a list of
/// numbers. Read as empty until 0.0.3, so nothing with a body reached the server from a phone: no
/// song found in a search, no love, no playlist edit, and every batch of reads fell apart into single ones.
fn bytes_of(body: &InvokeBody) -> Result<Vec<u8>, String> {
    match body {
        InvokeBody::Raw(bytes) => Ok(bytes.clone()),
        InvokeBody::Json(serde_json::Value::Null) => Ok(Vec::new()),
        InvokeBody::Json(list) => {
            serde_json::from_value(list.clone()).map_err(|e| format!("the app got a body it can't read: {e}"))
        }
    }
}

/// How long a read waits for the server before the mirror's answer is shown.
const GRACE: Duration = Duration::from_millis(400);

enum First {
    Server(Result<RawAnswer, Failure>),
    Mirror(RawAnswer),
}

/// The server's answer when it comes within [`GRACE`]; else `mirror`'s, or the server's after all
/// when the mirror has none. `race`: whether the mirror may answer at all (never for a change).
async fn within_grace(
    server: impl Future<Output = Result<RawAnswer, Failure>>,
    race: bool,
    mirror: impl AsyncFnOnce() -> Option<RawAnswer>,
) -> First {
    let mut server = std::pin::pin!(server);
    if race {
        match tokio::time::timeout(GRACE, &mut server).await {
            Ok(answer) => return First::Server(answer),
            Err(_) => {
                if let Some(answer) = mirror().await {
                    return First::Mirror(answer);
                }
            }
        }
    }
    First::Server(server.await)
}

/// Whether the mirror's copy of `path` may be shown for the server's: one thing of the library, or
/// the album list. Not the marks and playlists, which would show an edit made a moment ago undone,
/// nor the artist list, whose pictures the mirror doesn't have, nor lyrics, which may have been corrected.
fn stays(path: &str) -> bool {
    let path = path.split('?').next().unwrap_or(path).trim_start_matches('/');
    let Some(rest) = path.strip_prefix("api/library/") else { return false };
    rest == "albums" || (rest.contains('/') && !lyrics::is_asked(path))
}

/// The mirror's answer, when it holds what `path` asks for.
async fn mirrored(core: &Core, path: &str) -> Option<RawAnswer> {
    // A copy still being made would be a page with half its songs.
    let whole = core.session.client.reads().state().await.is_ok_and(|s| s.cursor.is_some());
    if !whole {
        return None;
    }
    Some(offline(core, path).await).filter(|a| a.status == StatusCode::OK)
}

/// Many reads in one request (docs/design/API.md).
const BATCH: &str = "/api/batch";

async fn batch(core: &Core, kind: Option<&str>, body: Vec<u8>) -> RawAnswer {
    let paths = serde_json::from_slice::<Batch>(&body).map(|b| b.get).unwrap_or_default();
    let asked = core.session.client.api().raw(Method::POST, BATCH, kind, body.clone());
    // The mirror's only when it holds every part: a page isn't drawn half from each.
    let all = async || {
        let mut answers = Vec::with_capacity(paths.len());
        for path in &paths {
            answers.push(mirrored(core, path).await?);
        }
        Some(lines(answers))
    };
    let asked = match within_grace(asked, !paths.is_empty() && paths.iter().all(|p| stays(p)), all).await {
        First::Server(answer) => answer,
        First::Mirror(answer) => return answer,
    };
    match asked {
        Ok(a) if nobody_there(&a) => {}
        Ok(answer) => return answer,
        Err(e) if lost(&e, BATCH) => {}
        Err(e) => return refusal(StatusCode::BAD_GATEWAY, &e.to_string()),
    }
    if paths.is_empty() {
        return refusal(StatusCode::BAD_REQUEST, "not a batch");
    }
    let mut answers = Vec::with_capacity(paths.len());
    for path in &paths {
        answers.push(offline(core, path).await);
    }
    lines(answers)
}

/// The answers of a batch, as the server writes them.
fn lines(answers: Vec<RawAnswer>) -> RawAnswer {
    let mut lines = Vec::new();
    for (i, one) in answers.into_iter().enumerate() {
        lines.extend(format!("{{\"i\":{i},\"status\":{},\"body\":", one.status.as_u16()).into_bytes());
        lines.extend(if one.body.is_empty() { b"null".to_vec() } else { one.body });
        lines.extend(b"}\n");
    }
    RawAnswer { status: StatusCode::OK, content_type: Some("application/x-ndjson".into()), body: lines }
}

/// A change that can wait: sent now, or queued when the server can't be reached. With others still
/// waiting it joins them, so an older change never lands on top of a newer one.
async fn change(core: &Core, op: Op, (method, path, kind, body): Sent<'_>) -> RawAnswer {
    let client = &core.session.client;
    let waiting = match client.writes().pending().await {
        Ok(ops) => !ops.is_empty(),
        Err(e) => return failed(&e),
    };
    if !waiting && client.api().line().away().is_none() {
        match client.api().raw(method, path, kind, with_ids(&op).unwrap_or(body)).await {
            Ok(a) if nobody_there(&a) => {}
            Ok(answer) => return answer,
            Err(e) if lost(&e, path) => {}
            Err(e) => return refusal(StatusCode::BAD_GATEWAY, &e.to_string()),
        }
    }
    queue(core, op).await
}

/// The new ids go along: an add whose answer was lost is the same add when it is sent again.
fn with_ids(op: &Op) -> Option<Vec<u8>> {
    let body = match op {
        Op::AddEntries { recordings, ids, .. } => serde_json::json!({ "recordings": recordings, "ids": ids }),
        Op::CreatePlaylist { playlist, name } => serde_json::json!({ "id": playlist, "name": name }),
        _ => return None,
    };
    Some(body.to_string().into_bytes())
}

/// Keep `op` for when the server is back.
async fn queue(core: &Core, op: Op) -> RawAnswer {
    let client = &core.session.client;
    let made = if let Op::CreatePlaylist { playlist, .. } = &op { Some(*playlist) } else { None };
    if let Err(e) = client.write(op).await {
        return failed(&e);
    }
    let mut body = br#"{"queued":true}"#.to_vec();
    if let Some(id) = made {
        // The page goes on with the playlist it made.
        match client.reads().playlist(id).await.map(|p| serde_json::to_vec(&p.playlist)) {
            Ok(Ok(p)) => body = p,
            Ok(Err(e)) => return failed(&e),
            Err(e) => return failed(&e),
        }
    }
    RawAnswer { status: StatusCode::ACCEPTED, content_type: Some("application/json".into()), body }
}

fn failed(e: &dyn std::fmt::Display) -> RawAnswer {
    refusal(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string())
}

/// Whether a proxy answered for a server that is down, and not the server itself.
fn nobody_there(answer: &RawAnswer) -> bool {
    line::stranger(answer.status, answer.content_type.as_deref(), &answer.body).is_some()
}

/// Without the server: the mirror answers what it holds, as the server would.
async fn offline(core: &Core, path: &str) -> RawAnswer {
    if lyrics::is_asked(path) {
        return match core.session.lyrics.answer(path) {
            Some(body) => RawAnswer { status: StatusCode::OK, content_type: Some("application/json".into()), body },
            None => refusal(StatusCode::SERVICE_UNAVAILABLE, "The words of this song aren't on this device yet."),
        };
    }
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
    fn a_body_arrives_from_android_too() {
        let sent = br#"{"hit":"abc"}"#.to_vec();
        let numbers = serde_json::to_value(&sent).unwrap();
        assert_eq!(bytes_of(&InvokeBody::Json(numbers)).unwrap(), sent);
        assert_eq!(bytes_of(&InvokeBody::Raw(sent.clone())).unwrap(), sent);
        assert_eq!(bytes_of(&InvokeBody::Json(serde_json::json!([]))).unwrap(), Vec::<u8>::new());
        assert!(bytes_of(&InvokeBody::Json(serde_json::json!({"a": 1}))).is_err());
    }

    #[test]
    fn only_the_librarys_own_pages_come_from_the_mirror_while_the_server_is_slow() {
        assert!(stays("/api/library/albums/x"));
        assert!(stays("/api/library/albums?order=newest"));
        assert!(!stays("/api/library/artists?limit=50"));
        assert!(!stays("/api/likes"));
        assert!(!stays("/api/library/recordings/00000000-0000-4000-8000-000000000001/lyrics"));
        assert!(!stays("/api/playlists/x"));
    }

    #[tokio::test(start_paused = true)]
    async fn the_mirror_answers_a_slow_server_and_never_a_quick_one() {
        let server = async |ms| {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            Ok(answer(200, "server"))
        };
        let mirror = async || Some(answer(200, "mirror"));
        assert!(matches!(within_grace(server(50), true, mirror).await, First::Server(_)));
        assert!(matches!(within_grace(server(5_000), true, mirror).await, First::Mirror(_)));
        assert!(matches!(within_grace(server(5_000), true, async || None).await, First::Server(_)));
        assert!(matches!(within_grace(server(5_000), false, mirror).await, First::Server(_)));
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
