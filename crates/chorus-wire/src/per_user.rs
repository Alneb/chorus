//! A user's own marks on the library: album and artist stars (`/api/stars`), ratings
//! (`/api/ratings`) and shuffle/radio exclusions (`/api/exclusions`); design/API-PER-USER.md.
//! Song likes are `/api/likes` ([`crate::likes`]).

use chorus_domain::id::{ArtistUid, EventUid, RecordingUid, ReleaseGroupUid};
use chorus_domain::like::Feeling;
use chorus_domain::rating::{ExclusionScope, Stars};
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

/// What a mark is on: a recording (a song), a release group (an album: every edition shows the
/// mark) or an artist. A mark set through a release lands on its group, so it reads back as one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum TargetRef {
    Recording(RecordingUid),
    ReleaseGroup(ReleaseGroupUid),
    Artist(ArtistUid),
}

/// One starred album (release group) or artist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct StarDto {
    pub target: TargetRef,
    pub starred_at: UnixMs,
}

/// What starring or unstarring did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct StarOut {
    pub target: TargetRef,
    /// Starred now.
    pub starred: bool,
    /// False when it already was so.
    pub changed: bool,
}

/// One rating.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RatingDto {
    pub target: TargetRef,
    pub stars: Stars,
    /// When it was last set (Unix ms); the list is ordered by it, oldest first.
    pub rated_at: UnixMs,
}

/// A rating to set (1 to 5; clearing one is `DELETE`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RatingIn {
    pub stars: Stars,
}

/// What setting or clearing a rating did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RatingOut {
    pub target: TargetRef,
    /// The rating now (`null`: none).
    pub stars: Option<Stars>,
    /// False when it already was so.
    pub changed: bool,
}

/// One thing kept out of a scope (shuffle and radio never pick it; it still plays on purpose).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ExclusionDto {
    pub scope: ExclusionScope,
    pub target: TargetRef,
}

/// What adding or removing an exclusion did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ExclusionOut {
    pub scope: ExclusionScope,
    pub target: TargetRef,
    /// Excluded now.
    pub excluded: bool,
    /// False when it already was so.
    pub changed: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_target_names_its_kind_and_uuid() {
        let id = "0190f3a4-7b2c-7d3e-8f40-123456789abc";
        let t: TargetRef = serde_json::from_str(&format!(r#"{{"kind":"release_group","id":"{id}"}}"#)).unwrap();
        assert!(matches!(t, TargetRef::ReleaseGroup(u) if u.to_string() == id));
        assert!(serde_json::from_str::<TargetRef>(&format!(r#"{{"kind":"release","id":"{id}"}}"#)).is_err());
        assert!(serde_json::from_str::<RatingIn>(r#"{"stars":0}"#).is_err(), "zero is no rating");
    }
}

/// What one of the caller's own changes did (`GET /api/me/journal`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mark", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum MarkDto {
    Like {
        recording: RecordingUid,
        before: Option<Feeling>,
        after: Option<Feeling>,
    },
    /// An album (release group) or artist star.
    Star {
        target: TargetRef,
        on: bool,
    },
    Rating {
        target: TargetRef,
        before: Option<Stars>,
        after: Option<Stars>,
    },
    Exclusion {
        scope: ExclusionScope,
        target: TargetRef,
        on: bool,
    },
}

/// One entry of the caller's own journal: private, undoable while nothing changed it since.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MarkEventDto {
    pub id: EventUid,
    pub at: UnixMs,
    /// `null` when what it marked is gone from the library.
    pub mark: Option<MarkDto>,
    /// This change took back that one.
    pub undoes: Option<EventUid>,
    pub undone_by: Option<EventUid>,
}

/// A page of the caller's own journal, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MarkPage {
    pub items: Vec<MarkEventDto>,
    /// Pass as `before` for the next page.
    pub next: Option<EventUid>,
}

/// One copy pin: which copy of a recording plays for the caller (the format selector's pin).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CopyPinDto {
    pub recording: chorus_domain::id::RecordingUid,
    /// The edition the pin holds on; `None`: every edition (an edition's own pin beats it).
    #[serde(default)]
    pub edition: Option<chorus_domain::id::ReleaseUid>,
    pub copy: chorus_domain::id::CopyUid,
}

/// `PUT /api/copy-pins/{recording}`: the copy to play (one of the recording's, from any edition),
/// on one `edition` (which holds the recording) or, without it, on every edition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CopyPinIn {
    pub copy: chorus_domain::id::CopyUid,
    #[serde(default)]
    pub edition: Option<chorus_domain::id::ReleaseUid>,
}

/// What a copy rule reaches (design/COPY-RULES.md); narrower wins: edition, album, artist, all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "level", rename_all = "snake_case")]
pub enum RuleTargetDto {
    /// One edition.
    Edition { edition: chorus_domain::id::ReleaseUid },
    /// Every edition of an album.
    Album { album: chorus_domain::id::ReleaseGroupUid },
    /// Everything an artist is credited on.
    Artist { artist: chorus_domain::id::ArtistUid },
    /// Everything: the user's general preference.
    All,
}

/// What a copy rule prefers among a track's copies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "prefer", rename_all = "snake_case")]
pub enum PreferDto {
    /// Copies in this codec.
    Codec { codec: chorus_domain::audio::Codec },
    /// Lossless copies.
    Lossless,
    /// The smallest copy (the lowest bitrate).
    Smallest,
    /// Copies that came this way (a rip, a download…). Rules never name a folder: folders move
    /// when the library is reorganised, a copy's origin doesn't.
    Provenance { provenance: chorus_domain::asset::Provenance },
    /// A streamed or cached copy over an owned file (once discovery lands).
    Stream,
}

/// `PUT /api/copy-rules`: set the rule for a target on a network (replacing the one there).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CopyRuleIn {
    pub target: RuleTargetDto,
    /// `any` (default): whatever network the client is on; `wifi` / `mobile`: only there.
    #[serde(default)]
    pub network: chorus_domain::copy_rule::Network,
    #[serde(flatten)]
    pub prefer: PreferDto,
}

/// One of the caller's copy rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CopyRuleDto {
    pub id: chorus_domain::id::CopyRuleUid,
    pub target: RuleTargetDto,
    pub network: chorus_domain::copy_rule::Network,
    #[serde(flatten)]
    pub prefer: PreferDto,
}
