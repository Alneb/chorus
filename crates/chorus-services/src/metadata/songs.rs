//! Songs matched by themselves [G-235]: those whose album MusicBrainz doesn't have, or that no album's list named (a
//! single upload, a stream, a compilation nobody filed). By ISRC, then by artist and title, with the library's own
//! merge rule (`chorus_metadata::rules::recording`). A stream has no ISRC, but the local catalogue often knows it, and
//! MusicBrainz then finds two of three songs its search by name didn't (120 of them, 2026-12-24).
//!
//! MusicBrainz lists many songs more than once, so one is only taken when a single record fits, or a single one of
//! them is on our album, or a single one has an ISRC or the id that a match told of our song [G-307]: the stream's
//! service, a playlist entry or a listen (`chorus_store::learnt_ids`). Such a link gives the song no MBID, links no
//! artist, and goes when no match tells the id any more. Anything else stays unlinked and opens no question: nobody can
//! tell two such records apart.

use std::collections::HashMap;

use chorus_domain::retry::RetryClass;
use chorus_metadata::aliases::AliasBook;
use chorus_metadata::lookup::{Query, Record, Related};
use chorus_metadata::model::{EntityKind, Facts, LinkMethod, RecordKind, Source};
use chorus_metadata::normal::Title;
use chorus_metadata::rules::recording::best_recording;
use chorus_metadata::rules::{Evidence, RULE_SET, Verdict};
use chorus_store::{Actor, Decision, LookupAnswer, RecordingToAsk, SourceLink};
use serde_json::json;
use tracing::warn;

use super::matching::{MatchReport, credited};
use super::{AnySource, Hits, Metadata, MetadataError};

/// Hits read per question (one request).
const MAX_HITS: usize = 25;

/// The most to trust an ISRC that only the catalogue or a match told: no more than the match by text that led to it.
const BY_CATALOGUE: f64 = 0.9;

/// A song to ask about.
struct Song<'a> {
    ask: &'a RecordingToAsk,
    facts: Facts,
    /// The ISRCs are the local catalogue's, not our files'.
    by_catalogue: bool,
    /// What matches told, for a song whose files name no ISRC. Never asked by.
    told: Vec<String>,
}

/// The hits of the questions asked together, by song and ISRC (none: the question by text).
type Told = HashMap<(i64, Option<String>), Hits>;

/// The one record that is our song.
struct Found {
    record: Record,
    confidence: f64,
    evidence: Vec<Evidence>,
    /// The id that told it from others that fit as well.
    by: Option<String>,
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
        self.lift_unfounded(source).await?;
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

    /// Take back the links whose reason was an id that no match tells of the song any more.
    async fn lift_unfounded(&self, source: Source) -> Result<(), MetadataError> {
        for (song, record) in self.store.links_without_reason(source).await? {
            let mut tx = self.store.write().await?;
            tx.lapse_song_link(song, &record).await?;
            tx.commit().await?;
        }
        Ok(())
    }

    /// What is known of a song. `None` when it is gone since the list was made.
    async fn song<'a>(&self, ask: &'a RecordingToAsk) -> Result<Option<Song<'a>>, MetadataError> {
        let Some(mut facts) = self.store.recording_facts_of(ask.recording).await? else { return Ok(None) };
        let by_catalogue = facts.isrcs.is_empty();
        let mut told = Vec::new();
        if by_catalogue {
            facts.isrcs = self.store.catalogue_isrcs(ask.recording).await?;
            told = self.store.ids_told(ask.recording).await?;
        }
        Ok(Some(Song { ask, facts, by_catalogue, told }))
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
        let answer = if let Some(Found { record, confidence, evidence, by }) = &found {
            let exact = evidence.iter().any(|e| matches!(e, Evidence::Isrc { .. }));
            // Links by text merge no songs.
            let method = if exact && by.is_none() { LinkMethod::Isrc } else { LinkMethod::Text };
            let link = |entity, id, record| SourceLink { entity, id, record, method, confidence: *confidence };
            let mut links = vec![link(EntityKind::Recording, ask.recording, record.reference.clone())];
            // An id that a match told is too little to say who the artists are.
            let artists = if by.is_some() { &[][..] } else { &artists };
            links.extend(credited(record, artists).into_iter().map(|(id, r)| link(EntityKind::Artist, id, r)));
            let why = Decision {
                actor: Actor::Auto,
                evidence: evidence.clone(),
                confidence: Some(*confidence),
                scorer: Some(RULE_SET),
                features: by.as_ref().map(|id| json!({ "told": id })),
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
            let Some(Found { record: hit, mut confidence, evidence, by }) = the_one(judged, hits, book, &song.told)
            else {
                continue;
            };
            if by.is_some() || isrc && song.by_catalogue {
                confidence = confidence.min(BY_CATALOGUE);
            }
            // The hit is a digest; its own record has the genres and the relations.
            let Some(record) = self.record(&hit.reference).await? else { continue };
            return Ok(Some(Found { record, confidence, evidence, by }));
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

/// The only one of `hits` that is our song, the only one of those on our album, or the only one with an id `told` of it
/// (module docs).
fn the_one(ours: &Facts, hits: Vec<Record>, book: &AliasBook, told: &[String]) -> Option<Found> {
    let mut fits: Vec<Found> = hits
        .into_iter()
        .filter_map(|r| match best_recording(ours, std::slice::from_ref(&r), book)? {
            (_, Verdict::Merge { confidence }, evidence) => Some(Found { record: r, confidence, evidence, by: None }),
            _ => None,
        })
        .collect();
    if fits.len() < 2 {
        return fits.pop();
    }
    let only = |which: &dyn Fn(&Record) -> bool| {
        let mut all = fits.iter().enumerate().filter(|(_, f)| which(&f.record)).map(|(i, _)| i);
        all.next().filter(|_| all.next().is_none())
    };
    let album = ours.release_title.as_deref().map(|t| Title::parse(t).core_key());
    let on_album = |r: &Record| r.related(Related::Group).any(|g| Some(Title::parse(&g.name).core_key()) == album);
    if let Some(i) = only(&on_album) {
        return Some(fits.swap_remove(i));
    }
    let named = |r: &Record| told.iter().find(|id| r.reference.external_id() == *id || r.facts.isrcs.contains(id));
    let i = only(&|r| named(r).is_some())?;
    let mut found = fits.swap_remove(i);
    found.by = named(&found.record).cloned();
    Some(found)
}
