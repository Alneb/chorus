//! Manual edit bodies (docs/design/MANUAL-EDITS.md): `PATCH /api/library/{artists,releases,
//! release-groups,recordings,copies}/{id}`. Every field is optional; a field that can be cleared
//! takes `null` to clear it, so "absent" (leave it) and `null` (clear it) differ: those fields are
//! `Option<Option<T>>`. Each field present becomes one journal event, undoable alone.

use chorus_domain::asset::{Provenance, Service};
use chorus_domain::catalog::{ArtistKind, ArtistRelationKind};
use chorus_domain::id::{ArtistUid, CopyUid, EventUid, ReleaseGroupUid, ReleaseUid, TrackUid};
use chorus_domain::release::{PrimaryType, ReleaseStatus};
use chorus_domain::title::RecordingVersion;
use serde::{Deserialize, Serialize};

use crate::present;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ArtistEdit {
    /// The new primary name (the old one stays as an alias).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub kind: Option<Option<ArtistKind>>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub sort_name: Option<Option<String>>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub disambiguation: Option<Option<String>>,
    /// How it belongs with another artist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relation: Option<RelationEdit>,
    /// What they play, the main genre first; `null`: what the sources say.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub genres: Option<Option<Vec<String>>>,
}

/// One relation between two artists, stated by hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RelationEdit {
    pub kind: ArtistRelationKind,
    /// `true`: "this artist `kind` `artist`"; `false`: "`artist` `kind` this artist".
    pub outgoing: bool,
    pub artist: ArtistUid,
    /// `false` takes back what a person stated. What a source says can't be taken out.
    pub holds: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ReleaseEdit {
    /// The edition's new title (the old one stays as an alias).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// `2007`, `2007-10` or `2007-10-29`.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub date: Option<Option<String>>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub status: Option<Option<ReleaseStatus>>,
    /// ISO 3166-1 alpha-2, upper case.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub country: Option<Option<String>>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub barcode: Option<Option<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ReleaseGroupEdit {
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub primary_type: Option<Option<PrimaryType>>,
    /// Who the album is by, on every edition of it. Its songs keep their own artists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artists: Option<Vec<CreditPartIn>>,
    /// What its songs are, the main genre first, except a song with genres by hand of its own; `null`: what the sources
    /// say.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub genres: Option<Option<Vec<String>>>,
    /// Pin this edition (one of the album's) as the default; `null` lets the rule pick again.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub default_edition: Option<Option<ReleaseUid>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RecordingEdit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub version: Option<Option<RecordingVersion>>,
    /// The main genre first; `null`: what the sources say.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub genres: Option<Option<Vec<String>>>,
    /// `true` hides the song from everyone who doesn't show hidden rows; `false` shows it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CopyEdit {
    /// Where this copy came from ("this was a CD rip").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<Provenance>,
    /// The service it was downloaded or bought from (`null`: none). Like `provenance`, it makes
    /// the copy's origin the owner's, which no scan or download replaces.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub service: Option<Option<Service>>,
}

/// `POST /api/library/{recordings,releases}/{id}/split`: these tracks (with their copies) become
/// their own recording, or their own edition of the same album. At least one track stays.
/// Undoable while nothing new uses the split-off part.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SplitTracks {
    pub tracks: Vec<TrackUid>,
}

/// `POST /api/library/recordings/{id}/copies/split`: these copies play another song, which becomes a recording
/// of its own. At least one copy stays. Undoable while nothing new uses the new song.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SplitCopies {
    pub copies: Vec<CopyUid>,
    /// What the other song is called.
    pub title: String,
    /// Who it is by, as printed; left out: the same artists as this song.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artists: Vec<CreditPartIn>,
}

/// `POST /api/library/release-groups/{id}/split`: these editions become their own album. At least
/// one edition stays. Undoable while nothing new uses the new album.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SplitEditions {
    pub editions: Vec<ReleaseUid>,
}

/// `POST /api/library/artists/{id}/split`: these albums are by another artist of the same name, and
/// so are the songs that are only on them. At least one album stays. Undoable while nothing new uses
/// the new artist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SplitAlbums {
    pub albums: Vec<ReleaseGroupUid>,
    /// A few words that tell the new artist from the other ("US grunge band").
    pub disambiguation: String,
}

/// `POST /api/library/tracks/{id}/move`: put a track (and its copies) on a disc of an edition.
/// Its own edition too, to reorder it. Locked against rescans; undoable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TrackMove {
    pub release: ReleaseUid,
    /// The disc, from 1.
    #[serde(default = "first_disc")]
    pub disc: u32,
    /// The place on the disc; at the end when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<u32>,
}

const fn first_disc() -> u32 {
    1
}

/// One credited name and the text printed after it (" & ", " feat. ", "" for the last).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreditPartIn {
    pub name: String,
    #[serde(default)]
    pub join: String,
}

/// `PUT /api/library/credit-rules`: wherever `text` is printed as a run of a credit, it means
/// these artists. Split one name (`"Burial & Four Tet"` → `Burial` + `" & "` + `Four Tet`) or
/// join several into one (`"Bob / Alice"` → one part). The parts spell `text` exactly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreditRule {
    pub text: String,
    pub parts: Vec<CreditPartIn>,
}

/// The answer to writing a credit rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreditRuleOut {
    pub rule: CreditRule,
    /// The journal event (undo it to take the rule back).
    pub event: EventUid,
    /// How many stored credits now read the new way.
    pub credits_changed: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_and_null_differ() {
        let e: ReleaseEdit = serde_json::from_str(r#"{"country": null}"#).unwrap();
        assert_eq!((e.country, e.date), (Some(None), None));
        let e: ReleaseEdit = serde_json::from_str(r#"{"country": "GB"}"#).unwrap();
        assert_eq!(e.country, Some(Some("GB".into())));
        let back = serde_json::to_string(&ReleaseEdit { country: Some(None), ..ReleaseEdit::default() }).unwrap();
        assert_eq!(back, r#"{"country":null}"#);
    }
}
