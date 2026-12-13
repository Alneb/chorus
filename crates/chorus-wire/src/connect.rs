//! Chorus Connect's messages on the event socket (CONNECT.md). The live state machine that
//! sends and receives them is chorus-services' `connect::Hub`.

use chorus_domain::id::DeviceUid;
use chorus_domain::queue::EntryId;
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

/// A connection's id, unique for the server's lifetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(transparent)]
pub struct EndpointId(pub u64);

/// Remote control a client may send to another endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Remote {
    Play,
    Pause,
    Seek {
        position_ms: u64,
    },
    Next,
    Previous,
    /// 0–100.
    Volume {
        percent: u8,
    },
}

/// What an endpoint is told to do: relayed remote control, or a handoff. `Start` and `Stop`
/// exist only in [`Handoff`]: they come from a transfer, which only the server performs, so a
/// client can't forge them (the type it may send, [`Remote`], has no such variants).
///
/// Untagged over two `kind`-tagged enums, so the wire is flat (`{"kind":"pause"}`,
/// `{"kind":"stop"}`). A tagged `Remote(Remote)` variant would write `kind` twice
/// (`{"kind":"remote","kind":"pause"}`), and an untagged *variant* inside a tagged enum is
/// mis-described by the OpenAPI derive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(untagged)]
pub enum Command {
    Handoff(Handoff),
    Remote(Remote),
}

/// The server moving playback between endpoints (see [`Command`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Handoff {
    /// Become the player: load the queue's current entry at `position_ms`, then play or stay paused.
    Start { position_ms: u64, play: bool },
    /// Another endpoint took over: stop, and become a remote.
    Stop,
}

/// Client → server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    /// Show this connection in the device picker.
    Announce { name: String, can_play: bool },
    /// The sender's playback state. From the active endpoint it is the player's state; from
    /// another endpoint `playing: true` means the user pressed play there: it takes over.
    State { playing: bool, position_ms: u64, entry: Option<EntryId> },
    /// Remote control. `target: None` means the active endpoint.
    Command { target: Option<EndpointId>, command: Remote },
    /// Move playback to `to` (the device picker).
    Transfer { to: EndpointId, play: bool },
}

/// One endpoint as the picker shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EndpointView {
    pub id: EndpointId,
    pub name: String,
    /// The registered device behind it (`None` for a browser session).
    pub device: Option<DeviceUid>,
    pub can_play: bool,
}

/// The player as everyone sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlayerView {
    pub active: Option<EndpointId>,
    pub playing: bool,
    /// Position when the state was reported, at `at`. Extrapolate while playing.
    pub position_ms: u64,
    pub at: Option<UnixMs>,
    pub entry: Option<EntryId>,
}

/// Server → client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ConnectOut {
    /// Sent first on every connection: who you are.
    Welcome {
        endpoint: EndpointId,
    },
    Devices {
        endpoints: Vec<EndpointView>,
    },
    Player(PlayerView),
    Command {
        from: EndpointId,
        command: Command,
    },
}
