//! Which release of a source is ours (METADATA.md §6.4, §9.1). The rules are
//! `chorus_metadata::rules::release`; this asks the questions and acts on the decision.
//!
//! Questions go from exact to vague, and stop at the first sure answer: the MBID in our tags, the
//! barcode, the tracks' ISRCs, then title and artist. At most [`MAX_LOOKUPS`] full records are
//! fetched per release: at one request a second a first pass over the library takes about an hour.
//!
//! * **Sure** → the album, its recordings and its artists are linked (the edition too when one
//!   stands out), one undoable event, and the record's claims join the files'.
//! * **Doubtful** → one review item with the candidates.
//! * Nothing → asked again later (`lookup_cache`).

use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use chorus_domain::entity::Release;
use chorus_domain::id::Id;
use chorus_domain::retry::RetryClass;
use chorus_domain::time::UnixMs;
use chorus_metadata::aliases::AliasBook;
use chorus_metadata::lookup::{Query, Record, Related};
use chorus_metadata::model::{EntityKind, Facts, FieldId, LinkMethod, RecordKind, RecordRef, ReleaseField, Source};
use chorus_metadata::normal::{NameKey, fold};
use chorus_metadata::rules::album_title::same_edition;
use chorus_metadata::rules::release::{
    Decision, Judged, PROOF_TRACKS, SureMatch, TrackFit, decide, judge_release, same_title, shares_barcode,
};
use chorus_metadata::rules::{ArtistAgreement, Evidence, RULE_SET};
use chorus_providers::stream::budget::{self, Who};
use chorus_store::{
    Actor, Decision as Reason, LinkCandidate, Linked, LookupAnswer, ReleaseFacts, ReleaseToAsk, SourceLink,
};
use serde_json::{Value, json};
use tracing::{debug, info, warn};

use super::{AnySource, Hits, Metadata, MetadataError};

/// Full records fetched for one release, whatever the questions return.
const MAX_LOOKUPS: usize = 5;
/// Search hits looked at per question, in one request: a well-known album has dozens of editions, and those with as many
/// songs as ours needn't be among the first.
const MAX_HITS: usize = 100;
/// Hits of the question by our tracks' ids that are looked at, in one request too: a well-known song is on dozens of
/// collections, and ours needn't be among the first.
const MAX_HOLDING: usize = 200;
/// Records of another title fetched because they hold our tracks. The rest of [`MAX_LOOKUPS`] is for the question by
/// text: until 2026-12-24 collections with one famous song used them all up, and its own album was never read.
const MAX_UNTITLED: usize = 2;

/// A linked record is read again once it was kept this long: catalogues are corrected slowly.
const OLD_MS: i64 = 90 * 24 * 3_600_000;
/// How many of them per pass. Every one is a request to a service that asks for one a second.
const REFRESHED_PER_PASS: u32 = 10;

/// What a pass did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MatchReport {
    pub asked: u32,
    pub linked: u32,
    /// Of the linked, those whose edition is known too.
    pub editions: u32,
    pub reviews: u32,
    pub none: u32,
    pub artists: u32,
    /// Songs asked about by themselves, and those of them found.
    pub songs_asked: u32,
    pub songs: u32,
    /// Release groups' own records (the pages about them).
    pub albums: u32,
    /// Old records read again.
    pub refreshed: u32,
    /// Why the pass stopped early (the source is down or asked us to wait).
    pub stopped: Option<String>,
}

/// What an on-demand lookup found.
#[derive(Debug, Clone)]
pub struct LookedUp {
    /// Best first; judged when the lookup was about one of our releases.
    pub candidates: Vec<(Record, Option<Judged>)>,
    /// For a release: `sure`, `review` or `none`.
    pub decision: Option<&'static str>,
}

fn confidence(j: Option<&Judged>) -> f64 {
    j.map_or(0.0, |j| j.judgement.confidence())
}

