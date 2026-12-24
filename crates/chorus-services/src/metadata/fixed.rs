//! A test double of a metadata source: one release it answers every question with. For the
//! adapters' tests (feature `test-util`), so they don't each write their own.

use std::future::Future;

use chorus_metadata::lookup::{Capabilities, DiscFound, MetadataSource, Query, Record, SourceError};
use chorus_metadata::model::{BlankRecordId, Facts, RecordKind, RecordRef, Source};
use chorus_metadata::normal::Length;

/// Answers `by_id` for its release's id, and every search with the release.
#[derive(Debug, Clone)]
pub struct FixedSource {
    pub record: Record,
}

impl FixedSource {
    /// A MusicBrainz release `mbid`: `title` by `artist`, with these tracks (title, length).
    pub fn release(mbid: &str, title: &str, artist: &str, tracks: &[(&str, u64)]) -> Result<Self, BlankRecordId> {
        let facts = Facts {
            title: Some(title.to_owned()),
            credit: Some(artist.to_owned()),
            artists: vec![artist.to_owned()],
            track_count: u32::try_from(tracks.len()).ok(),
            ..Facts::default()
        };
        let tracks = (1..)
            .zip(tracks)
            .map(|(n, (t, ms))| Facts {
                title: Some((*t).to_owned()),
                length: Some(Length::millis(*ms)),
                track_position: Some(n),
                ..Facts::default()
            })
            .collect();
        let reference = RecordRef::new(Source::MusicBrainz, RecordKind::Release, mbid)?;
        Ok(Self {
            record: Record { reference, facts, tracks, stated: Vec::new(), related: Vec::new(), payload: "{}".into() },
        })
    }
}

impl MetadataSource for FixedSource {
    fn source(&self) -> Source {
        self.record.reference.source
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities { kinds: &[RecordKind::Release], by_isrc: false, by_barcode: false, text_search: true }
    }
    fn by_id(&self, r: &RecordRef) -> impl Future<Output = Result<Option<Record>, SourceError>> + Send {
        std::future::ready(Ok((r.external_id() == self.record.reference.external_id()).then(|| self.record.clone())))
    }
    fn decode(&self, _: &RecordRef, _: &str) -> Result<Record, SourceError> {
        Ok(self.record.clone())
    }
    fn candidates(&self, _: &Query, _: usize) -> impl Future<Output = Result<Vec<Record>, SourceError>> + Send {
        std::future::ready(Ok(vec![self.record.clone()]))
    }
    /// Any audio CD is its first disc.
    fn of_disc(&self, _: &str, _: Option<&str>) -> impl Future<Output = Result<Option<DiscFound>, SourceError>> + Send {
        std::future::ready(Ok(Some(DiscFound { release: self.record.reference.clone(), disc: 1 })))
    }
    /// Any release group's one edition is the release.
    fn contents(&self, of: &RecordRef, _: usize) -> impl Future<Output = Result<Vec<Record>, SourceError>> + Send {
        let inside = (of.kind == RecordKind::ReleaseGroup).then(|| self.record.clone());
        std::future::ready(Ok(inside.into_iter().collect()))
    }
}
