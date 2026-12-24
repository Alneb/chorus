//! Songs matched by themselves [G-235]: those whose album MusicBrainz doesn't have, or that no album's list named (a
//! single upload, a stream, a compilation nobody filed). By ISRC, then by artist and title, with the library's own
//! merge rule (`chorus_metadata::rules::recording`). A stream has no ISRC, but the local catalogue often knows it, and
//! MusicBrainz then finds two of three songs its search by name didn't (120 of them, 2026-12-24).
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

/// The most to trust an ISRC that only the catalogue told: no more than the match by text that led to it.
const BY_CATALOGUE: f64 = 0.9;

/// A song to ask about.
struct Song<'a> {
    ask: &'a RecordingToAsk,
    facts: Facts,
    /// The ISRCs are the local catalogue's, not our files'.
    by_catalogue: bool,
}

/// The hits of the questions asked together, by song and ISRC (none: the question by text).
type Told = HashMap<(i64, Option<String>), Hits>;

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
        let mut songs = Vec::with_capacity(due.len());
        for ask in &due {
            if let Some(song) = self.song(ask).await? {
                songs.push(song);
            }
        }
        let told = self.songs_together(source, &songs).await?;
        for song in &songs {
            match self.match_song(source, song, &book, &told).await {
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

    /// What is known of a song. `None` when it is gone since the list was made.
    async fn song<'a>(&self, ask: &'a RecordingToAsk) -> Result<Option<Song<'a>>, MetadataError> {
        let Some(mut facts) = self.store.recording_facts_of(ask.recording).await? else { return Ok(None) };
        let by_catalogue = facts.isrcs.is_empty();
        if by_catalogue {
            facts.isrcs = self.store.catalogue_isrcs(ask.recording).await?;
        }
        Ok(Some(Song { ask, facts, by_catalogue }))
    }

    /// The songs' questions, several in one request: by ISRC, then by text for those no ISRC found.
    async fn songs_together(&self, source: Source, songs: &[Song<'_>]) -> Result<Told, MetadataError> {
        let mut told = Told::new();
        for text in [false, true] {
            let (mut keys, mut queries) = (Vec::new(), Vec::new());
            for s in songs {
                let id = s.ask.recording;
                let found = |f: &Facts| told.get(&key(id, f)).is_some_and(|hits| hits.iter().any(|h| shares(f, h)));
                if text && by_isrc(&s.facts).any(|f| found(&f)) {
                    continue;
                }
                let asked: Vec<Facts> = if text { vec![by_text(&s.facts)] } else { by_isrc(&s.facts).collect() };
                keys.extend(asked.iter().map(|f| key(id, f)));
                queries.extend(asked.into_iter().map(question));
            }
            let hits = self.find_together(source, &queries).await?;
            told.extend(keys.into_iter().zip(hits).filter_map(|(k, hits)| Some((k, hits?))));
        }
        Ok(told)
    }

    async fn match_song(
        &self,
        source: Source,
        song: &Song<'_>,
        book: &AliasBook,
        told: &Told,
    ) -> Result<bool, MetadataError> {
        let ask = song.ask;
        let found = match self.find_song(self.source(source)?, song, book, told).await {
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
        song: &Song<'_>,
        book: &AliasBook,
        told: &Told,
    ) -> Result<Option<Found>, MetadataError> {
        let ours = &song.facts;
        // Its ISRC only asks: a record with another one can still be our song by the text.
        let unmarked = song.by_catalogue.then(|| Facts { isrcs: Vec::new(), ..ours.clone() });
        for facts in by_isrc(ours).chain(std::iter::once(by_text(ours))) {
            let isrc = !facts.isrcs.is_empty();
            let judged = if isrc { ours } else { unmarked.as_ref().unwrap_or(ours) };
            let hits = match told.get(&key(song.ask.recording, &facts)) {
                // The answer to several questions: only what this one would have found.
                Some(told) => told.iter().filter(|h| !isrc || shares(&facts, h)).cloned().collect(),
                None => source.find(&question(facts), MAX_HITS).await?,
            };
            let Some((hit, mut confidence, evidence)) = the_one(judged, hits, book) else { continue };
            if isrc && song.by_catalogue {
                confidence = confidence.min(BY_CATALOGUE);
            }
            // The hit is a digest; its own record has the genres and the relations.
            let Some(record) = self.record(&hit.reference).await? else { continue };
            return Ok(Some(Found { record, confidence, evidence }));
        }
        Ok(None)
    }
}

/// The question by ISRC that `hit` answers.
fn shares(asked: &Facts, hit: &Record) -> bool {
    asked.isrcs.iter().any(|i| hit.facts.isrcs.contains(i))
}

fn key(recording: i64, asked: &Facts) -> (i64, Option<String>) {
    (recording, asked.isrcs.first().cloned())
}

fn by_isrc(ours: &Facts) -> impl Iterator<Item = Facts> + '_ {
    ours.isrcs.iter().take(2).map(|i| Facts { isrcs: vec![i.clone()], ..Facts::default() })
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