/// The records looked at for one release, with their judgements.
struct Looked {
    records: Vec<Record>,
    judged: Vec<Judged>,
    decision: Decision,
    /// The alias book with the names learned on the way.
    names: Option<AliasBook>,
    /// Every record named so far, read or not worth it.
    seen: Vec<RecordRef>,
}

impl Looked {
    const fn nothing() -> Self {
        Self { records: Vec::new(), judged: Vec::new(), decision: Decision::NoMatch, names: None, seen: Vec::new() }
    }
}

/// Our album by its title and half its songs, but by somebody of another name.
fn is_by_another(judged: &Judged) -> bool {
    let f = &judged.judgement.features;
    let half = f.tracks_agreeing.unwrap_or_default() * 2 >= f.tracks_compared.unwrap_or_default().max(1);
    f.artists == Some(ArtistAgreement::None) && f.album_core_equal == Some(true) && half
}

/// Which hits of the question by text are read whole.
#[derive(Debug, Clone, Copy)]
enum Read<'a> {
    /// The likeliest: a person looks at them.
    Any,
    /// Those with our title: no other can be linked. Among these, when the question was asked already.
    Titled(Option<&'a [Record]>),
}

/// The questions, exact to vague.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    TagId,
    Barcode,
    TrackIds,
    Text,
}

impl Ask {
    const ALL: [Self; 4] = [Self::TagId, Self::Barcode, Self::TrackIds, Self::Text];

    /// The query holding only this question's facts; `None` when we don't know them.
    fn query(self, q: &Query) -> Option<Query> {
        let f = &q.facts;
        let only = |facts, tracks| Some(Query { kind: q.kind, facts, tracks, partial: q.partial });
        match self {
            Self::TagId => None,
            // Asked with the text, as most streamed albums are ([`by_text`]).
            Self::Barcode if q.partial => None,
            Self::Barcode => only(Facts { barcode: Some(f.barcode.clone()?), ..Facts::default() }, Vec::new()),
            Self::TrackIds => {
                let known = q.tracks.iter().any(|t| !t.isrcs.is_empty() || t.mbid.is_some());
                known.then(|| Query {
                    kind: q.kind,
                    facts: Facts::default(),
                    tracks: q.tracks.clone(),
                    partial: q.partial,
                })
            }
            Self::Text => {
                let (title, artists) = (f.title.clone(), f.artists.clone());
                let artist_mbids = f.artist_mbids.clone();
                only(Facts { title, artists, artist_mbids, ..Facts::default() }, Vec::new())
            }
        }
    }
}

impl Metadata {
    /// Ask `source` about one release and decide, without changing anything.
    async fn look(
        &self,
        source: &dyn AnySource,
        ours: &mut ReleaseFacts,
        book: &AliasBook,
        read: Read<'_>,
    ) -> Result<Looked, MetadataError> {
        let refused = self.refused(ours, source.name()).await?;
        let mut l = Looked::nothing();
        for ask in Ask::ALL {
            let Some(hits) = to_read(source, ask, &ours.query, read).await? else { continue };
            self.read_hits((ask, hits), ours, &mut l, (&refused, book)).await?;
            if matches!(l.decision, Decision::Sure(_)) {
                return Ok(l);
            }
        }
        if l.decision == Decision::NoMatch
            && let Some((ids, names)) =
                self.called_so(source, &ours.query.facts, l.names.as_ref().unwrap_or(book)).await?
        {
            ours.query.facts.artist_mbids = ids;
            l.names = Some(names);
            // The question by text once more, now by the artist's id; what was told before was asked by the name.
            let read = if matches!(read, Read::Any) { read } else { Read::Titled(None) };
            if let Some(hits) = to_read(source, Ask::Text, &ours.query, read).await? {
                self.read_hits((Ask::Text, hits), ours, &mut l, (&refused, book)).await?;
            }
        }
        Ok(l)
    }

