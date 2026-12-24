//! Songs matched by themselves [G-235]: those whose album MusicBrainz doesn't have, or that no album's list named (a
//! single upload, a stream, a compilation nobody filed). By ISRC, then by artist and title, with the library's own
//! merge rule (`chorus_metadata::rules::recording`).
//!
//! MusicBrainz lists many songs more than once, so one is only taken when a single record fits, or a single one of
//! them is on our album. Anything else stays unlinked and opens no question: nobody can tell two such records apart.

use std::collections::HashMap;

use chorus_domain::retry::RetryClass;
use chorus_metadata::aliases::AliasBook;
use chorus_metadata::lookup::{Query, Record, Related};
use chorus_metadata::model::{EntityKind, Facts, LinkMethod, RecordKind, Source};
use chorus_metadata::normal::Title;
use chorus_metadata::rules::recording::best_recording;
use chorus_metadata::rules::{Evidence, RULE_SET, Verdict};
use chorus_store::{Actor, Decision, LookupAnswer, RecordingToAsk, SourceLink};
use tracing::warn;

use super::matching::{MatchReport, credited};
use super::{AnySource, Hits, Metadata, MetadataError};

/// Hits read per question (one request).
const MAX_HITS: usize = 25;

/// The one record that is our song.
struct Found {
    record: Record,
    confidence: f64,
    evidence: Vec<Evidence>,
}

impl Metadata {
    /// Match up to `limit` songs. A passing failure ends it; the next pass goes on.
    pub(super) async fn match_songs(
        &self,
        source: Source,
        limit: u32,
        report: &mut MatchReport,
    ) -> Result<(), MetadataError> {
        if !self.source(source)?.can().kinds.contains(&RecordKind::Recording) {
            return Ok(());
        }
        let due = self.store.songs_to_match(source, crate::scrobble::now(), limit).await?;
        if due.is_empty() {
            return Ok(());
        }
        let book = self.alias_book().await?;
        let told = self.songs_together(source, &due).await?;
        for ask in &due {
            let told = told.get(&ask.recording).map(|hits| hits.as_slice());
            match self.match_song(source, ask, &book, told).await {
                Ok(found) => {
                    report.songs_asked += 1;
                    report.songs += u32::from(found);
                }
                Err(e) if e.is_passing() => {
                    report.stopped = Some(e.to_string());
                    break;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// The questions by text of the songs without an ISRC, several in one request.
    async fn songs_together(
        &self,
        source: Source,
        due: &[RecordingToAsk],
    ) -> Result<HashMap<i64, Hits>, MetadataError> {
        let (mut songs, mut queries) = (Vec::new(), Vec::new());
        for ask in due {
            if let Some(ours) = self.store.recording_facts_of(ask.recording).await?
                && ours.isrcs.is_empty()
            {
                songs.push(ask.recording);
                queries.push(question(by_text(&ours)));
            }
        }
        let told = self.find_together(source, &queries).await?;
        Ok(songs.into_iter().zip(told).filter_map(|(r, hits)| Some((r, hits?))).collect())
    }

    async fn match_song(
        &self,
        source: Source,
        ask: &RecordingToAsk,
        book: &AliasBook,
        told: Option<&[Record]>,
    ) -> Result<bool, MetadataError> {
        let Some(ours) = self.store.recording_facts_of(ask.recording).await? else { return Ok(false) };
        let found = match self.find_song(self.source(source)?, &ours, book, told).await {
            Err(MetadataError::Source(e)) if e.class == RetryClass::Permanent => {
                warn!(error = %e, recording = ask.recording, "the source refused a question; treated as nothing found");
                None
            }
            other => other?,
        };
        let refused = self.store.source_links(EntityKind::Recording, ask.recording).await?;
        let found = found.filter(|f| !refused.iter().any(|l| l.blocked && l.link.record == f.record.reference));
        let artists = self.store.credited_on(ask.recording).await?;
        let mut tx = self.store.write().await?;
        let answer = if let Some(Found { record, confidence, evidence }) = &found {
            let exact = evidence.iter().any(|e| matches!(e, Evidence::Isrc { .. }));
            let method = if exact { LinkMethod::Isrc } else { LinkMethod::Text };
            let link = |entity, id, record| SourceLink { entity, id, record, method, confidence: *confidence };
            let mut links = vec![link(EntityKind::Recording, ask.recording, record.reference.clone())];
            links.extend(credited(record, &artists).into_iter().map(|(id, r)| link(EntityKind::Artist, id, r)));
            let why = Decision {
                actor: Actor::Auto,
                evidence: evidence.clone(),
                confidence: Some(*confidence),
                scorer: Some(RULE_SET),
                features: None,
            };
            tx.link_source((EntityKind::Recording, ask.recording), &links, &why).await?;
            tx.put_record_claims(record).await?;
            LookupAnswer::Linked
        } else {
            LookupAnswer::NotFound
        };
        tx.put_lookup(source, &ask.key, answer).await?;
        tx.commit().await?;
        Ok(found.is_some())
    }

    async fn find_song(
        &self,
        source: &dyn AnySource,
        ours: &Facts,
        book: &AliasBook,
        told: Option<&[Record]>,
    ) -> Result<Option<Found>, MetadataError> {
        let by_isrc = ours.isrcs.iter().take(2).map(|i| Facts { isrcs: vec![i.clone()], ..Facts::default() });
        for facts in by_isrc.chain(std::iter::once(by_text(ours))) {
            let hits = match told {
                Some(told) if facts.isrcs.is_empty() => told.to_vec(),
                _ => source.find(&question(facts), MAX_HITS).await?,
            };
            let Some((hit, confidence, evidence)) = the_one(ours, hits, book) else { continue };
            // The hit is a digest; its own record has the genres and the relations.
            let Some(record) = self.record(&hit.reference).await? else { continue };
            return Ok(Some(Found { record, confidence, evidence }));
        }
        Ok(None)
    }
}

fn by_text(ours: &Facts) -> Facts {
    Facts { title: ours.title.clone(), artists: ours.artists.clone(), ..Facts::default() }
}

const fn question(facts: Facts) -> Query {
    Query { kind: RecordKind::Recording, facts, tracks: Vec::new(), partial: false }
}

/// The only one of `hits` that is our song, or the only one of those on our album (module docs).
fn the_one(ours: &Facts, hits: Vec<Record>, book: &AliasBook) -> Option<(Record, f64, Vec<Evidence>)> {
    let mut fits: Vec<(Record, f64, Vec<Evidence>)> = hits
        .into_iter()
        .filter_map(|r| match best_recording(ours, std::slice::from_ref(&r), book)? {
            (_, Verdict::Merge { confidence }, evidence) => Some((r, confidence, evidence)),
            _ => None,
        })
        .collect();
    if fits.len() > 1 {
        let album = Title::parse(ours.release_title.as_deref()?).core_key();
        fits.retain(|(r, ..)| r.related(Related::Group).any(|g| Title::parse(&g.name).core_key() == album));
    }
    if fits.len() == 1 { fits.pop() } else { None }
}
