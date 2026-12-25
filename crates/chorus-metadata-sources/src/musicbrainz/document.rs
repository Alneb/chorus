//! The web service's JSON. Search hits share a document's shape with fewer fields.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::WsIsrc;

#[derive(Debug, Deserialize)]
pub(super) struct ReleasePage {
    pub(super) count: Option<usize>,
    #[serde(default)]
    pub(super) releases: Vec<Release>,
}

#[derive(Debug, Deserialize)]
pub(super) struct GroupPage {
    #[serde(rename = "release-group-count", default)]
    pub(super) total: usize,
    #[serde(rename = "release-groups", default)]
    pub(super) groups: Vec<Group>,
}

#[derive(Debug, Deserialize)]
pub(super) struct ArtistPage {
    #[serde(default)]
    pub(super) artists: Vec<Artist>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RecordingPage {
    pub(super) count: Option<usize>,
    #[serde(default)]
    pub(super) recordings: Vec<Recording>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) struct Release {
    pub(super) id: String,
    #[serde(default)]
    pub(super) title: String,
    pub(super) status: Option<String>,
    pub(super) date: Option<String>,
    pub(super) country: Option<String>,
    pub(super) barcode: Option<String>,
    pub(super) disambiguation: Option<String>,
    pub(super) track_count: Option<u32>,
    #[serde(default)]
    pub(super) artist_credit: Vec<Credit>,
    #[serde(rename = "release-group")]
    pub(super) group: Option<Group>,
    #[serde(default)]
    pub(super) label_info: Vec<LabelInfo>,
    #[serde(default)]
    pub(super) media: Vec<Medium>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) struct Group {
    pub(super) id: String,
    #[serde(default)]
    pub(super) title: String,
    pub(super) primary_type: Option<String>,
    #[serde(default)]
    pub(super) secondary_types: Vec<String>,
    pub(super) first_release_date: Option<String>,
    #[serde(default)]
    pub(super) genres: Vec<Voted>,
    /// Only in a release group's own document.
    #[serde(default)]
    pub(super) relations: Vec<Relation>,
}

/// A genre of MusicBrainz's curated list, with how many editors chose it.
#[derive(Debug, Deserialize)]
pub(super) struct Voted {
    pub(super) name: String,
    #[serde(default)]
    pub(super) count: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) struct LabelInfo {
    pub(super) catalog_number: Option<String>,
    pub(super) label: Option<Named>,
}

#[derive(Debug, Deserialize)]
pub(super) struct Named {
    pub(super) name: String,
}

/// What a disc id is on.
#[derive(Debug, Deserialize)]
pub(super) struct DiscPage {
    #[serde(default)]
    pub(super) releases: Vec<DiscRelease>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) struct DiscRelease {
    pub(super) id: String,
    pub(super) status: Option<String>,
    pub(super) date: Option<String>,
    pub(super) barcode: Option<String>,
    #[serde(default)]
    pub(super) cover_art_archive: CoverArt,
    #[serde(default)]
    pub(super) media: Vec<DiscMedium>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct CoverArt {
    #[serde(default)]
    pub(super) front: bool,
}

#[derive(Debug, Deserialize)]
pub(super) struct DiscMedium {
    pub(super) position: Option<u32>,
    #[serde(default)]
    pub(super) discs: Vec<DiscId>,
}

#[derive(Debug, Deserialize)]
pub(super) struct DiscId {
    pub(super) id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) struct Medium {
    pub(super) position: Option<u32>,
    pub(super) format: Option<String>,
    pub(super) track_count: Option<u32>,
    #[serde(default)]
    pub(super) tracks: Vec<Track>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) struct Track {
    pub(super) position: Option<u32>,
    #[serde(default)]
    pub(super) title: String,
    pub(super) length: Option<u64>,
    #[serde(default)]
    pub(super) artist_credit: Vec<Credit>,
    pub(super) recording: Option<Recording>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) struct Recording {
    pub(super) id: String,
    #[serde(default)]
    pub(super) title: String,
    pub(super) length: Option<u64>,
    #[serde(default)]
    pub(super) artist_credit: Vec<Credit>,
    #[serde(default)]
    pub(super) isrcs: Vec<WsIsrc>,
    #[serde(default)]
    pub(super) releases: Vec<Release>,
    #[serde(default)]
    pub(super) genres: Vec<Voted>,
    /// Only when they were asked for.
    #[serde(default)]
    pub(super) relations: Vec<Relation>,
}

/// A recording another one names.
#[derive(Debug, Deserialize)]
pub(super) struct RecordingStub {
    pub(super) id: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct WorkStub {
    pub(super) id: String,
    #[serde(default)]
    pub(super) title: String,
    #[serde(rename = "type")]
    pub(super) kind: Option<String>,
    /// Who wrote it, when asked for.
    #[serde(default)]
    pub(super) relations: Vec<Relation>,
}

#[derive(Debug, Deserialize)]
pub(super) struct Credit {
    pub(super) name: String,
    #[serde(default)]
    pub(super) joinphrase: String,
    pub(super) artist: Option<ArtistStub>,
}

#[derive(Debug, Deserialize)]
pub(super) struct ArtistStub {
    pub(super) id: String,
    pub(super) name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) struct Artist {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) sort_name: Option<String>,
    #[serde(rename = "type")]
    pub(super) kind: Option<String>,
    pub(super) disambiguation: Option<String>,
    #[serde(default)]
    pub(super) aliases: Vec<Named>,
    #[serde(default)]
    pub(super) relations: Vec<Relation>,
    #[serde(default)]
    pub(super) genres: Vec<Voted>,
}

#[derive(Debug, Deserialize)]
pub(super) struct Relation {
    #[serde(rename = "type")]
    pub(super) kind: String,
    pub(super) direction: Option<String>,
    pub(super) artist: Option<ArtistStub>,
    pub(super) url: Option<Page>,
    pub(super) recording: Option<RecordingStub>,
    pub(super) work: Option<WorkStub>,
    pub(super) series: Option<SeriesStub>,
    pub(super) begin: Option<String>,
    pub(super) end: Option<String>,
    #[serde(default)]
    pub(super) attributes: Vec<String>,
    /// How the artist is credited there; empty when by their own name.
    #[serde(rename = "target-credit")]
    pub(super) credited_as: Option<String>,
    /// What was written beside an attribute: the "number" in a series.
    #[serde(default, rename = "attribute-values")]
    pub(super) values: BTreeMap<String, String>,
    /// The page is gone or the membership over.
    #[serde(default)]
    pub(super) ended: bool,
}

#[derive(Debug, Deserialize)]
pub(super) struct SeriesStub {
    pub(super) id: String,
    pub(super) name: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct Page {
    pub(super) resource: String,
}
