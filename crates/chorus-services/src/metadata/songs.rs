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
//!
//! An ISRC that a match told is also asked by, last of all and only when nothing else found the song: a name shared by
//! many songs hides the right one. It finds the record and proves nothing: title, artist and length must fit as if it
//! had come by name, and the link is as weak as one that such an id chose.

use std::borrow::Cow;
use std::collections::HashMap;

use chorus_domain::id::Isrc;
use chorus_domain::retry::RetryClass;
use chorus_metadata::aliases::AliasBook;
use chorus_metadata::lookup::{Query, Record, Related};
use chorus_metadata::model::{EntityKind, Facts, LinkMethod, RecordKind, Source};
use chorus_metadata::rules::album_title::album_title;
use chorus_metadata::rules::recording::best_recording;
use chorus_metadata::rules::{Evidence, RULE_SET, Verdict};
use chorus_store::{Actor, Decision, LookupAnswer, RecordingToAsk, SourceLink};
use serde_json::json;
use tracing::{info, warn};

use super::matching::{MatchReport, credited};
use super::{AnySource, Hits, Metadata, MetadataError};

/// Hits read per question, in one request. All that fit have to be seen: one alone among the first may have doubles
/// further on.
const MAX_HITS: usize = 100;

/// How albums and songs are asked about now. A new name here has all that weren't found asked about once more, and the albums some of whose songs weren't.
/// 2: MusicBrainz by length, reading all that fit; the catalogue by every artist and either name of a title.
/// 3: an album without lengths by its titles' places, one with other titles by its lengths, and the recordings most of its editions name.
const WAY: &str = "way:3";

/// The most to trust an ISRC that only the catalogue or a match told: no more than the match by text that led to it.
pub(super) const BY_CATALOGUE: f64 = 0.9;

/// A song to ask about.
struct Song<'a> {
    ask: &'a RecordingToAsk,
    facts: Facts,
    /// The ISRCs are the local catalogue's, not our files'.
    by_catalogue: bool,
    /// What matches told, for a song whose files name no ISRC.
    told: Vec<String>,
}

impl Song<'_> {
    /// What a record found by one of these is compared with. An ISRC that isn't our files' only asks: a record with
    /// another one can still be our song by the text, and one with a told one can be another song.
    fn judged(&self, by: By) -> Cow<'_, Facts> {
        if self.by_catalogue && by != By::Isrc {
            Cow::Owned(Facts { isrcs: Vec::new(), ..self.facts.clone() })
        } else {
            Cow::Borrowed(&self.facts)
        }
    }
}

/// What a question names, in the order they are asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum By {
    /// Our files' ISRC, or the catalogue's.
    Isrc,
    Text,
    /// An ISRC that only a match told.
    ToldIsrc,
}

impl By {
    const ALL: [Self; 3] = [Self::Isrc, Self::Text, Self::ToldIsrc];
}

/// The hits of the questions asked together, by song and ISRC (none: the question by text).
type Told = HashMap<(i64, Option<String>), Hits>;

/// The one record that is our song.
struct Found {
    record: Record,
    confidence: f64,
    evidence: Vec<Evidence>,
    /// The id a match told that chose it from others that fit as well, or that found it.
    by: Option<String>,
    /// The alias book with the names learned on the way.
    names: Option<AliasBook>,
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
        let told = self.songs_together(source, &songs, &book).await?;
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

    /// Albums and songs not found before are due once more when they are asked about in a better way since.
    pub(super) async fn ask_anew(&self, source: Source) -> Result<(), MetadataError> {
        if !self.store.lookup_is_kept(source, WAY).await? {
            let mut tx = self.store.write().await?;
            let due = tx.ask_anew(source, WAY).await?;
            tx.commit().await?;
            info!(%source, due, "albums and songs not found before are asked about in a better way");
        }
        Ok(())
    }

