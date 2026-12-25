//! The library as modelled (`/api/library/release-groups`, `/releases`, `/recordings`,
//! `/artists/{id}/profile`; docs/design/API-LIBRARY-MODEL.md): albums with every edition and why
//! one is shown by default, editions with their media and printed tracks, recordings with their
//! copies (the format selector), and artist profiles. The flat album/track lists in
//! [`crate::library`] stay as they are.
//!
//! Credits travel as their parts: the name as printed **and** the artist it links to, with that
//! artist's main name, so a client can render "Metric feat. Brie Larson" and link each name.

use chorus_domain::asset::{CopyKind, CopyMedia, CopyStatus, Provenance, Service};
use chorus_domain::audio::Codec;
use chorus_domain::catalog::{ArtistKind, ArtistRelationKind, CreditRole, DefaultReason, FactSource, SongTie};
use chorus_domain::credit::{AliasKind, AliasSource};
use chorus_domain::id::{ArtistUid, CopyUid, RecordingUid, ReleaseGroupUid, ReleaseUid, TrackUid};
use chorus_domain::release::{MediumFormat, PrimaryType, ReleaseStatus, SecondaryType};
use chorus_domain::stream::ProviderId;
use chorus_domain::title::RecordingVersion;
use serde::{Deserialize, Serialize};

/// `owned` from a server or a mirror page older than the field: everything listed was owned.
pub(crate) const fn yes() -> bool {
    true
}

/// One part of a display credit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreditPartDto {
    pub artist: ArtistUid,
    /// The artist's main name (may differ from how this credit prints it).
    pub name: String,
    /// The name as printed here.
    pub credited_as: String,
    /// Text after this part (" feat. ", " & ", "" for the last).
    pub join: String,
}

/// An album: every edition together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ReleaseGroupDto {
    pub id: ReleaseGroupUid,
    /// The default edition's title.
    pub title: String,
    pub credit: Vec<CreditPartDto>,
    pub primary_type: Option<PrimaryType>,
    pub secondary_types: Vec<SecondaryType>,
    /// The earliest year of its editions.
    pub first_year: Option<i32>,
    /// How many editions the caller sees.
    pub editions: u32,
    /// The edition shown by default (`null` only while a scan hasn't settled it).
    pub default_edition: Option<ReleaseUid>,
    /// Signed cover of the default edition; `None` without the `stream` scope.
    pub cover_url: Option<String>,
    /// A person hid it: only answered to a caller who shows hidden rows (SETTINGS.md).
    #[serde(default)]
    pub hidden: bool,
    /// A file of it is here: the library's lists name it. `false`: only streamed, or its files are gone.
    #[serde(default = "yes")]
    pub owned: bool,
    /// When the library first held it [G-226] (`None` from a server before session 016, or in
    /// a mirror page synced before then).
    #[serde(default)]
    pub added_at: Option<chorus_domain::time::UnixMs>,
    /// The labels it came out on, each spelled the same on every album: `GET /api/labels/albums` lists one's.
    #[serde(default)]
    pub labels: Vec<String>,
}

/// Why the group shows its default edition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DefaultEditionDto {
    /// The stored default (what `default_edition` says).
    pub edition: Option<ReleaseUid>,
    pub reason: DefaultReason,
    /// What the rule picks today: the same as `edition`, except when `reason` is `stale`.
    pub rule_pick: ReleaseUid,
}

/// `GET /api/library/release-groups/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ReleaseGroupPage {
    pub group: ReleaseGroupDto,
    /// Oldest first.
    pub editions: Vec<EditionDto>,
    pub default: DefaultEditionDto,
}

/// What the default-edition rule ranked an edition on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EditionRankDto {
    pub owned_lossless: bool,
    pub present_copies: u32,
    pub tracks: u32,
}

/// One edition (release) of an album.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EditionDto {
    pub id: ReleaseUid,
    pub group: ReleaseGroupUid,
    /// As this edition prints it.
    pub title: String,
    pub credit: Vec<CreditPartDto>,
    /// `YYYY`, `YYYY-MM` or `YYYY-MM-DD`: as precise as the source knows.
    pub date: Option<String>,
    pub status: Option<ReleaseStatus>,
    pub country: Option<String>,
    pub barcode: Option<String>,
    pub packaging: Option<String>,
    /// What tells it apart in the picker ("Deluxe", "2011 remaster").
    pub disambiguation: Option<String>,
    pub mbid: Option<String>,
    pub media: u32,
    pub formats: Vec<MediumFormat>,
    pub rank: EditionRankDto,
    /// Signed; `None` without the `stream` scope.
    pub cover_url: Option<String>,
    /// A person hid it: only answered to a caller who shows hidden rows (SETTINGS.md).
    #[serde(default)]
    pub hidden: bool,
    /// A file of it is here: the library's lists name it. `false`: only streamed, or its files are gone.
    #[serde(default = "yes")]
    pub owned: bool,
}

