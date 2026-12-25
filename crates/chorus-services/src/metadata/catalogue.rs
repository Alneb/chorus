//! Linking the library's songs to the Spotify catalogue file (CATALOGUE.md, G-173): by ISRC, then
//! by the library's merge rule (`chorus_metadata::rules::recording`).
//!
//! The file is local, so a pass covers the whole library at once. Links are made in bulk without
//! journal events: they change no identity, and a new snapshot makes them again. A doubtful song
//! stays unlinked and opens no review (nothing in the library depends on the answer).
//!
//! An ISRC that only a match told of a song [G-307] is asked by last. The record must fit by title, artist and length as
//! one found by name must, and the link is journaled and goes when no match tells the ISRC any more.

use chorus_metadata::aliases::AliasBook;
use chorus_metadata::lookup::{Query, Record};
use chorus_metadata::model::{EntityKind, Facts, LinkMethod, RecordKind, Source};
use chorus_metadata::rules::recording::best_recording;
use chorus_metadata::rules::{Evidence, RULE_SET, Verdict};
use chorus_store::{Actor, Decision, LookupAnswer, SourceLink};
use serde_json::json;
use tracing::info;

use super::songs::{BY_CATALOGUE, by_isrc, by_text, told_isrcs};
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
    /// Found by an ISRC that only a match told.
    pub by_told: u32,
    /// A likely song, not sure enough.
    pub doubtful: u32,
    pub none: u32,
}

/// The catalogue's answer for one song.
struct Answer {
    record: Record,
    verdict: Verdict,
    evidence: Vec<Evidence>,
    /// The ISRC a match told that found it.
    told: Option<String>,
}

impl Metadata {
    /// Link up to `limit` songs never looked up (or whose miss is due again).
    pub async fn link_catalogue(&self, limit: u32) -> Result<CatalogueReport, MetadataError> {
        let source = self.source(Source::Catalogue)?;
        let mut report = CatalogueReport::default();
        self.lift_unfounded(Source::Catalogue).await?;
        self.ask_anew(Source::Catalogue).await?;
        let due = self.store.recordings_to_ask(Source::Catalogue, crate::scrobble::now(), limit).await?;
        if due.is_empty() {
            return Ok(report);
        }
        let book = self.alias_book().await?;
        for ask in due {
            let Some(ours) = self.store.recording_facts_of(ask.recording).await? else { continue };
            report.asked += 1;
            report.with_isrc += u32::from(!ours.isrcs.is_empty());
            // As for MusicBrainz: only for a song whose files name none.
            let told = if ours.isrcs.is_empty() { self.store.ids_told(ask.recording).await? } else { Vec::new() };
            let found = find(source, &ours, &told, &book).await?;
            let mut tx = self.store.write().await?;
            let answer = match found {
                Some(Answer { record, verdict: Verdict::Merge { confidence }, evidence, told }) => {
                    let exact = evidence.iter().any(|e| matches!(e, Evidence::Isrc { .. }));
                    let method = if exact { LinkMethod::Isrc } else { LinkMethod::Text };
                    *(match (&told, exact) {
                        (Some(_), _) => &mut report.by_told,
                        (None, true) => &mut report.by_isrc,
                        (None, false) => &mut report.by_text,
                    }) += 1;
                    let link = SourceLink {
                        entity: EntityKind::Recording,
                        id: ask.recording,
                        record: record.reference.clone(),
                        method,
                        confidence,
                    };
                    if let Some(isrc) = told {
                        let link = SourceLink { confidence: confidence.min(BY_CATALOGUE), ..link };
                        let why = Decision {
                            actor: Actor::Auto,
                            evidence,
                            confidence: Some(link.confidence),
                            scorer: Some(RULE_SET),
                            features: Some(json!({ "told": isrc })),
                        };
                        tx.link_source((EntityKind::Recording, ask.recording), &[link], &why).await?;
                    } else {
                        tx.link_unjournaled(&link).await?;
                    }
                    tx.put_record_claims(&record).await?;
                    LookupAnswer::Linked
                }
                Some(Answer { verdict: Verdict::Review { .. }, .. }) => {
                    report.doubtful += 1;
                    LookupAnswer::Review
                }
                Some(Answer { verdict: Verdict::Distinct, .. }) | None => {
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

/// The catalogue's best answer for one song: each ISRC, then artist and title, then the ISRCs matches told.
async fn find(
    source: &dyn AnySource,
    ours: &Facts,
    told: &[String],
    book: &AliasBook,
) -> Result<Option<Answer>, MetadataError> {
    let ask = |facts| Query { kind: RecordKind::Track, facts, tracks: Vec::new(), partial: false };
    let mut doubtful = None;
    for facts in ours.isrcs.iter().map(|i| by_isrc(i)).chain(std::iter::once(by_text(ours))) {
        let mut records = source.find(&ask(facts), MAX_HITS).await?;
        if let Some((i, verdict, evidence)) = best_recording(ours, &records, book) {
            let answer = Answer { record: records.swap_remove(i), verdict, evidence, told: None };
            if matches!(verdict, Verdict::Merge { .. }) {
                return Ok(Some(answer));
            }
            doubtful = Some(answer);
            break;
        }
    }
    for isrc in told_isrcs(told) {
        let mut records = source.find(&ask(by_isrc(isrc)), MAX_HITS).await?;
        // `ours` names no ISRC, so sharing the told one counts for nothing here.
        if let Some((i, verdict @ Verdict::Merge { .. }, evidence)) = best_recording(ours, &records, book) {
            let told = Some(isrc.to_owned());
            return Ok(Some(Answer { record: records.swap_remove(i), verdict, evidence, told }));
        }
    }
    Ok(doubtful)
}
