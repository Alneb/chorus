//! Likes (`/api/likes`) and deleting listens.

use chorus_domain::id::{ListenUid, RecordingUid};
use chorus_domain::like::Feeling;
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

use crate::song::SongIs;

/// One like as clients see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LikeDto {
    pub feeling: Feeling,
    /// The library recording, when chorus has the track.
    pub recording: Option<RecordingUid>,
    /// What the like was made with (always there unless it came as a bare MBID).
    pub artist: Option<String>,
    pub title: Option<String>,
    pub release: Option<String>,
    pub recording_mbid: Option<String>,
    pub updated_at: UnixMs,
    /// The song, as every list shows it (a like by text only is `unknown`).
    #[serde(default)]
    pub song: SongIs,
}

impl LikeDto {
    /// Without its song (`GET /api/likes?brief=true`).
    #[must_use]
    pub fn brief(self) -> Self {
        Self { song: SongIs::default(), ..self }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LikeIn {
    pub feeling: Feeling,
}

/// What setting a like did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LikeOut {
    pub recording: RecordingUid,
    pub before: Option<Feeling>,
    /// The feeling now (`null`: none).
    pub feeling: Option<Feeling>,
    /// False when it was already so: nothing was synced or sent to the services.
    pub changed: bool,
}

/// What deleting a listen did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ListenDeleted {
    pub id: ListenUid,
    /// Accounts asked to delete it too (in the background, retried like any delivery).
    pub deleting_at: Vec<crate::sinks::AccountAt>,
    /// Accounts that had it and can't delete it (Last.fm's protocol): the listen stays there.
    pub kept_at: Vec<crate::sinks::AccountAt>,
}