    /// Take back the links whose reason was an id that no match tells of the song any more.
    pub(super) async fn lift_unfounded(&self, source: Source) -> Result<(), MetadataError> {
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

    /// The songs' questions, several in one request: by ISRC, then by text for those no ISRC found, then by the ISRCs
    /// matches told for those still without a record.
    async fn songs_together(
        &self,
        source: Source,
        songs: &[Song<'_>],
        book: &AliasBook,
    ) -> Result<Told, MetadataError> {
        let mut told = Told::new();
        for by in By::ALL {
            let (mut keys, mut queries) = (Vec::new(), Vec::new());
            for s in songs {
                if needless(s, by, &told, book) {
                    continue;
                }
                let (id, asked) = (s.ask.recording, questions(s, by));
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
        // Of a record found by our own ISRC, whose artists may be written in another script there.
        let learnt = match &found {
            Some(Found { names: Some(names), .. }) => Some(names.clone()),
            Some(f) if f.by.is_none() && f.evidence.iter().any(|e| matches!(e, Evidence::Isrc { .. })) => {
                self.learn_names(&f.record, &song.facts.artists, book).await?
            }
            _ => None,
        };
        let book = learnt.as_ref().unwrap_or(book);
        let mut tx = self.store.write().await?;
        let answer = if let Some(Found { record, confidence, evidence, by, .. }) = &found {
            let exact = evidence.iter().any(|e| matches!(e, Evidence::Isrc { .. }));
            // Links by text merge no songs.
            let method = if exact && by.is_none() { LinkMethod::Isrc } else { LinkMethod::Text };
            let link = |entity, id, record| SourceLink { entity, id, record, method, confidence: *confidence };
            let mut links = vec![link(EntityKind::Recording, ask.recording, record.reference.clone())];
            // An id that a match told is too little to say who the artists are.
            let artists = if by.is_some() { &[][..] } else { &artists };
            links.extend(credited(record, artists, book).into_iter().map(|(id, r)| link(EntityKind::Artist, id, r)));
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
        for (asked, facts) in By::ALL.into_iter().flat_map(|by| questions(song, by).into_iter().map(move |f| (by, f))) {
            let isrc = facts.isrcs.first().cloned();
            let hits = match answer(told, song, asked, &facts) {
                Some(hits) => hits,
                None => source.find(&question(facts), MAX_HITS).await?,
            };
            let Some(Found { record: hit, mut confidence, evidence, mut by, .. }) =
                the_one(&song.judged(asked), hits, book, &song.told)
            else {
                continue;
            };
            if asked == By::ToldIsrc {
                // Others of the name were never seen: only this ISRC says that it is this one.
                by = by.or(isrc);
            }
            if by.is_some() || asked == By::Isrc && song.by_catalogue {
                confidence = confidence.min(BY_CATALOGUE);
            }
            // The hit is a digest; its own record has the genres and the relations.
            let Some(record) = self.record(&hit.reference).await? else { continue };
            return Ok(Some(Found { record, confidence, evidence, by, names: None }));
        }
        let Some((ids, names)) = self.called_so(source, &song.facts, book).await? else { return Ok(None) };
        // The question by text once more, now by the artist's id.
        let hits = source.find(&question(Facts { artist_mbids: ids, ..by_text(&song.facts) }), MAX_HITS).await?;
        let Some(found) = the_one(&song.judged(By::Text), hits, &names, &song.told) else { return Ok(None) };
        let Some(record) = self.record(&found.record.reference).await? else { return Ok(None) };
        let confidence = if found.by.is_some() { found.confidence.min(BY_CATALOGUE) } else { found.confidence };
        Ok(Some(Found { record, confidence, names: Some(names), ..found }))
    }
}

/// The question by ISRC that `hit` answers.
fn shares(asked: &Facts, hit: &Record) -> bool {
    asked.isrcs.iter().any(|i| hit.facts.isrcs.contains(i))
}

fn key(recording: i64, asked: &Facts) -> (i64, Option<String>) {
    (recording, asked.isrcs.first().cloned())
}

/// What to ask about a song, at most two questions of a kind. An ISRC isn't asked by twice.
fn questions(song: &Song<'_>, by: By) -> Vec<Facts> {
    let ours = &song.facts;
    match by {
        By::Isrc => ours.isrcs.iter().take(2).map(|i| by_isrc(i)).collect(),
        By::Text => vec![by_text(ours)],
        By::ToldIsrc => {
            told_isrcs(&song.told).filter(|i| !ours.isrcs.iter().any(|o| o == i)).take(2).map(by_isrc).collect()
        }
    }
}

/// The ISRCs among the ids that matches told.
pub(super) fn told_isrcs(told: &[String]) -> impl Iterator<Item = &str> {
    told.iter().map(String::as_str).filter(|id| Isrc::parse(id).is_ok())
}

pub(super) fn by_isrc(isrc: &str) -> Facts {
    Facts { isrcs: vec![isrc.to_owned()], ..Facts::default() }
}

pub(super) fn by_text(ours: &Facts) -> Facts {
    Facts {
        title: ours.title.clone(),
        artists: ours.artists.clone(),
        artist_mbids: ours.artist_mbids.clone(),
        length: ours.length,
        ..Facts::default()
    }
}

/// Whether the answers so far leave nothing to ask of this kind.
fn needless(song: &Song<'_>, by: By, told: &Told, book: &AliasBook) -> bool {
    let known = |by| questions(song, by).into_iter().filter_map(move |f| answer(told, song, by, &f));
    match by {
        By::Isrc => false,
        By::Text => known(By::Isrc).any(|hits| !hits.is_empty()),
        By::ToldIsrc => [By::Isrc, By::Text]
            .into_iter()
            .any(|by| known(by).any(|hits| the_one(&song.judged(by), hits, book, &song.told).is_some())),
    }
}

/// What the questions asked together found for this one. `None`: it wasn't answered among them.
fn answer(told: &Told, song: &Song<'_>, by: By, asked: &Facts) -> Option<Vec<Record>> {
    let hits = told.get(&key(song.ask.recording, asked))?;
    // The answer is to several questions: only what this one would have found.
    Some(hits.iter().filter(|h| by == By::Text || shares(asked, h)).cloned().collect())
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
            (_, Verdict::Merge { confidence }, evidence) => {
                Some(Found { record: r, confidence, evidence, by: None, names: None })
            }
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
    let album = ours.release_title.as_deref().map(|t| album_title(t).core_key());
    let on_album = |r: &Record| r.related(Related::Group).any(|g| Some(album_title(&g.name).core_key()) == album);
    if let Some(i) = only(&on_album) {
        return Some(fits.swap_remove(i));
    }
    let named = |r: &Record| told.iter().find(|id| r.reference.external_id() == *id || r.facts.isrcs.contains(id));
    let i = only(&|r| named(r).is_some())?;
    let mut found = fits.swap_remove(i);
    found.by = named(&found.record).cloned();
    Some(found)
}