    /// Read the records one question named and decide again with them.
    async fn read_hits(
        &self,
        (ask, hits): (Ask, Vec<RecordRef>),
        ours: &mut ReleaseFacts,
        l: &mut Looked,
        (refused, book): (&[RecordRef], &AliasBook),
    ) -> Result<(), MetadataError> {
        for hit in hits {
            if l.records.len() >= MAX_LOOKUPS || l.seen.contains(&hit) {
                continue;
            }
            l.seen.push(hit.clone());
            let Some(record) = self.record(&hit).await? else { continue };
            if ask == Ask::TagId {
                // MusicBrainz merged the release since it was tagged: its id today.
                ours.query.facts.mbid = Some(record.reference.external_id().to_owned());
            }
            let is_refused = |r: &RecordRef| refused.contains(r);
            if is_refused(&record.reference) || record.group().is_some_and(|g| is_refused(&g.reference)) {
                continue;
            }
            l.judged.push(judge_release(&ours.query, &record, l.names.as_ref().unwrap_or(book)));
            l.records.push(record);
        }
        self.look_at_names(&ours.query, l, book).await?;
        l.decision = decide(&ours.query, &l.records, &l.judged);
        Ok(())
    }

    /// An album like ours by somebody else may be by the same artist, whose name is written in another way there:
    /// the artist's own record tells.
    async fn look_at_names(&self, ours: &Query, l: &mut Looked, book: &AliasBook) -> Result<(), MetadataError> {
        for (record, judged) in l.records.iter().zip(&mut l.judged) {
            if !is_by_another(judged) {
                continue;
            }
            if let Some(more) = self.learn_names(record, &ours.facts.artists, l.names.as_ref().unwrap_or(book)).await? {
                l.names = Some(more);
            }
            if let Some(names) = &l.names {
                *judged = judge_release(ours, record, names);
            }
        }
        Ok(())
    }

    /// Records a person said this release or its album is not.
    pub(super) async fn refused(&self, ours: &ReleaseFacts, source: Source) -> Result<Vec<RecordRef>, MetadataError> {
        let mut out = Vec::new();
        for (kind, id) in [(EntityKind::Release, ours.release), (EntityKind::ReleaseGroup, ours.group)] {
            let links = self.store.source_links(kind, id).await?;
            out.extend(
                links.into_iter().filter(|l| l.blocked && l.link.record.source == source).map(|l| l.link.record),
            );
        }
        Ok(out)
    }

    /// Match one release with `source` and act on the decision (module docs).
    async fn match_release(
        &self,
        source: Source,
        ask: &ReleaseToAsk,
        (book, told): (&AliasBook, Option<&[Record]>),
        report: &mut MatchReport,
    ) -> Result<(), MetadataError> {
        // Gone since the list was made: nothing to ask.
        let Some(mut ours) = self.facts_to_ask(ask.release).await? else { return Ok(()) };
        let found = match self.look(self.source(source)?, &mut ours, book, Read::Titled(told)).await {
            Ok(l) => l,
            Err(MetadataError::Source(e)) if e.class == RetryClass::Permanent => {
                warn!(error = %e, release = ask.release, "the source refused a question; treated as nothing found");
                Looked::nothing()
            }
            Err(e) => return Err(e),
        };
        report.asked += 1;
        let mut tx = self.store.write().await?;
        let answer = match &found.decision {
            Decision::Sure(sure) => {
                let (links, why) = plan(&ours, &found, sure, found.names.as_ref().unwrap_or(book));
                let Linked { added, blocked, taken, .. } =
                    tx.link_source((EntityKind::Release, ours.release), &links, &why).await?;
                tx.put_record_claims(&found.records[sure.basis]).await?;
                report.linked += 1;
                report.editions += u32::from(sure.edition);
                debug!(release = ours.release, added, blocked, taken, edition = sure.edition, "release linked");
                LookupAnswer::Linked
            }
            Decision::Review(open) => {
                let evidence = open.first().map(|i| found.judged[*i].judgement.evidence.clone()).unwrap_or_default();
                let candidates: Vec<LinkCandidate> =
                    open.iter().map(|i| candidate(&found.records[*i], &found.judged[*i])).collect();
                report.reviews +=
                    u32::from(tx.open_link_review((EntityKind::Release, ours.release), &candidates, &evidence).await?);
                LookupAnswer::Review
            }
            Decision::NoMatch => {
                // A question an older rule set left open has no candidate any more.
                tx.open_link_review((EntityKind::Release, ours.release), &[], &[]).await?;
                report.none += 1;
                LookupAnswer::NotFound
            }
        };
        tx.put_lookup(source, &ask.key, answer).await?;
        tx.commit().await?;
        Ok(())
    }

