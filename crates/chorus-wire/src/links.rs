//! How listen texts link to library recordings (`/api/listens/links/*`).

use chorus_domain::id::RecordingUid;
use chorus_domain::link::{LinkMethod, StreamLookup, TextState};
use chorus_domain::matching::MatchQuality;
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

use crate::library::TrackDto;
use crate::song::SongIs;

/// A listen's text as submitted (the newest one with this key).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TextDto {
    pub artist: String,
    pub title: String,
    pub release: Option<String>,
    /// Milliseconds, if the client sent a length.
    pub duration_ms: Option<u64>,
}

/// What MusicBrainz said about a text (only when the server's MusicBrainz lookups are on).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum MusicBrainzDto {
    /// MusicBrainz knows the recording; the library doesn't have it (yet).
    Matched { recording_mbid: String, artist: String, title: String, score: f64, why: String },
    /// Nothing good enough; asked again after `check_again_at`.
    NoMatch { check_again_at: UnixMs },
}

/// An unlinked text and its listens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UnlinkedDto {
    /// The text key (what `PUT /api/listens/links/{key}` takes).
    pub key: String,
    pub text: TextDto,
    pub listens: u64,
    pub first_at: UnixMs,
    pub last_at: UnixMs,
    /// A person unlinked it on purpose: the resolver leaves it alone.
    pub kept_unlinked: bool,
    /// How far chorus is with it.
    pub state: TextState,
    pub musicbrainz: Option<MusicBrainzDto>,
    /// What it plays now: the best guess with the rows to choose from, else that nothing is known.
    #[serde(default)]
    pub song: SongIs,
    /// What the stream providers had for it; absent while nobody asked them yet (the server
    /// does, the most listened first).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streams: Option<StreamLookup>,
}

/// How many of one's scrobbled texts are in each state. They add up to all of them; the look-up is
/// done when `waiting` is 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TextProgressDto {
    pub linked: u64,
    pub waiting: u64,
    pub guessed: u64,
    pub not_found: u64,
    pub failed: u64,
    pub kept: u64,
}

/// A page of unlinked texts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UnlinkedPage {
    /// Texts in the state asked for (all without a song when none was).
    pub total: u64,
    /// All of one's texts, whatever state was asked for.
    pub progress: TextProgressDto,
    pub items: Vec<UnlinkedDto>,
}

/// A link that may be wrong.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SuspectDto {
    pub key: String,
    pub text: TextDto,
    pub listens: u64,
    pub recording: RecordingUid,
    /// The recording's credit and first title, as the library has them.
    pub recording_artist: String,
    pub recording_title: String,
    /// The track that plays it, for its cover, album and length; absent when nothing does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<Box<TrackDto>>,
    pub method: LinkMethod,
    /// The link's stored confidence and reason.
    pub confidence: f64,
    pub why: String,
    /// How the text scores against the recording now (0..1), and why.
    pub score: f64,
    pub quality: Option<MatchQuality>,
    pub score_why: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LinkIn {
    pub recording: RecordingUid,
}

/// What a link or unlink changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LinkOut {
    pub key: String,
    /// The recording now (`null`: unlinked).
    pub recording: Option<RecordingUid>,
    pub before: Option<RecordingUid>,
    /// Listens with the key (each synced as changed).
    pub listens: u64,
    /// Likes that moved with the key.
    pub likes: u64,
}

/// What "resolve now" did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ResolveOut {
    /// Texts and likes the library resolver linked now.
    pub linked: u32,
    /// Whether the MusicBrainz sweep was started too (only when the server has it on; it
    /// works in the background, one request a second).
    pub musicbrainz: bool,
}
