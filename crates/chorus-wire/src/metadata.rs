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
pub struct LinkIn {
    pub record: RecordRefDto,
}

/// What a link or unlink did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LinkOut {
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