    /// On demand: ask `source` about one of our editions as the sweep does (its ids first, then
    /// text) and judge every record against it, changing nothing (METADATA.md §6.4, §11).
    pub async fn lookup_release(&self, release: i64, source: Source) -> Result<LookedUp, MetadataError> {
        let asked = self.source(source)?;
        let mut ours = self.facts_to_ask(release).await?.ok_or(MetadataError::NotFound("release"))?;
        let book = self.alias_book().await?;
        let looked = self.look(asked, &mut ours, &book, Read::Any).await?;
        let decision = match looked.decision {
            Decision::Sure(_) => "sure",
            Decision::Review(_) => "review",
            Decision::NoMatch => "none",
        };
        let mut candidates: Vec<(Record, Option<Judged>)> =
            looked.records.into_iter().zip(looked.judged.into_iter().map(Some)).collect();
        candidates.sort_by(|a, b| confidence(b.1.as_ref()).total_cmp(&confidence(a.1.as_ref())));
        Ok(LookedUp { candidates, decision: Some(decision) })
    }

    /// On demand: what `source` finds for a query a person typed, best first, not judged.
    pub async fn lookup_query(&self, source: Source, query: &Query, limit: usize) -> Result<LookedUp, MetadataError> {
        let found = self.source(source)?.find(query, limit).await?;
        Ok(LookedUp { candidates: found.into_iter().map(|r| (r, None)).collect(), decision: None })
    }

    /// Ask MusicBrainz about a streamed song's album in the background (year, genres, artists' ids and
    /// through them their pictures), so it has them while it plays. The sweep asks again if this fails.
    pub fn learn_soon(&self, release: Id<Release>) {
        let metadata = self.clone();
        tokio::spawn(budget::asked_by(Who::Later, async move {
            match metadata.match_now(Source::MusicBrainz, release).await {
                Ok(_) | Err(MetadataError::Off(_)) => {}
                Err(e) => info!(error = %e, "a streamed song's album can't be looked up now; the sweep asks again"),
            }
            // Now that the album may be known, so may the song's number on it.
            if let Err(e) = metadata.number_album(release).await {
                info!(error = %e, "a streamed song's number can't be looked up now; the sweep asks again");
            }
        }));
    }

    /// Ask about one release now, if it is due: a song somebody just began to stream shouldn't wait
    /// for the sweep to come to it.
    pub async fn match_now(&self, source: Source, release: Id<Release>) -> Result<MatchReport, MetadataError> {
        let mut report = MatchReport::default();
        if let Some(ask) = self.store.release_to_ask(source, crate::scrobble::now(), release).await? {
            let book = self.alias_book().await?;
            self.match_release(source, &ask, (&book, None), &mut report).await?;
        }
        Ok(report)
    }

