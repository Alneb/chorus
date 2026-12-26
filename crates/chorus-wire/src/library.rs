//! Browse and search (`/api/library/*`). Entities are named by their public uuids, typed per
//! entity (`ArtistUid`, `TrackUid`…) and described as distinct named schemas; a merged-away uuid
//! answers 308 with the survivor. `stream_url` and
//! `cover_url` are relative, signed and short-lived: a client never stores them.

use chorus_domain::audio::Codec;
use chorus_domain::id::{ArtistUid, RecordingUid, ReleaseUid, TrackUid};
use chorus_domain::loudness::Loudness;
use chorus_domain::shuffle::{Algorithm, Seed};
use chorus_domain::skip::{SkipKind, SkipSegment};
use chorus_domain::stream::ProviderId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ArtistDto {
    pub id: ArtistUid,
    pub name: String,
    pub album_count: u32,
    /// Signed: their portrait, else the cover of one of their albums. `None` when there is neither (or the caller lacks the `stream` scope).
    #[serde(default)]
    pub picture_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AlbumDto {
    pub id: ReleaseUid,
    pub name: String,
    /// The credit as it reads ("Metric feat. Brie Larson").
    pub artist: String,
    pub artist_id: Option<ArtistUid>,
    pub year: Option<i32>,
    pub track_count: u32,
    pub duration_ms: u64,
    /// Signed; `None` when the caller lacks the `stream` scope.
    pub cover_url: Option<String>,
    /// How many of its songs the server has as files; only the library's list of albums says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<u32>,
}

/// One of several artists of a song, by their main name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SongArtistDto {
    pub id: ArtistUid,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TrackDto {
    pub id: TrackUid,
    /// The recording this track is an appearance of: likes and listens name recordings, and so
    /// do the `recording`/`assets` sync changes (client-core maps them to tracks with it).
    pub recording: RecordingUid,
    pub title: String,
    pub artist: String,
    pub artist_id: Option<ArtistUid>,
    /// Everybody credited, the main artist first; absent when that is `artist` alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artists: Vec<SongArtistDto>,
    pub album: String,
    pub album_id: ReleaseUid,
    pub disc: Option<u32>,
    pub number: Option<u32>,
    pub year: Option<i32>,
    pub duration_ms: Option<u64>,
    /// Codec of what plays by default.
    pub codec: Codec,
    /// Whether `codec` was read from what plays. `false`: a stream that never played, whose codec
    /// is its provider's usual one (a guess), so a client should not state it as fact.
    #[serde(default = "codec_known")]
    pub codec_known: bool,
    /// What plays is marked as explicit, by its service or its file's tags [G-307]. `false`: nobody says so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub explicit: bool,
    pub bitrate_kbps: Option<u32>,
    /// The provider it streams from; absent when a file here plays. Only such a track may have
    /// parts to skip (`GET /api/library/tracks/{id}/skips`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streamed: Option<ProviderId>,
    /// The provider that has it too, when a file here plays [G-396].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub also_streams: Option<ProviderId>,
    /// How loud it and its album are, once the server measured them: the player levels with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loudness: Option<Loudness>,
    /// Its album's cover, signed; `None` without `stream` (or from a server before session 017).
    #[serde(default)]
    pub cover_url: Option<String>,
    /// Signed; append `&format=opus&max_kbps=96` to ask for a transcode. `None` without `stream`.
    pub stream_url: Option<String>,
}

/// An older server's track has a codec it read (every file, and a stream once played).
const fn codec_known() -> bool {
    true
}

/// How loud a song is along its length [G-344].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct WaveformDto {
    /// 200 levels of 0–100, relative to the loudest part; empty when there is nothing to draw.
    pub levels: Vec<u8>,
    /// There will be some once the stream was fetched whole, which playing it through the server does: ask again.
    #[serde(default)]
    pub coming: bool,
}

/// The request header of an app that asks YouTube for its streams by itself: the server then resolves none
/// of those ahead for it (docs/design/CLIENT-LOOKUPS.md).
pub const LOOKS_UP_HEADER: &str = "x-chorus-looks-up";

/// How an app gets a track's audio without the server [G-450]: a YouTube video and how to ask for it, or an address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LookUpDto {
    /// `null`, with no `sound` either: ask the server for the stream, as for any track.
    pub video: Option<String>,
    /// Where Bandcamp keeps the audio, good for a while and for whoever asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<String>,
    /// Who to say one is, best first. The running yt-dlp's own words, so they change with it.
    pub clients: Vec<LookUpClientDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LookUpClientDto {
    /// The `X-YouTube-Client-Name` header.
    pub name_id: u32,
    pub host: String,
    /// The request's `context`, sent as it is.
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub context: serde_json::Value,
    /// The request's `params`, for a client that wants one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<String>,
}