/// A track as an edition prints it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EditionTrackDto {
    pub id: TrackUid,
    pub recording: RecordingUid,
    pub position: Option<u32>,
    /// As printed: "3", "A1".
    pub number: Option<String>,
    pub title: String,
    pub credit: Vec<CreditPartDto>,
    pub duration_ms: Option<u64>,
    /// Signed `/stream/{track}`; `None` without `stream` or when nothing plays it.
    pub stream_url: Option<String>,
    /// `false`: its file is gone and no stream of it is known.
    #[serde(default = "yes")]
    pub playable: bool,
    /// What plays is marked as explicit [G-307].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub explicit: bool,
    /// The provider it streams from; absent when a file here plays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streamed: Option<ProviderId>,
    /// The provider that has it too, when a file here plays [G-396].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub also_streams: Option<ProviderId>,
}

/// One medium (disc) of an edition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MediumDto {
    pub position: u32,
    pub format: Option<MediumFormat>,
    /// The disc's own title ("Live at Leeds").
    pub title: Option<String>,
    pub tracks: Vec<EditionTrackDto>,
}

/// `GET /api/library/releases/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EditionPage {
    pub edition: EditionDto,
    pub media: Vec<MediumDto>,
}

/// Where a recording appears.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AppearanceDto {
    pub track: TrackUid,
    pub edition: ReleaseUid,
    pub edition_title: String,
    pub group: ReleaseGroupUid,
    pub disc: u32,
    pub position: Option<u32>,
    pub number: Option<String>,
    /// The title as that edition prints it.
    pub title: String,
}

/// Who did what (composer, producer…).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RoleDto {
    pub artist: ArtistUid,
    pub name: String,
    pub role: CreditRole,
    pub credited_as: Option<String>,
    /// What more is known of it: instruments, "lead vocals", "additional".
    #[serde(default)]
    pub what: Vec<String>,
    pub source: FactSource,
}

/// Another recording of a song: the song itself, a concert's take, a demo, a remix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct OtherVersion {
    pub id: RecordingUid,
    pub title: String,
    pub version: Option<RecordingVersion>,
    pub duration_ms: Option<u64>,
    /// A file of it is here.
    pub owned: bool,
    /// The song itself; the others are versions of it.
    pub is_song: bool,
    /// What plays it.
    pub track: Option<TrackUid>,
    /// The album it plays from.
    pub album: Option<String>,
}

/// A song here that another was made from, or that was made from it: a remix, an edit, a sample.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RelatedSong {
    pub tie: SongTie,
    /// The recording asked for is the one made from this song; `false`: the other way round.
    pub outgoing: bool,
    pub song: OtherVersion,
}

/// `GET /api/library/releases/{id}/people`: who took part in an album and its songs, as Discogs' public file says
/// (the setting `people_lookup`). What the files and MusicBrainz say stands in [`RecordingPage::roles`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AlbumPeopleDto {
    /// The edition's number at Discogs (`https://www.discogs.com/release/…`); `null`: nothing is known.
    pub discogs: Option<u64>,
    /// Said of the whole album.
    pub album: Vec<PersonDto>,
    pub songs: Vec<SongPeopleDto>,
}

/// Who took part in one song of an album.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SongPeopleDto {
    pub recording: RecordingUid,
    pub people: Vec<PersonDto>,
}

/// What one person or group did. Most are no artists of the library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PersonDto {
    /// The artist here, when the album names them already.
    pub artist: Option<ArtistUid>,
    pub name: String,
    /// As the cover prints the name, where that is another.
    pub credited_as: Option<String>,
    pub role: CreditRole,
    /// What the role leaves out, in Discogs' words: "electric guitar".
    pub what: Option<String>,
}

/// `GET /api/library/recordings/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RecordingPage {
    pub id: RecordingUid,
    pub title: String,
    pub credit: Vec<CreditPartDto>,
    pub duration_ms: Option<u64>,
    pub isrc: Option<String>,
    pub mbid: Option<String>,
    pub version: Option<RecordingVersion>,
    /// Oldest edition first.
    pub appearances: Vec<AppearanceDto>,
    pub roles: Vec<RoleDto>,
    /// The song it is a version of (first, `is_song`), and the other versions of it that are here.
    #[serde(default)]
    pub versions: Vec<OtherVersion>,
    /// Remixes, edits and samples among the songs here, by MusicBrainz. None of them is in `versions`.
    #[serde(default)]
    pub related: Vec<RelatedSong>,
    /// The songs it is a medley of, in their order. Not a kind of `related`: an older app reads only the kinds it knows.
    #[serde(default)]
    pub medley_songs: Vec<OtherVersion>,
    /// The medleys here that it is in.
    #[serde(default)]
    pub medleys: Vec<OtherVersion>,
    /// A person hid it: only answered to a caller who shows hidden rows (SETTINGS.md).
    #[serde(default)]
    pub hidden: bool,
    /// A file of it is here: the library's lists name it. `false`: only streamed, or its files are gone.
    #[serde(default = "yes")]
    pub owned: bool,
}

