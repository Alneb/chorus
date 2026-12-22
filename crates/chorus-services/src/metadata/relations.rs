//! Reading what MusicBrainz says of how things belong together [G-018] [G-019]: band members and side projects from the
//! artists' records already kept, and which songs are covers, remixes and samples of which from one question an album
//! (then one a song, for those on no album it knows).

use chorus_domain::retry::RetryClass;
use chorus_domain::time::UnixMs;
use chorus_metadata::model::{RecordKind, Source};
use tracing::{info, warn};

use super::{Metadata, MetadataError};

/// Asked again after this long.
const FRESH_MS: i64 = 180 * 24 * 3600 * 1000;

impl Metadata {
    /// Read up to `limit` records of the first kind that has any waiting; whether more may be.
    pub async fn relations_pass(&self, limit: u32) -> Result<bool, MetadataError> {
        let source = self.source(Source::MusicBrainz)?;
        let now = crate::scrobble::now();
        let stale = UnixMs(now.0 - FRESH_MS);
        for kind in [RecordKind::Artist, RecordKind::Release, RecordKind::Recording] {
            let due = self.store.relations_to_read(kind, now, stale, limit).await?;
            for of in &due {
                let kept = if kind == RecordKind::Artist { self.store.source_record(of).await? } else { None };
                let said = match source.relations_of(of, kept.as_ref().map(|(payload, _)| payload.as_str())).await {
                    Ok(said) => said,
                    Err(e) if e.class == RetryClass::Permanent => {
                        warn!(error = %e, record = ?of, "relations can't be read; asked again later");
                        None
                    }
                    Err(e) => return Err(e.into()),
                };
                let mut tx = self.store.write().await?;
                tx.put_relations(of, said.as_ref()).await?;
                tx.commit().await?;
            }
            if !due.is_empty() {
                info!(kind = kind.as_str(), read = due.len(), "relations");
                return Ok(true);
            }
        }
        Ok(false)
    }
}