    /// One pass: up to `limit` releases never asked about or due again, then the records of newly
    /// linked artists. Stops at the first passing failure; the next pass continues.
    pub async fn match_pass(&self, source: Source, limit: u32) -> Result<MatchReport, MetadataError> {
        let mut report = MatchReport::default();
        if source == Source::MusicBrainz {
            self.ask_anew(source).await?;
        }
        let due = self.store.releases_to_ask(source, crate::scrobble::now(), limit).await?;
        if !due.is_empty() {
            let book = self.alias_book().await?;
            let told = self.texts_together(source, &due).await?;
            for ask in &due {
                let told = told.get(&ask.release).map(|hits| hits.as_slice());
                match self.match_release(source, ask, (&book, told), &mut report).await {
                    Ok(()) => {}
                    Err(e) if e.is_passing() => {
                        report.stopped = Some(e.to_string());
                        break;
                    }
                    Err(e) => return Err(e),
                }
            }
        }
        // Songs by themselves once no album is waiting: an album's list names a dozen with one question.
        if report.stopped.is_none() && due.is_empty() {
            self.match_songs(source, limit, &mut report).await?;
        }
        if report.stopped.is_none() {
            for kind in [RecordKind::Artist, RecordKind::ReleaseGroup] {
                self.fetch_linked((source, kind), limit, &mut report).await?;
            }
        }
        // Nothing new to learn: what was learned long ago is read again.
        if report.stopped.is_none() && due.is_empty() {
            self.refresh_old(source, &mut report).await?;
        }
        if report.refreshed > 0 {
            info!(%source, records = report.refreshed, "kept records read again");
        }
        if report.asked + report.songs_asked > 0 || report.artists + report.albums > 0 || report.stopped.is_some() {
            info!(
                %source, asked = report.asked, linked = report.linked, editions = report.editions, reviews = report.reviews,
                none = report.none, artists = report.artists, songs_asked = report.songs_asked, songs = report.songs, albums = report.albums, stopped = report.stopped.as_deref().unwrap_or(""), "release matching"
            );
        }
        Ok(report)
    }

    /// The questions by text of the releases that have no better one, several in one request: most are one streamed
    /// song each, and most of those aren't there.
    async fn texts_together(&self, source: Source, due: &[ReleaseToAsk]) -> Result<HashMap<i64, Hits>, MetadataError> {
        let mut asks = Vec::new();
        for ask in due {
            let Some(ours) = self.facts_to_ask(ask.release).await? else { continue };
            let known = |a: Ask| a.query(&ours.query).is_some();
            if ours.query.facts.mbid.is_none()
                && !known(Ask::Barcode)
                && !known(Ask::TrackIds)
                && let Some(q) = Ask::Text.query(&ours.query)
            {
                asks.push((ask.release, q));
                asks.extend(told_barcode(&ours.query).map(|q| (ask.release, q)));
            }
        }
        let (releases, queries): (Vec<i64>, Vec<Query>) = asks.into_iter().unzip();
        let told = self.find_together(source, &queries).await?;
        let mut found: HashMap<i64, Option<Hits>> = HashMap::new();
        for (release, hits) in releases.into_iter().zip(told) {
            match found.entry(release) {
                Entry::Vacant(first) => {
                    first.insert(hits);
                }
                // Its barcode's: usually from the same request. Without either, the album is asked about by itself.
                Entry::Occupied(mut both) => {
                    let all = both.get().as_ref().zip(hits).map(|(text, code)| {
                        if Arc::ptr_eq(text, &code) { code } else { Arc::new([&text[..], &code[..]].concat()) }
                    });
                    both.insert(all);
                }
            }
        }
        Ok(found.into_iter().filter_map(|(r, hits)| Some((r, hits?))).collect())
    }