/// One copy of a recording: a row of the format selector.
#[allow(clippy::struct_excessive_bools, reason = "independent facts of a copy, as the API names them")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CopyDto {
    pub id: CopyUid,
    pub kind: CopyKind,
    pub media: CopyMedia,
    pub codec: Codec,
    /// Whether `codec` was read from what plays: `false` for a stream that never played (the
    /// provider's usual codec, a guess).
    #[serde(default = "yes")]
    pub codec_known: bool,
    /// Marked as explicit, by its service or its file's tags [G-307]. `false`: nobody says so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub explicit: bool,
    pub lossless: bool,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u32>,
    pub channels: Option<u32>,
    pub duration_ms: Option<u64>,
    pub provenance: Provenance,
    /// The service a download or a purchase came from (its folder, or the stream chorus downloaded
    /// it from); `null` when not known or not a download.
    #[serde(default)]
    pub service: Option<Service>,
    pub status: CopyStatus,
    /// Start of the range of its file, when the copy is one (a CUE-sheet track).
    pub segment_start_ms: Option<u64>,
    /// End of that range; `null` = to the end of the file.
    pub segment_end_ms: Option<u64>,
    /// The library file (relative to the library), for local and cached copies.
    pub path: Option<String>,
    pub provider: Option<String>,
    /// A stream's public page, when its id alone tells it.
    #[serde(default)]
    pub web_url: Option<String>,
    /// The track and edition whose tags named this copy.
    pub found_on_track: Option<TrackUid>,
    pub found_on_edition: Option<ReleaseUid>,
    /// Unix ms.
    pub added_at: i64,
    /// The copy the plain `stream_url` of this recording's tracks plays today, for the caller
    /// (their pin, else the default pick: lossless first).
    pub plays_by_default: bool,
    /// The caller pinned this copy on every edition (`PUT /api/copy-pins/{recording}`).
    #[serde(default)]
    pub pinned: bool,
    /// The editions on which the caller pinned this copy (`PUT … {edition}`); there it beats
    /// an every-edition pin.
    #[serde(default)]
    pub pinned_on: Vec<chorus_domain::id::ReleaseUid>,
    /// Signed `/stream/copies/{id}` (same wishes as `/stream`); `None` without `stream`, or
    /// when this copy can't be streamed yet (segments, remote, missing).
    pub stream_url: Option<String>,
}

/// `GET /api/library/recordings/{id}/copies`, best first (present, lossless, higher bitrate).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CopyList {
    pub recording: RecordingUid,
    pub copies: Vec<CopyDto>,
}

/// One spelling of an artist's name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AliasDto {
    pub text: String,
    pub kind: AliasKind,
    pub source: AliasSource,
    pub primary: bool,
}

/// A relation, read from the artist asked about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RelationDto {
    pub kind: ArtistRelationKind,
    /// `true`: "this artist `kind` `artist`"; `false`: "`artist` `kind` this artist".
    pub outgoing: bool,
    pub artist: ArtistUid,
    pub name: String,
    pub begin: Option<String>,
    pub end: Option<String>,
    pub source: FactSource,
}

/// `GET /api/library/artists/{id}/profile`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ArtistProfile {
    pub id: ArtistUid,
    pub name: String,
    pub sort_name: Option<String>,
    pub kind: Option<ArtistKind>,
    /// Tells two artists of one name apart.
    pub disambiguation: Option<String>,
    pub mbid: Option<String>,
    /// What they play, the strongest first (GENRES.md).
    #[serde(default)]
    pub genres: Vec<String>,
    /// The primary first.
    pub aliases: Vec<AliasDto>,
    pub relations: Vec<RelationDto>,
    /// Albums whose editions credit the artist, oldest first.
    pub groups: Vec<ReleaseGroupDto>,
    /// A person hid it: only answered to a caller who shows hidden rows (SETTINGS.md).
    #[serde(default)]
    pub hidden: bool,
    /// A file of it is here: the library's lists name it. `false`: only streamed, or its files are gone.
    #[serde(default = "yes")]
    pub owned: bool,
}
