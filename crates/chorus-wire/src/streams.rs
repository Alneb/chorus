//! Stream progress (`GET /api/streams`, DISCOVERY.md §7): what each playing stream is doing
//! right now — resolving at its provider, fetching its bytes, or why it failed.

use chorus_domain::id::TrackUid;
use serde::{Deserialize, Serialize};

/// Where a stream is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum StreamPhaseDto {
    /// Asking the provider where the audio is.
    Resolving,
    /// The audio is coming (`bytes` of `total` when known).
    Fetching,
    /// It couldn't play; `reason` says why.
    Failed,
}

/// One stream on the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct StreamActivityDto {
    pub track: TrackUid,
    pub phase: StreamPhaseDto,
    /// Bytes fetched so far (of this response or the stream).
    pub bytes: u64,
    /// The whole stream's length, when the provider said it.
    pub total: Option<u64>,
    /// Why it failed (kept briefly so a player that saw the error can read it).
    pub reason: Option<String>,
}

/// `GET /api/streams`: the streams running now and recent failures.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct StreamsDto {
    pub items: Vec<StreamActivityDto>,
}