    /// Our release as a question. A streamed one has the barcode that the catalogue's record of its songs gives, when
    /// that is of an album of the very same name: the stream is of that edition.
    async fn facts_to_ask(&self, release: i64) -> Result<Option<ReleaseFacts>, MetadataError> {
        let Some(mut ours) = self.store.release_facts(release).await? else { return Ok(None) };
        let Ok(catalogue) = self.source(Source::Catalogue) else { return Ok(Some(ours)) };
        if !ours.query.partial || ours.query.facts.barcode.is_some() {
            return Ok(Some(ours));
        }
        let title = ours.query.facts.title.clone().unwrap_or_default();
        let mut codes = BTreeSet::new();
        for track in self.store.catalogue_tracks_on(release).await? {
            let Ok(track) = RecordRef::new(Source::Catalogue, RecordKind::Track, track) else { continue };
            // A catalogue that can't be read is no reason not to ask the others.
            let Ok(Some(record)) = catalogue.fetch(&track).await else { continue };
            if record.facts.release_title.is_some_and(|t| same_edition(&t, &title)) {
                codes.extend(record.facts.barcode);
            }
        }
        if codes.len() == 1 {
            ours.query.facts.barcode = codes.pop_first();
        }
        Ok(Some(ours))
    }

    /// A few of the records kept longest, asked for again: a date put right, a new band member [G-334].
    async fn refresh_old(&self, source: Source, report: &mut MatchReport) -> Result<(), MetadataError> {
        let before = UnixMs(crate::scrobble::now().0 - OLD_MS);
        for reference in self.store.records_older(source, before, REFRESHED_PER_PASS).await? {
            let record = match self.source(source)?.fetch(&reference).await {
                Ok(r) => r.filter(|r| !r.payload.is_empty()),
                Err(e) if !matches!(e.class, RetryClass::Permanent) => {
                    report.stopped = Some(e.to_string());
                    return Ok(());
                }
                Err(e) => {
                    warn!(error = %e, ?reference, "a kept record can't be read again; the old one stays");
                    None
                }
            };
            let mut tx = self.store.write().await?;
            if let Some(record) = &record {
                tx.put_record_claims(record).await?;
            }
            if record.as_ref().is_none_or(|r| r.reference != reference) {
                tx.record_looked_at(&reference).await?;
            }
            tx.commit().await?;
            report.refreshed += u32::from(record.is_some());
        }
        Ok(())
    }

    /// Records of linked artists and albums that told them nothing yet (one kept since before the link needs no
    /// request): an artist's names, kind, aliases and
    /// bands; the pages about either.
    async fn fetch_linked(
        &self,
        (source, kind): (Source, RecordKind),
        limit: u32,
        report: &mut MatchReport,
    ) -> Result<(), MetadataError> {
        if report.stopped.is_some() || !self.source(source)?.can().kinds.contains(&kind) {
            return Ok(());
        }
        for reference in self.store.links_unheard(source, kind, limit).await? {
            let record = match self.record(&reference).await {
                Ok(r) => r,
                Err(e) if e.is_passing() => {
                    report.stopped = Some(e.to_string());
                    return Ok(());
                }
                // One record that can't be read keeps nobody else's from being fetched.
                Err(MetadataError::Source(e)) => {
                    warn!(error = %e, ?reference, "a linked record can't be read; left out of this pass");
                    None
                }
                Err(e) => return Err(e),
            };
            if let Some(record) = record {
                let mut tx = self.store.write().await?;
                tx.put_record_claims(&record).await?;
                tx.commit().await?;
                report.artists += u32::from(kind == RecordKind::Artist);
                report.albums += u32::from(kind == RecordKind::ReleaseGroup);
            }
        }
        Ok(())
    }
}

/// The records one question names that are read whole; `None` when we don't know what it asks by.
async fn to_read(
    source: &dyn AnySource,
    ask: Ask,
    ours: &Query,
    read: Read<'_>,
) -> Result<Option<Vec<RecordRef>>, MetadataError> {
    if let (Ask::TagId, Some(id)) = (ask, &ours.facts.mbid) {
        let reference = RecordRef::new(source.name(), RecordKind::Release, id.clone());
        return Ok(Some(reference.into_iter().collect()));
    }
    let Some(q) = ask.query(ours) else { return Ok(None) };
    Ok(Some(match ask {
        Ask::Text => by_text(source, ours, &q, read).await?,
        Ask::TrackIds => holding_ours(ours, source.find(&q, MAX_HOLDING).await?),
        Ask::TagId | Ask::Barcode => worth_reading(ours, source.find(&q, MAX_HITS).await?),
    }))
}

