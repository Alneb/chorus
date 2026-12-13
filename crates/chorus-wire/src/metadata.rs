//! The metadata brain over the native API (docs/design/METADATA.md §11): where each shown value
//! came from, what every source says, the links to the sources' records, and correcting them.
//!
//! Field names, field policies, record kinds and link methods are the brain's (`chorus-metadata`,
//! which this crate does not depend on): they travel as their stored names, and the server refuses
//! one it doesn't know (400).

use chorus_domain::rating::TargetKind;
use chorus_domain::source::Source;
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

/// `GET /api/metadata/{kind}/{id}/sources`: one entity's fields and the sources' links.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EntitySources {
    pub kind: TargetKind,
    /// The entity's public id (after following a merge).
    pub id: String,
    /// Every field some source has said something about, in the brain's field order.
    pub fields: Vec<FieldSources>,
    /// The records this entity is linked to (or was refused for: `blocked`).
    pub links: Vec<SourceLinkDto>,
}

/// One field: the shown value's source and every claim about it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FieldSources {
    /// The stored field name (`date`, `country`, `isrc`, …).
    pub field: String,
    /// How the shown value is chosen (`printed`, `canonical`, `file_first`, `union`, `measured`,
    /// `evidence`).
    pub policy: String,
    /// The source the shown value came from; `user` when an override holds it. Absent for a field
    /// no value is shown for.
    pub shown_from: Option<Source>,
    /// The current claims disagree with each other.
    pub disagreement: bool,
    /// Current claims first, then the superseded ones, oldest first within each.
    pub claims: Vec<ClaimDto>,
}

/// One source's value for one field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ClaimDto {
    pub value: String,
    pub source: Source,
    /// The source's record that says it, if the source has records.
    pub record: Option<RecordRefDto>,
    /// 0 to 1.
    pub confidence: f64,
    pub observed_at: UnixMs,
    /// When the same source started saying something else.
    pub superseded_at: Option<UnixMs>,
}

/// A record of a source.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RecordRefDto {
    pub source: Source,
    /// `artist`, `release_group`, `release`, `recording` or `track`.
    pub kind: String,
    /// The source's own id (a MusicBrainz MBID, a Spotify id).
    pub external_id: String,
}

/// A link between the entity and a source's record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SourceLinkDto {
    pub record: RecordRefDto,
    /// Who made it: `user`, `mbid` (from the tags), `isrc`, `barcode`, `search`, …
    pub method: String,
    /// 0 to 1.
    pub confidence: f64,
    /// A person (or an undo) said these two are not the same: no rule links them again.
    pub blocked: bool,
}

/// `POST /api/metadata/{kind}/{id}/links`: link the entity to a source's record by hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SourceLinkIn {
    pub record: RecordRefDto,
}

/// `POST /api/metadata/{kind}/{id}/fields/{field}/use`: take this source's current value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UseClaimIn {
    pub source: Source,
    /// The value as the claim states it (the Sources view shows it).
    pub value: String,
}

/// What a link or unlink did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SourceLinkOut {
    /// Links added (link) or lifted (unlink); 0 when there was nothing to do.
    pub changed: u32,
    /// Link only: the record's MBID is another library entity's already (a duplicate to merge).
    pub taken: u32,
}

/// `GET /api/metadata/sources`: every source that has said something, or is on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SourceStatus {
    pub source: Source,
    /// Wired on this server now (files and people are always on).
    pub on: bool,
    pub claims: u64,
    pub superseded_claims: u64,
    pub linked: u64,
    pub refused: u64,
    /// Records kept from the source.
    pub records: u64,
    pub open_reviews: u64,
}

/// What a record says about one thing (a release, one of its tracks, a recording, an artist).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FactsDto {
    pub title: Option<String>,
    /// The credit as printed.
    pub credit: Option<String>,
    /// The credited names, split, in order.
    pub artists: Vec<String>,
    /// For a track or recording: the release it is on.
    pub release_title: Option<String>,
    pub mbid: Option<String>,
    pub isrcs: Vec<String>,
    pub barcode: Option<String>,
    pub length_ms: Option<u64>,
    /// `YYYY`, `YYYY-MM` or `YYYY-MM-DD`.
    pub date: Option<String>,
    pub disc: Option<u32>,
    pub track_position: Option<u32>,
    pub track_count: Option<u32>,
}

/// One field's value as a record states it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct StatedDto {
    /// The entity the field is of (`release`, `release_group`, …): a release states its album's too.
    pub entity: String,
    pub field: String,
    pub value: String,
}

/// Another record a record names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RelatedDto {
    /// `group`, `credited_artist`, `member` or `member_of`.
    pub relation: String,
    pub record: RecordRefDto,
    pub name: String,
    pub credited_as: Option<String>,
}

/// A source's record, normalised for display.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RecordDto {
    pub record: RecordRefDto,
    pub facts: FactsDto,
    /// A release's tracks, in order.
    pub tracks: Vec<FactsDto>,
    pub stated: Vec<StatedDto>,
    pub related: Vec<RelatedDto>,
    /// The record on the source's own site (MusicBrainz, Spotify), when it has one.
    pub url: Option<String>,
}

/// `POST /api/metadata/lookup`: ask one source, about one of our releases or about what a person
/// typed. Exactly one of `release` and `query`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LookupIn {
    pub source: Source,
    /// One of our editions: asked as the background matching asks (its ids first, then text), and
    /// every candidate judged against it. Nothing is linked.
    pub release: Option<chorus_domain::id::ReleaseUid>,
    /// One of our songs, asked about by its sound (source `acoustid`): its fingerprint goes out.
    #[serde(default)]
    pub recording: Option<chorus_domain::id::RecordingUid>,
    pub query: Option<QueryIn>,
    /// At most this many candidates for a typed query (default 10, at most 25).
    pub limit: Option<u32>,
}

/// What a person typed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct QueryIn {
    /// The kind of record wanted (`release`, `recording`, `artist`).
    pub kind: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub barcode: Option<String>,
    pub isrc: Option<String>,
}

/// What a lookup found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LookupOut {
    pub source: Source,
    /// For a release: `sure`, `review` (a person must choose) or `none`. Absent for a typed query.
    pub decision: Option<String>,
    /// Best first.
    pub candidates: Vec<CandidateDto>,
}

/// One candidate, judged when the lookup was about one of our releases.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CandidateDto {
    pub record: RecordDto,
    /// `merge` (the same), `review` or `distinct`.
    pub verdict: Option<String>,
    /// 0 to 1.
    pub confidence: Option<f64>,
    /// In words: what agreed and what didn't.
    pub why: Option<String>,
    /// Of our tracks, how many the record's agree with.
    pub tracks_agreeing: Option<u32>,
    pub tracks_compared: Option<u32>,
}
