//! What a row that names a song is (docs/REFACTOR-one-catalogue.md §4): a listen, a playlist line
//! or a like says a title and an artist; this says which song chorus takes it for, so every list
//! renders one kind of row, whatever holds the song (a file here, a stream) or how sure chorus is.

use chorus_domain::id::RecordingUid;
use chorus_domain::link::StreamLookup;
use serde::{Deserialize, Serialize};

use crate::discover::RemoteHitDto;
use crate::library::TrackDto;

/// Which song a named row is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SongIs {
    /// chorus knows the song, and `track` plays it (a file here, or a stream: `track.streamed`).
    Sure { track: Box<TrackDto> },
    /// Nobody is sure: `track` is the best guess, and plays; show a "?" that opens `others`, the
    /// rows it was chosen from, the guess first (one is taken with `/api/discover/materialise`, then
    /// linked or matched). A guess never counts in statistics or at the scrobble services.
    Guess { track: Box<TrackDto>, others: Vec<RemoteHitDto> },
    /// chorus knows the song, and nothing plays it now (its file went, no stream is kept).
    Silent { recording: RecordingUid },
    /// Not known yet; looked up when somebody plays it, and in the background. `lookup` is how the
    /// last try ended; absent while never tried.
    Unknown {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lookup: Option<StreamLookup>,
    },
}

impl SongIs {
    /// The track that plays it, sure or a guess.
    pub fn track(&self) -> Option<&TrackDto> {
        match self {
            Self::Sure { track } | Self::Guess { track, .. } => Some(track),
            Self::Silent { .. } | Self::Unknown { .. } => None,
        }
    }
}

impl Default for SongIs {
    /// What a server before the field said nothing about.
    fn default() -> Self {
        Self::Unknown { lookup: None }
    }
}
