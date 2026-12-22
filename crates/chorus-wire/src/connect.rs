//! Chorus Connect's messages on the event socket (CONNECT.md). The live state machine that
//! sends and receives them is chorus-services' `connect::Hub`.

use chorus_domain::id::DeviceUid;
use chorus_domain::queue::EntryId;
use chorus_domain::time::{Speed, UnixMs};
use serde::{Deserialize, Serialize};

use crate::queue::QueueDto;

/// A connection's id, unique for the server's lifetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(transparent)]
pub struct EndpointId(pub u64);

/// Which turn at being the player a message belongs to. It grows with every handoff, so a report
/// or an answer from before the last one is recognised and ignored (CONNECT.md §Session).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(transparent)]
pub struct Epoch(pub u64);

/// A running client's own name for itself, made up when it starts. A client that reconnects
/// announces the same one, and is the same device with the same [`EndpointId`] again.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(transparent)]
pub struct InstanceId(pub String);

/// Remote control a client may send to another endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Remote {
    Play,
    /// Play this entry of the queue from its start: it was just made the current one. A player whose queue has
    /// another one reads the queue again.
    PlayEntry {
        entry: EntryId,
    },
    Pause,
    Seek {
        position_ms: u64,
        /// The song it is meant for: a player that went on to another one leaves it alone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entry: Option<EntryId>,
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
    /// Become the player: answer [`ClientMsg::Ack`] at once, load the queue's current entry at
    /// `position_ms`, then play or stay paused.
    Start {
        #[serde(default)]
        epoch: Epoch,
        position_ms: u64,
        play: bool,
    },
    /// Another endpoint is the player since `epoch`: stop, and become a remote.
    Stop {
        #[serde(default)]
        epoch: Epoch,
    },
}

/// Client → server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    /// Show this connection in the device picker. Without an `instance` (a client from before
    /// session 020) every connection is a new device.
    Announce {
        name: String,
        can_play: bool,
        #[serde(default)]
        instance: Option<InstanceId>,
    },
    /// The player's report, in the turn it was given (`epoch`). One from an earlier turn changes
    /// nothing. Without an `epoch` (a client from before session 020) `playing: true` takes over.
    State {
        #[serde(default)]
        epoch: Option<Epoch>,
        playing: bool,
        position_ms: u64,
        entry: Option<EntryId>,
        /// 0–100.
        #[serde(default)]
        volume: Option<u8>,
        /// In percent: how fast the position moves on until the next report.
        #[serde(default)]
        speed: Speed,
    },
    /// The user pressed play here: the sender is the player from now on.
    Claim {
        position_ms: u64,
        entry: Option<EntryId>,
        #[serde(default)]
        speed: Speed,
    },
    /// A `start` arrived and is being carried out: the old player may stop.
    Ack { epoch: Epoch },
    /// The player, in its turn, can't play the song: nothing sounds. Playback that was just handed to it goes back
    /// to where it was.
    CouldNotPlay { epoch: Epoch, why: String },
    /// For the server's log only: something went wrong here that nobody sees from outside, such as a long silence
    /// between two songs.
    Trouble { what: String },
    /// Remote control. `target: None` means the active endpoint.
    Command { target: Option<EndpointId>, command: Remote },
    /// Move playback to `to` (the device picker).
    Transfer {
        to: EndpointId,
        play: bool,
        /// Where to start when nothing plays anywhere: the position the sender shows.
        #[serde(default)]
        position_ms: Option<u64>,
    },
}

/// Whether an endpoint can be reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Presence {
    #[default]
    Online,
    /// Its connection broke a moment ago; it is kept for a while in case it comes back.
    Reconnecting,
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
    #[serde(default)]
    pub presence: Presence,
}

/// The player as everyone sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlayerView {
    pub active: Option<EndpointId>,
    pub playing: bool,
    /// Position at `at`, the moment this was sent: extrapolate from its arrival while playing
    /// (the two clocks may disagree, so don't subtract `at`).
    pub position_ms: u64,
    pub at: Option<UnixMs>,
    pub entry: Option<EntryId>,
    /// The active endpoint's turn: what it puts in its reports.
    #[serde(default)]
    pub epoch: Epoch,
    /// A handoff waits for this endpoint to answer; until then `active` plays on.
    #[serde(default)]
    pub moving_to: Option<EndpointId>,
    /// The player's volume, 0–100, once it said.
    #[serde(default)]
    pub volume: Option<u8>,
    /// In percent: how fast the position moves on while playing.
    #[serde(default)]
    pub speed: Speed,
}

/// Something that happened to the session that the user should hear about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConnectFailure {
    /// The device picked didn't answer; playback stayed where it was.
    NoAnswer { device: String },
    /// The player's connection broke and it didn't come back.
    PlayerLost { device: String },
    /// The player couldn't play the song. `back` is the device the music returned to, when it had just come from
    /// there.
    CouldNotPlay { device: String, why: String, back: Option<String> },
}

impl std::fmt::Display for ConnectFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoAnswer { device } => write!(f, "{device} didn't answer, so playback stayed where it was."),
            Self::PlayerLost { device } => write!(f, "{device} lost its connection."),
            Self::CouldNotPlay { device, why, back } => {
                write!(f, "{device} couldn't play this: {}.", why.trim_end_matches('.'))?;
                back.as_ref().map_or(Ok(()), |back| write!(f, " The music is back on {back}."))
            }
        }
    }
}

/// Server → client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ConnectOut {
    /// Who you are: first on every connection, and again after an `announce` that named an
    /// instance the server knows (the id it had before).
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
    Failed {
        failure: ConnectFailure,
    },
    /// The queue as an edit just left it, so nobody has to ask for it. A long one isn't sent: who needs it reads
    /// `GET /api/queue`, told by `changed` as before.
    Queue {
        queue: Box<QueueDto>,
    },
}
