//! The radio in the queue, and what it has learned of the user (`/api/radio`, `/api/taste`, RADIO.md).

use chorus_domain::id::{ArtistUid, RecordingUid, TrackUid};
use chorus_domain::queue::EntryId;
use chorus_domain::radio::{Controls, Known, RadioFrom, Reason};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// What a radio is around.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RadioOfDto {
    pub kind: RadioFrom,
    /// The song, album, artist, playlist or genre; of a queue that went on, the song it went on from.
    /// Of one through the whole taste, zeros.
    #[cfg_attr(feature = "openapi", schema(value_type = String))]
    pub item: Uuid,
    /// Its name as shown; of a queue that went on, the artist's.
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RadioStart {
    /// A song, album, artist, playlist or genre. Absent: new music, from every side of the caller's taste.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>))]
    pub item: Option<Uuid>,
    /// Instead of `item`, artists who belong together (an area of the map): it begins from some of them, others each
    /// time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artists: Vec<ArtistUid>,
    /// Absent: as the last radio had them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controls: Option<Controls>,
}

/// A radio to play: queue its songs like any mix's, and the server keeps it going.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RadioPlan {
    pub of: RadioOfDto,
    pub controls: Controls,
    /// The first songs.
    pub tracks: Vec<TrackUid>,
}

/// One of its songs that are still to come.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RadioSongDto {
    pub entry: EntryId,
    pub why: Reason,
    pub known: Known,
    /// It stays, whatever is skipped before it.
    pub fixed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RadioDto {
    pub of: RadioOfDto,
    pub controls: Controls,
    pub songs: Vec<RadioSongDto>,
}

/// What the queue is: a radio, or not.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RadioState {
    pub radio: Option<RadioDto>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TasteArtist {
    pub id: ArtistUid,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture_url: Option<String>,
    /// -3 (much less) to 2 (more).
    pub lean: f64,
    /// Songs of theirs heard and skipped, of late.
    pub heard: u32,
    pub skipped: u32,
    /// Set by hand: 1 more, -1 less, 0 as the plays say.
    pub say: i8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TasteGenre {
    pub name: String,
    /// -1 (less) to 1 (more), in the radio that plays.
    pub lean: f64,
    pub heard: u32,
    pub skipped: u32,
    pub say: i8,
}

/// Something the user never wants to hear unasked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum HiddenDto {
    Song { id: RecordingUid, title: String, artist: String },
    Artist { id: ArtistUid, name: String },
}

/// What the plays say of the user's taste, and what they set themselves. `DELETE /api/exclusions/…` brings back
/// what is hidden.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TasteDto {
    /// The most liked first.
    pub artists: Vec<TasteArtist>,
    pub genres: Vec<TasteGenre>,
    pub hidden: Vec<HiddenDto>,
}

/// More (1), less (-1), or as the plays say (0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SayIn {
    pub say: i8,
    /// What was forgotten of the artist's plays counts again.
    #[serde(default)]
    pub recall: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SayGenreIn {
    pub genre: String,
    pub say: i8,
}
