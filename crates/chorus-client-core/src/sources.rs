//! The sources explorer (docs/design/METADATA.md §11): where each of an entity's values came from,
//! what every source says, its links to the sources' records, and correcting them.
//!
//! Online-only reads (§17 Q7: the full claim lists are large and only needed to explore or
//! correct; the mirror keeps the shown values). Linking and unlinking need scope `curate`.

use chorus_domain::rating::TargetKind;
use chorus_domain::source::Source;
use chorus_wire::metadata::{EntitySources, LinkIn, LinkOut, RecordRefDto, SourceStatus};
use reqwest::Method;

use crate::api::{Api, Failure};

impl Api {
    /// Every field some source spoke about, with each claim, and the entity's links. `id` is the
    /// uuid of a recording, album (release group), edition (release) or artist, as `kind` says.
    pub async fn entity_sources(&self, kind: TargetKind, id: &str) -> Result<EntitySources, Failure> {
        self.get(&format!("api/metadata/{}/{id}/sources", kind.as_str())).await
    }

    /// Link the entity to a source's record by hand (curate).
    pub async fn link_entity_source(
        &self,
        kind: TargetKind,
        id: &str,
        record: RecordRefDto,
    ) -> Result<LinkOut, Failure> {
        let path = format!("api/metadata/{}/{id}/links", kind.as_str());
        self.send(Method::POST, &path, Some(&LinkIn { record })).await
    }

    /// "This match is wrong": lift the entity's links to `source`, for good (curate).
    pub async fn unlink_entity_source(&self, kind: TargetKind, id: &str, source: Source) -> Result<LinkOut, Failure> {
        let path = format!("api/metadata/{}/{id}/links/{}", kind.as_str(), source.as_str());
        self.send::<(), _>(Method::DELETE, &path, None).await
    }

    /// Every source that has said something or is on, with its counts.
    pub async fn metadata_sources(&self) -> Result<Vec<SourceStatus>, Failure> {
        self.get("api/metadata/sources").await
    }
}