/// A part of a stream that isn't the music: players jump over it [G-256].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SkipDto {
    pub start_ms: u64,
    pub end_ms: u64,
    pub kind: SkipKind,
}

impl From<SkipSegment> for SkipDto {
    fn from(s: SkipSegment) -> Self {
        let SkipSegment { start_ms, end_ms, kind } = s;
        Self { start_ms, end_ms, kind }
    }
}

impl From<SkipDto> for SkipSegment {
    fn from(s: SkipDto) -> Self {
        let SkipDto { start_ms, end_ms, kind } = s;
        Self { start_ms, end_ms, kind }
    }
}

/// A random mix (`GET /api/library/random-tracks`) [G-246]: the tracks, and the shuffler and
/// seed that picked them (send the seed back to get the same mix while the library is unchanged).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RandomTracks {
    pub algorithm: Algorithm,
    pub seed: Seed,
    pub items: Vec<TrackDto>,
}

/// A mix around one item (`GET /api/library/mix-around`) [G-248], and the seed that repeats it while the
/// library is unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MixAround {
    pub seed: Seed,
    pub items: Vec<TrackDto>,
}

/// The whole library shuffled (`GET /api/library/shuffled`): like [`RandomTracks`], but only which
/// songs, so that a queue can hold all of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Shuffled {
    pub algorithm: Algorithm,
    pub seed: Seed,
    /// In the order they play; at most as many as a queue holds.
    pub tracks: Vec<TrackUid>,
}

/// A list of the library as ids only (`GET /api/library/track-ids`): what a queue needs of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TrackIds {
    /// At most as many as a queue holds.
    pub tracks: Vec<TrackUid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Page<T> {
    pub items: Vec<T>,
    pub offset: u32,
    pub limit: u32,
    /// Keyset paging only (`after` was given): the `after` of the next page; absent on the last
    /// page. An opaque cursor, not an id. Items are then in storage order, and rows deleted
    /// meanwhile can't make a page skip any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<i64>,
}

/// `GET /api/library/spare`: the lossy files whose song is here in a lossless file too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SparesDto {
    /// How many there are, in the folders not told too.
    pub files: u32,
    /// The room they take.
    pub bytes: u64,
    /// Those that could go whole first, then by the room their files take.
    pub folders: Vec<SpareFolderDto>,
}

/// A folder with files that could go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SpareFolderDto {
    /// Relative to its library folder; empty for that folder itself.
    pub folder: String,
    pub bytes: u64,
    /// Every sound file in it could go.
    pub whole: bool,
    pub files: Vec<SpareFileDto>,
}

/// A lossy file, and the lossless one of the same song.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SpareFileDto {
    /// Its name in the folder.
    pub name: String,
    pub codec: String,
    #[serde(default)]
    pub kbps: Option<u32>,
    pub bytes: u64,
    /// The better file, relative to its library folder.
    pub kept: String,
    pub kept_codec: String,
}

/// `GET /api/library/lossy`: an album that is here in lossy files alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LossyAlbumDto {
    /// By its edition with most files.
    pub album: AlbumDto,
    /// How many of its songs have a file.
    pub songs: u32,
    /// The lowest bitrate among them, where the files say one.
    #[serde(default)]
    pub kbps: Option<u32>,
    /// How often the caller played its songs.
    pub plays: u32,
}

/// `GET /api/library/holes`: an album most of which is here as files, but not all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct HoledAlbumDto {
    pub album: AlbumDto,
    /// How many of its songs have a file.
    pub have: u32,
    /// The songs without one, in the album's order.
    pub holes: Vec<HoleDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct HoleDto {
    pub disc: u32,
    pub number: u32,
    /// Its name, where it is known.
    #[serde(default)]
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ArtistPage {
    pub artist: ArtistDto,
    pub albums: Vec<AlbumDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AlbumPage {
    pub album: AlbumDto,
    pub tracks: Vec<TrackDto>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SearchResult {
    pub artists: Vec<ArtistDto>,
    pub albums: Vec<AlbumDto>,
    pub tracks: Vec<TrackDto>,
    /// Songs of the library with the words in their lyrics, when there are two words or more; none that `tracks` has.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lyrics: Vec<LyricsHitDto>,
    /// Nothing is written as the words were typed: what is here comes close to them.
    #[serde(default)]
    pub guessed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LyricsHitDto {
    pub track: TrackDto,
    /// The line that has most of the words.
    pub line: String,
}