/// The question by the barcode of a streamed album, which goes with the one by text.
fn told_barcode(q: &Query) -> Option<Query> {
    let barcode = q.facts.barcode.clone().filter(|_| q.partial)?;
    let facts = Facts { barcode: Some(barcode), ..Facts::default() };
    Some(Query { kind: q.kind, facts, tracks: Vec::new(), partial: true })
}

/// The hits of the question by text, and by the barcode of a streamed album, that are read whole.
async fn by_text(
    source: &dyn AnySource,
    ours: &Query,
    asked: &Query,
    read: Read<'_>,
) -> Result<Vec<RecordRef>, MetadataError> {
    let titled = |h: &Record| same_title(&ours.facts, &h.facts) || shares_barcode(ours, h);
    if let Read::Titled(Some(told)) = read {
        return Ok(worth_reading(ours, told.iter().filter(|h| titled(h)).cloned().collect()));
    }
    let mut hits = source.find(asked, MAX_HITS).await?;
    if let Some(barcode) = told_barcode(ours) {
        hits.extend(source.find(&barcode, MAX_HITS).await?);
    }
    if matches!(read, Read::Titled(_)) {
        hits.retain(titled);
    }
    Ok(worth_reading(ours, hits))
}

/// The hits of the question by our tracks' ids that are read whole: those with our title, and a few others when our
/// tracks are enough to ask a person about one (`rules::release`).
fn holding_ours(ours: &Query, hits: Vec<Record>) -> Vec<RecordRef> {
    let (titled, others): (Vec<Record>, Vec<Record>) =
        hits.into_iter().partition(|h| same_title(&ours.facts, &h.facts));
    let few = if ours.tracks.len() < PROOF_TRACKS { 0 } else { MAX_UNTITLED };
    let mut read = worth_reading(ours, titled);
    read.extend(worth_reading(ours, others).into_iter().take(few));
    read
}

/// The hits worth a full fetch, the likeliest first: our barcode, our title, then about as many tracks as ours.
/// Those by one of our artists go before the rest; the source's own order breaks ties.
fn worth_reading(ours: &Query, hits: Vec<Record>) -> Vec<RecordRef> {
    let core = |f: &Facts| {
        let title = chorus_metadata::rules::album_title::album_title(f.title.as_deref().unwrap_or_default());
        fold(title.core_key().as_str())
    };
    let wanted = core(&ours.facts);
    let count = u32::try_from(ours.tracks.len()).unwrap_or(u32::MAX);
    let key = |a: &String| fold(NameKey::artist(a).as_str());
    let artists: Vec<String> = ours.facts.artists.iter().map(key).collect();
    let mut hits: Vec<Record> = hits;
    hits.sort_by_key(|h| {
        let theirs = h.facts.track_count.unwrap_or(count);
        // Fewer tracks than ours can't be our edition.
        // How many of its songs were streamed says nothing about the album.
        let apart = if ours.partial { 0 } else { theirs.abs_diff(count) };
        let by_ours = h.facts.artists.iter().any(|a| artists.contains(&key(a)));
        (!shares_barcode(ours, h), core(&h.facts) != wanted, !by_ours, theirs < count, apart)
    });
    hits.into_iter().map(|h| h.reference).collect()
}

