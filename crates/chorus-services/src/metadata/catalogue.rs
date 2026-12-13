//! Linking the library's songs to the Spotify catalogue file (CATALOGUE.md, G-173): by ISRC, then
//! by the library's merge rule (`chorus_metadata::rules::recording`).
//!
//! The file is local, so a pass covers the whole library at once. Links are made in bulk without
//! journal events: they change no identity, and a new snapshot makes them again. A doubtful song
//! stays unlinked and opens no review (nothing in the library depends on the answer).

use chorus_metadata::aliases::AliasBook;
use chorus_metadata::lookup::{Query, Record};
use chorus_metadata::model::{EntityKind, Facts, LinkMethod, RecordKind, Source};
use chorus_metadata::rules::Evidence;
use chorus_metadata::rules::Verdict;
use chorus_metadata::rules::recording::best_recording;
use chorus_store::{LookupAnswer, SourceLink};
use tracing::info;

use super::{AnySource, Metadata, MetadataError};

/// Candidates read per question.
const MAX_HITS: usize = 200;

/// What a pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CatalogueReport {
    pub asked: u32,
    /// Songs with an ISRC, and how many of those the file has.
    pub with_isrc: u32,
    pub by_isrc: u32,
    pub by_text: u32,
    /// A likely song, not sure enough.
    pub doubtful: u32,
    pub none: u32,
}

impl Metadata {
    /// Link up to `limit` songs never looked up (or whose miss is due again).
    pub async fn link_catalogue(&self, limit: u32) -> Result<CatalogueReport, MetadataError> {
        let source = self.source(Source::Catalogue)?;
        let mut report = CatalogueReport::default();
        let due = self.store.recordings_to_ask(Source::Catalogue, crate::scrobble::now(), limit).await?;
        if due.is_empty() {
            return Ok(report);
        }
        let book = self.alias_book().await?;
        for ask in due {
            let Some(ours) = self.store.recording_facts_of(ask.recording).await? else { continue };
            report.asked += 1;
            report.with_isrc += u32::from(!ours.isrcs.is_empty());
            let found = find(source, &ours, &book).await?;
            let mut tx = self.store.write().await?;
            let answer = match found {
                Some((record, Verdict::Merge { confidence }, evidence)) => {
                    let exact = evidence.iter().any(|e| matches!(e, Evidence::Isrc { .. }));
                    let method = if exact { LinkMethod::Isrc } else { LinkMethod::Text };
                    *(if exact { &mut report.by_isrc } else { &mut report.by_text }) += 1;
                    let link = SourceLink {
                        entity: EntityKind::Recording,
                        id: ask.recording,
                        record: record.reference.clone(),
                        method,
                        confidence,
                    };
                    tx.link_unjournaled(&link).await?;
                    tx.put_record_claims(&record).await?;
                    LookupAnswer::Linked
                }
                Some((_, Verdict::Review { .. }, _)) => {
                    report.doubtful += 1;
                    LookupAnswer::Review
                }
                Some((_, Verdict::Distinct, _)) | None => {
                    report.none += 1;
                    LookupAnswer::NotFound
                }
            };
            tx.put_lookup(Source::Catalogue, &ask.key, answer).await?;
            tx.commit().await?;
        }
        info!(?report, "catalogue links");
        Ok(report)
    }
}

/// The catalogue's best answer for one song: each ISRC, then artist and title.
async fn find(
    source: &dyn AnySource,
    ours: &Facts,
    book: &AliasBook,
) -> Result<Option<(Record, Verdict, Vec<Evidence>)>, MetadataError> {
    let ask = |facts| Query { kind: RecordKind::Track, facts, tracks: Vec::new(), partial: false };
    let by_isrc = ours.isrcs.iter().map(|i| Facts { isrcs: vec![i.clone()], ..Facts::default() });
    let by_text = Facts { title: ours.title.clone(), artists: ours.artists.clone(), ..Facts::default() };
    for facts in by_isrc.chain(std::iter::once(by_text)) {
        let mut records = source.find(&ask(facts), MAX_HITS).await?;
        if let Some((i, verdict, evidence)) = best_recording(ours, &records, book) {
            return Ok(Some((records.swap_remove(i), verdict, evidence)));
        }
    }
    Ok(None)
}
