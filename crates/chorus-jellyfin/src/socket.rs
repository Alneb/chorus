//! `/socket`: Jellyfin's event socket. chorus keeps it open and answers its keep-alives, so apps
//! don't take the server for gone, and tells the app through it what somebody pressed for it in Chorus
//! Connect: Jellyfin's `Play`, `Playstate` and `GeneralCommand` messages, as Finamp's PlayOn reads them.

use std::sync::Arc;

use axum::extract::FromRequestParts;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::{IntoResponse, Response};
use chorus_domain::id::DeviceId;
use chorus_services::connect::Remote;
use chorus_services::model::DeviceRow;
use chorus_services::scrobble::apps::{Order, Takes};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::time::{Duration, Instant, sleep_until};

use crate::JellyfinState;
use crate::request::{Call, Refused, field, guid};

/// The app must be heard from at least this often, or the socket is closed. It is told half.
const SILENCE: Duration = Duration::from_secs(120);

pub(crate) async fn open(app: &Arc<JellyfinState>, mut call: Call, device: &DeviceRow) -> Result<Response, Refused> {
    let (user, device) = (device.user.id, device.id);
    let upgrade = WebSocketUpgrade::from_request_parts(&mut call.parts, &()).await;
    match upgrade {
        Ok(u) => {
            let app = app.clone();
            Ok(u.max_message_size(64 << 10).on_upgrade(move |socket| async move {
                let mut orders = app.scrobbles.app_listens(user, device);
                keep(socket, &mut orders).await;
                app.scrobbles.app_left(device, orders);
            }))
        }
        Err(e) => Ok(e.into_response()),
    }
}

async fn keep(mut socket: WebSocket, orders: &mut mpsc::Receiver<Order>) {
    let say = |kind: &str, data: &Value| Message::text(json!({ "MessageType": kind, "Data": data }).to_string());
    if socket.send(say("ForceKeepAlive", &json!(SILENCE.as_secs() / 2))).await.is_err() {
        return;
    }
    let mut until = Instant::now() + SILENCE;
    loop {
        let sent = tokio::select! {
            message = socket.recv() => {
                let Some(Ok(message)) = message else { return };
                until = Instant::now() + SILENCE;
                match message {
                    Message::Close(_) => return,
                    Message::Text(t) if t.contains("KeepAlive") => socket.send(say("KeepAlive", &json!(0))).await,
                    _ => Ok(()),
                }
            }
            order = orders.recv() => {
                // None: the app opened another socket, which is the one that counts.
                let Some(order) = order else { return };
                match told(order) {
                    Some((kind, data)) => socket.send(say(kind, &data)).await,
                    None => Ok(()),
                }
            }
            () = sleep_until(until) => return,
        };
        if sent.is_err() {
            return;
        }
    }
}

/// `order` in Jellyfin's words.
fn told(order: Order) -> Option<(&'static str, Value)> {
    let order = match order {
        Order::Steer(order) => order,
        Order::Play(tracks) => {
            let ids: Vec<String> = tracks.into_iter().map(|t| guid(t.uuid())).collect();
            return Some(("Play", json!({ "PlayCommand": "PlayNow", "ItemIds": ids, "StartIndex": 0 })));
        }
    };
    let state = |command: &str| ("Playstate", json!({ "Command": command }));
    Some(match order {
        Remote::Play => state("Unpause"),
        Remote::Pause => state("Pause"),
        Remote::Next => state("NextTrack"),
        Remote::Previous => state("PreviousTrack"),
        Remote::Seek { position_ms, .. } => {
            ("Playstate", json!({ "Command": "Seek", "SeekPositionTicks": position_ms.saturating_mul(10_000) }))
        }
        // The number as text, as Jellyfin's own server sends every argument.
        Remote::Volume { percent } => {
            ("GeneralCommand", json!({ "Name": "SetVolume", "Arguments": { "Volume": percent.min(100).to_string() } }))
        }
        Remote::PlayEntry { .. } => return None,
    })
}

/// `/Sessions/Capabilities` (in the query) and `/Sessions/Capabilities/Full` (in the body): what the app can be
/// told to do.
pub(crate) fn capabilities(app: &JellyfinState, call: &Call, device: DeviceId) -> Result<(), Refused> {
    let body = call.json()?;
    // Wrapped in one more object by Jellyfin's own older apps.
    let body = field(&body, "Capabilities").unwrap_or(&body);
    let transport = field(body, "SupportsMediaControl").and_then(Value::as_bool);
    let transport = transport.or_else(|| call.flag("supportsmediacontrol")).unwrap_or(false);
    let volume = match field(body, "SupportedCommands") {
        Some(Value::Array(all)) => all.iter().any(|c| c.as_str() == Some("SetVolume")),
        _ => call.list("supportedcommands").contains(&"SetVolume"),
    };
    app.scrobbles.app_takes(device, Takes { transport, volume: transport && volume });
    Ok(())
}
