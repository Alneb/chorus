//! The `/api/events` socket: opening it, and putting a message on it.

use chorus_wire::connect::ClientMsg;
use futures_util::SinkExt;
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;

use super::view::Ask;
use super::{ANSWER_WITHIN, Ended, Link, OPEN_WITHIN};
use crate::api::Api;

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Open the socket. Somebody looking again while that takes long has it started over: the try before may
/// hang on a network that is gone.
pub(super) async fn opening(link: &mut Link, asks: &mut mpsc::Receiver<Ask>) -> Result<Socket, Ended> {
    let api = link.parts.api.clone();
    let mut opening = std::pin::pin!(timeout(OPEN_WITHIN, open(&api)));
    let begun = Instant::now();
    loop {
        tokio::select! {
            opened = &mut opening => {
                return Ok(opened.map_err(|_| Ended::Lost("the server didn't answer".into()))??);
            }
            ask = asks.recv() => match ask.ok_or(Ended::Gone)? {
                Ask::Awake if begun.elapsed() > ANSWER_WITHIN => return Err(Ended::Dead),
                Ask::Awake => {}
                other => link.early.push(other),
            }
        }
    }
}

async fn open(api: &Api) -> Result<Socket, String> {
    api.line().open().map_err(|e| e.to_string())?;
    let (url, auth) = api.events().map_err(|e| e.to_string())?;
    let mut req = url.as_str().into_client_request().map_err(|e| e.to_string())?;
    let auth = HeaderValue::from_str(&auth).map_err(|_| "the API key is not a valid header value".to_owned())?;
    req.headers_mut().insert("authorization", auth);
    if let Some(gate) = api.gate() {
        gate.put(req.headers_mut());
    }
    let (socket, _) = tokio_tungstenite::connect_async(req).await.map_err(|e| e.to_string())?;
    Ok(socket)
}

pub(super) fn frame(msg: &ClientMsg) -> Message {
    // Our own enum of numbers and strings: it always serialises.
    Message::text(serde_json::to_string(msg).unwrap_or_default())
}

pub(super) async fn send(
    tx: &mut futures_util::stream::SplitSink<Socket, Message>,
    msg: Message,
) -> Result<(), String> {
    match timeout(OPEN_WITHIN, tx.send(msg)).await {
        Ok(sent) => sent.map_err(|e| e.to_string()),
        Err(_) => Err("the server takes nothing".into()),
    }
}
