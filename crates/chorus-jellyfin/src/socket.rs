//! `/socket`: Jellyfin's event socket. chorus keeps it open and answers its keep-alives, so apps
//! don't take the server for gone; telling an app what to do through it waits for Chorus Connect
//! to know these apps (JELLYFIN.md §Left).

use axum::extract::FromRequestParts;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::{IntoResponse, Response};
use tokio::time::{Duration, timeout};

use crate::request::{Call, Refused};

/// The app must be heard from at least this often, or the socket is closed. It is told half.
const SILENCE: Duration = Duration::from_secs(120);

pub(crate) async fn open(mut call: Call) -> Result<Response, Refused> {
    let upgrade = WebSocketUpgrade::from_request_parts(&mut call.parts, &()).await;
    match upgrade {
        Ok(u) => Ok(u.max_message_size(64 << 10).on_upgrade(keep)),
        Err(e) => Ok(e.into_response()),
    }
}

async fn keep(mut socket: WebSocket) {
    let say = |kind: &str, data: u64| Message::text(format!(r#"{{"MessageType":"{kind}","Data":{data}}}"#));
    if socket.send(say("ForceKeepAlive", SILENCE.as_secs() / 2)).await.is_err() {
        return;
    }
    while let Ok(Some(Ok(message))) = timeout(SILENCE, socket.recv()).await {
        let asks = matches!(&message, Message::Text(t) if t.contains("KeepAlive"));
        if matches!(message, Message::Close(_)) || (asks && socket.send(say("KeepAlive", 0)).await.is_err()) {
            return;
        }
    }
}
