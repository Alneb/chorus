//! Raw play events (`POST /api/plays`) and the listens they count (`/api/listens`).

use chorus_domain::id::{ListenUid, RecordingUid, TrackUid};
use chorus_domain::listen::{OriginKind, PlayEventKind};
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

use crate::library::{AlbumDto, TrackDto};

/// One raw event of one play.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlayEventIn {
    /// The play (one playthrough of one track), a UUID the client mints when the track starts.
    pub play: String,
    /// The track being played; the same for every event of a play.
    pub track: TrackUid,
    /// The client's counter within the play, from 0. Events are ordered by it.
    pub seq: u32,
    /// When it happened, by the client's clock (Unix ms).
    pub at: UnixMs,
    pub event: PlayEventKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlayEventsIn {
    pub events: Vec<PlayEventIn>,
}

/// What one play is worth after this batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlayOut {
    pub play: String,
    /// Time actually heard (seeks and pauses excluded, capped by wall time).
    pub heard_ms: u64,
    pub ended: bool,
    /// Listens this play has produced in all (more than one for a looped track).
    pub listens_total: u32,
    /// Listens this batch created.
    pub new_listens: Vec<ListenUid>,
    /// Events that were new (the rest had been sent before).
    pub new_events: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlayEventsOut {
    pub plays: Vec<PlayOut>,
}

/// One listen as clients see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ListenDto {
    pub id: ListenUid,
    pub at: UnixMs,
    pub artist: String,
    pub title: String,
    pub release: Option<String>,
    pub origin: OriginKind,
    /// The library recording its text is linked to, if any.
    pub recording: Option<RecordingUid>,
    /// Its text key: every listen with this key follows one link (`/api/listens/links/{key}`).
    pub key: String,
}

/// An album the user played, and how often.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct HeardAlbum {
    pub album: AlbumDto,
    /// Listens of its songs in the time asked for.
    pub plays: u32,
    pub last_at: UnixMs,
}

/// A song the user played, and how often.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct HeardSong {
    pub track: TrackDto,
    pub plays: u32,
    pub last_at: UnixMs,
}