/// The links of a sure match, and the reason they are made.
fn plan(ours: &ReleaseFacts, found: &Looked, sure: &SureMatch, book: &AliasBook) -> (Vec<SourceLink>, Reason) {
    let (record, judged) = (&found.records[sure.basis], &found.judged[sure.basis]);
    let confidence = judged.judgement.confidence();
    let method = album_method(judged);
    let link = |entity, id, record: RecordRef, method| SourceLink { entity, id, record, method, confidence };
    let mut links = vec![link(EntityKind::ReleaseGroup, ours.group, sure.group.clone(), method)];
    if sure.edition {
        links.push(link(EntityKind::Release, ours.release, record.reference.clone(), method));
    }
    let source = record.reference.source;
    for r in &sure.recordings {
        let tagged = ours.query.tracks[r.ours].mbid.as_deref() == Some(r.external_id.as_str());
        let method = match r.fit {
            TrackFit::Id if tagged => LinkMethod::TagId,
            TrackFit::Id => LinkMethod::Isrc,
            TrackFit::Aligned | TrackFit::Placed | TrackFit::Unmeasured => LinkMethod::Alignment,
        };
        if let Ok(reference) = RecordRef::new(source, RecordKind::Recording, r.external_id.clone()) {
            links.push(link(EntityKind::Recording, ours.recordings[r.ours], reference, method));
        }
    }
    for (id, theirs) in credited(record, &ours.artists, book) {
        links.push(link(EntityKind::Artist, id, theirs, method));
    }
    let why = Reason {
        actor: Actor::Auto,
        evidence: judged.judgement.evidence.clone(),
        confidence: Some(confidence),
        scorer: Some(RULE_SET),
        features: serde_json::to_value(&judged.judgement.features).ok(),
    };
    (links, why)
}

/// Which of the record's artists ours are: the credit prints our name for them, or the source's own; else the only
/// one the book knows under our name.
pub(super) fn credited(record: &Record, ours: &[(i64, String)], book: &AliasBook) -> Vec<(i64, RecordRef)> {
    let key = |s: &str| fold(NameKey::artist(s).as_str());
    let credit = || record.related(Related::CreditedArtist);
    let named = |name: &String| {
        let printed = credit()
            .find(|a| key(&a.name) == key(name) || a.credited_as.as_deref().is_some_and(|c| key(c) == key(name)));
        printed.or_else(|| {
            let mut known = credit().filter(|a| book.same(name, &a.name));
            known.next().filter(|_| known.next().is_none())
        })
    };
    ours.iter().filter_map(|(id, name)| Some((*id, named(name)?.reference.clone()))).collect()
}

/// The strongest reason behind an album's link.
fn album_method(judged: &Judged) -> LinkMethod {
    let evidence = &judged.judgement.evidence;
    if evidence.iter().any(|e| matches!(e, Evidence::Mbid { .. })) {
        LinkMethod::TagId
    } else if evidence.iter().any(|e| matches!(e, Evidence::Barcode { .. })) {
        LinkMethod::Barcode
    } else if judged.alignment.pairs.iter().any(|p| p.fit == TrackFit::Id) {
        LinkMethod::Isrc
    } else {
        LinkMethod::Alignment
    }
}

/// A candidate as the inbox shows it.
pub(super) fn candidate(record: &Record, judged: &Judged) -> LinkCandidate {
    LinkCandidate {
        record: record.reference.clone(),
        confidence: judged.judgement.confidence(),
        shown: shown(record, Some(judged)),
    }
}

/// The facts a person compares candidates by.
pub(super) fn shown(record: &Record, judged: Option<&Judged>) -> Value {
    let first = |f| record.values(FieldId::Release(f)).next().map(str::to_owned);
    json!({
        "title": record.facts.title,
        "artist": record.facts.credit,
        "date": record.facts.date.map(|d| d.to_string()),
        "country": first(ReleaseField::Country),
        "format": first(ReleaseField::MediumFormat),
        "tracks": record.facts.track_count,
        "url": record.reference.web_url(),
        "why": judged.map(|j| j.judgement.why.text()),
        "features": judged.and_then(|j| serde_json::to_value(&j.judgement.features).ok()),
    })
}
