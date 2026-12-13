//! Who is near the artists of the library and of the listens (docs/REFACTOR-discovery-unified.md §4):
//! asks the source of similar artists about each one with a MusicBrainz id, and keeps its answer like
//! any record. Nothing but that id goes out: no user, listen, count or time. The
//! bands and members MusicBrainz states come with its artist records (`matching.rs`).

use chorus_domain::retry::RetryClass;
use chorus_domain::time::UnixMs;
use chorus_metadata::model::{RecordKind, RecordRef, Source};
use tracing::{info, warn};

use super::{FRESH_MS, Metadata, MetadataError};

/// What a pass did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NeighboursReport {
    pub asked: u32,
    /// Artists whose answer named somebody.
    pub answered: u32,
    /// The source is down or asked us to wait; the next pass continues.
    pub stopped: Option<String>,
}

impl Metadata {
    /// Ask about up to `limit` artists never asked about, or not for a month.
    pub async fn neighbours_pass(&self, limit: u32) -> Result<NeighboursReport, MetadataError> {
        const SOURCE: Source = Source::ListenBrainz;
        let mut report = NeighboursReport::default();
        if self.source(SOURCE).is_err() {
            return Ok(report);
        }
        let stale = UnixMs(crate::scrobble::now().0 - FRESH_MS);
        for artist in self.store.artists_to_relate(SOURCE, stale, limit).await? {
            let Ok(reference) = RecordRef::new(SOURCE, RecordKind::Artist, artist.to_string()) else { continue };
            report.asked += 1;
            match self.record(&reference).await {
                Ok(r) => report.answered += u32::from(r.is_some_and(|r| !r.related.is_empty())),
                // A refusal may be about this one artist, but asking on and on would be rude.
                Err(MetadataError::Source(e)) => {
                    if e.class == RetryClass::Permanent {
                        warn!(error = %e, %artist, "similar artists refused");
                    }
                    report.stopped = Some(e.message);
                    break;
                }
                Err(e) => return Err(e),
            }
        }
        if report.asked > 0 {
            info!(asked = report.asked, answered = report.answered, stopped = ?report.stopped, "similar artists");
        }
        Ok(report)
    }
}
