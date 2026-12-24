//! Fetching what the sources have about artists and albums beyond a match [G-102, G-247]:
//! articles (through the Wikidata items MusicBrainz names) and pictures (docs/design/COVER-ART.md
//! §Fetched pictures, docs/design/ARTIST-INFO.md).
//!
//! * A release with a cover of its own (in its files or folder) is never asked about. One without
//!   is asked for by its MusicBrainz release, then by its album's, whose picture then stands for
//!   every edition without one.
//! * An artist no source knows yet is looked for by name, and taken only when an album of theirs here
//!   tells them from their namesakes (the source's own check).
//! * One the listens name with a MusicBrainz id is linked to it as a guess, which joins no two artists.
//! * An artist's portrait comes from the first source that has one, in the order they are wired.
//! * "None" is remembered and asked again later (`lookup_cache`). A source that is down or refuses
//!   us is left alone for the rest of the pass; the others go on.

use std::collections::BTreeSet;
use std::sync::Arc;

use chorus_domain::id::Id;
use chorus_domain::retry::RetryClass;
use chorus_metadata::lookup::{Query, Related, SourceError};
use chorus_metadata::model::{ArtistField, EntityKind, Facts, FieldId, LinkMethod, RecordKind, RecordRef, Source};
use chorus_metadata::normal::NameKey;
use chorus_metadata::picture::{Picture, PictureSource};
use chorus_metadata::weblink::WebLink;
use chorus_store::{LookupAnswer, NewPicture, PictureOf, SourceLink};
use tracing::{debug, info, warn};

use super::{Answer, Metadata, MetadataError};
use crate::art::{self, ArtCache};

/// Any [`PictureSource`], object-safe.
pub trait AnyPictures: Send + Sync {
    fn name(&self) -> Source;
    fn has(&self, reference: &RecordRef) -> bool;
    fn fetch<'a>(&'a self, reference: &'a RecordRef) -> Answer<'a, Option<Picture>>;
}

impl<S: PictureSource> AnyPictures for S {
    fn name(&self) -> Source {
        self.source()
    }
    fn has(&self, reference: &RecordRef) -> bool {
        self.pictures(reference)
    }
    fn fetch<'a>(&'a self, reference: &'a RecordRef) -> Answer<'a, Option<Picture>> {
        Box::pin(self.front(reference))
    }
}

/// Where pictures come from, and the cache that keeps their bytes.
#[derive(Clone)]
pub(super) struct Gallery {
    art: ArtCache,
    /// In order of preference for artists; each says what it has pictures of.
    sources: Vec<Arc<dyn AnyPictures>>,
}

impl Gallery {
    pub(super) fn names(&self) -> impl Iterator<Item = Source> {
        self.sources.iter().map(|s| s.name())
    }
}

/// How sure a name with one of their albums is: an album may share its title with a namesake's.
const BY_NAME: f64 = 0.9;
/// How sure the id of the listens is of an artist (measured, `Store::artists_heard_as`: 99 of 100; some
/// room is left for a library with more namesakes).
const HEARD_AS: f64 = 0.95;

/// Titles sent with an artist's name (said in docs/DEPLOY.md).
const ALBUMS_SENT: usize = 3;

/// What a pass did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GatherReport {
    /// Questions sent out, pictures and articles together.
    pub asked: u32,
    pub articles: u32,
    pub covers: u32,
    pub portraits: u32,
    /// Kept pictures whose files were gone (the art cache was deleted): asked for again.
    pub lost: u32,
    /// The sources that failed, each with why.
    pub stopped: Vec<(Source, String)>,
}

impl GatherReport {
    fn is_down(&self, source: Source) -> bool {
        self.stopped.iter().any(|(s, _)| *s == source)
    }

    /// The limit was reached: there may be more to ask now.
    pub const fn is_full(&self, limit: u32) -> bool {
        self.asked >= limit
    }
}

impl Metadata {
    /// Fetch pictures too, keeping them in `art`.
    #[must_use]
    pub fn with_pictures(mut self, art: ArtCache, sources: Vec<Arc<dyn AnyPictures>>) -> Self {
        self.gallery = Some(Gallery { art, sources });
        self
    }

    /// Whether there is anything to gather: an article or a picture source is on.
    pub fn gathers(&self) -> bool {
        self.source(Source::Wikidata).is_ok() || self.gallery.as_ref().is_some_and(|g| !g.sources.is_empty())
    }

    /// One pass: articles of the items MusicBrainz names, then covers, then portraits, at most
    /// `limit` questions together.
    pub async fn gather_pass(&self, limit: u32) -> Result<GatherReport, MetadataError> {
        let mut report = GatherReport::default();
        if self.source(Source::MusicBrainz).is_ok() {
            self.follow_listens(limit, &mut report).await?;
        }
        if self.source(Source::Wikidata).is_ok() {
            self.follow_items(limit, &mut report).await?;
            self.find_by_name(limit, &mut report).await?;
        }
        if let Some(gallery) = &self.gallery {
            report.lost = self.forget_lost(&gallery.art).await?;
            self.gather_covers(gallery, limit, &mut report).await?;
            self.gather_portraits(gallery, limit, &mut report).await?;
        }
        if report != GatherReport::default() {
            info!(
                asked = report.asked,
                articles = report.articles,
                covers = report.covers,
                portraits = report.portraits,
                lost = report.lost,
                stopped = ?report.stopped,
                "artist and album information"
            );
        }
        Ok(report)
    }

    /// What MusicBrainz says of the artists it isn't linked to, by the id their listens came with.
    async fn follow_listens(&self, limit: u32, report: &mut GatherReport) -> Result<(), MetadataError> {
        for (artist, id) in self.store.artists_heard_as().await? {
            if report.is_full(limit) {
                return Ok(());
            }
            let Ok(record) = RecordRef::new(Source::MusicBrainz, RecordKind::Artist, id) else { continue };
            report.asked += 1;
            let (entity, id, method) = (EntityKind::Artist, artist.raw(), LinkMethod::Text);
            let link = SourceLink { entity, id, record, method, confidence: HEARD_AS };
            if !self.keep_item(&link, report).await? {
                return Ok(());
            }
        }
        Ok(())
    }

    /// Link artists and albums to the Wikidata items their MusicBrainz records name, with what the
    /// items say. A link is made even when the item is gone, so it isn't asked for every pass.
    async fn follow_items(&self, limit: u32, report: &mut GatherReport) -> Result<(), MetadataError> {
        for (entity, id, value) in self.store.wikidata_named(limit).await? {
            let Some(item) = WebLink::parse(&value).and_then(|l| l.wikidata_id().map(str::to_owned)) else { continue };
            let kind = if entity == EntityKind::Artist { RecordKind::Artist } else { RecordKind::ReleaseGroup };
            let Ok(record) = RecordRef::new(Source::Wikidata, kind, item) else { continue };
            report.asked += 1;
            // Not a decision: it follows from the MusicBrainz link, and goes with it.
            let link = SourceLink { entity, id, record, method: LinkMethod::Record, confidence: 1.0 };
            if !self.keep_item(&link, report).await? {
                return Ok(());
            }
        }
        Ok(())
    }

    /// Link an entity to its item, with what the item says; `false` when the source is down.
    async fn keep_item(&self, link: &SourceLink, report: &mut GatherReport) -> Result<bool, MetadataError> {
        let record = match self.record(&link.record).await {
            Ok(r) => r,
            Err(MetadataError::Source(e)) if e.class == RetryClass::Permanent => {
                warn!(error = %e, "an item can't be read; linked without its article");
                None
            }
            Err(MetadataError::Source(e)) => {
                report.stopped.push((e.origin, e.message));
                return Ok(false);
            }
            Err(e) => return Err(e),
        };
        let mut tx = self.store.write().await?;
        if link.entity == EntityKind::Artist && link.method == LinkMethod::Record {
            tx.drop_artist_guess(Id::from_raw(link.id), link.record.source).await?;
        }
        tx.link_unjournaled(link).await?;
        if let Some(record) = record {
            tx.put_record_claims(&record).await?;
            report.articles += 1;
        }
        tx.commit().await?;
        Ok(true)
    }

    /// Look for artists nothing is linked to by their name and albums.
    async fn find_by_name(&self, limit: u32, report: &mut GatherReport) -> Result<(), MetadataError> {
        const SOURCE: Source = Source::Wikidata;
        let source = self.source(SOURCE)?;
        for mut a in self.store.artists_to_find().await? {
            a.albums.truncate(ALBUMS_SENT);
            // The albums are part of the question: two artists of ours may share a name.
            let albums: Vec<String> = a.albums.iter().map(|t| NameKey::text(t).into_string()).collect();
            let key = format!("named:{}:{}", NameKey::artist(&a.name).as_str(), albums.join("|"));
            if report.is_full(limit) || report.is_down(SOURCE) {
                return Ok(());
            }
            if !self.store.lookup_due(SOURCE, &key).await? {
                continue;
            }
            report.asked += 1;
            let album = |title| Facts { release_title: Some(title), ..Facts::default() };
            let query = Query {
                kind: RecordKind::Artist,
                facts: Facts { artists: vec![a.name], ..Facts::default() },
                tracks: a.albums.into_iter().map(album).collect(),
                partial: false,
            };
            let found = match source.find(&query, 1).await {
                Ok(found) => found.into_iter().next(),
                Err(e) if e.class == RetryClass::Permanent => {
                    debug!(error = %e, "an artist can't be looked for by name; treated as not found");
                    None
                }
                Err(e) => {
                    report.stopped.push((e.origin, e.message));
                    return Ok(());
                }
            };
            let answer = if found.is_some() { LookupAnswer::Linked } else { LookupAnswer::NotFound };
            if let Some(found) = found {
                let link = SourceLink {
                    entity: EntityKind::Artist,
                    id: a.artist.raw(),
                    record: found.reference,
                    method: LinkMethod::Text,
                    confidence: BY_NAME,
                };
                if !self.keep_item(&link, report).await? {
                    return Ok(());
                }
            }
            let mut tx = self.store.write().await?;
            tx.put_lookup(SOURCE, &key, answer).await?;
            tx.commit().await?;
        }
        Ok(())
    }

    /// Forget kept pictures whose files are gone, so the rest of the pass asks for them again.
    async fn forget_lost(&self, art: &ArtCache) -> Result<u32, MetadataError> {
        let mut lost = self.store.picture_hashes().await?;
        lost.retain(|h| art.kept(h).is_none());
        if !lost.is_empty() {
            let mut tx = self.store.write().await?;
            tx.forget_pictures(&lost).await?;
            tx.commit().await?;
        }
        Ok(u32::try_from(lost.len()).unwrap_or(u32::MAX))
    }

    async fn gather_covers(&self, g: &Gallery, limit: u32, report: &mut GatherReport) -> Result<(), MetadataError> {
        let mut answered: BTreeSet<i64> = BTreeSet::new();
        for r in self.store.releases_to_picture().await? {
            if report.is_full(limit) {
                return Ok(());
            }
            // Another edition of this album just found the picture that stands for both.
            if answered.contains(&r.group.raw()) || !art::sources(&self.store, &g.art, r.release).await?.is_empty() {
                continue;
            }
            let own = r.release_mbid.and_then(|id| RecordRef::new(Source::MusicBrainz, RecordKind::Release, id).ok());
            let album =
                r.group_mbid.and_then(|id| RecordRef::new(Source::MusicBrainz, RecordKind::ReleaseGroup, id).ok());
            let mut asks: Vec<(PictureOf, RecordRef)> =
                [own.map(|o| (PictureOf::Release(r.release), o)), album.map(|a| (PictureOf::ReleaseGroup(r.group), a))]
                    .into_iter()
                    .flatten()
                    .collect();
            // Last, the catalogue's album of one of its songs (owner, 2026-12-14): after the archive.
            if let Some(song) =
                r.catalogue_track.and_then(|id| RecordRef::new(Source::Catalogue, RecordKind::Track, id).ok())
            {
                asks.extend(self.stand_ins(&song).await.into_iter().map(|a| (PictureOf::Release(r.release), a)));
            }
            for (of, reference) in asks {
                if self.ask_picture(g, of, &reference, report).await? {
                    report.covers += 1;
                    if matches!(of, PictureOf::ReleaseGroup(_)) {
                        answered.insert(r.group.raw());
                    }
                    break;
                }
            }
        }
        Ok(())
    }

    async fn gather_portraits(&self, g: &Gallery, limit: u32, report: &mut GatherReport) -> Result<(), MetadataError> {
        for a in self.store.artists_to_picture().await? {
            if report.is_full(limit) {
                return Ok(());
            }
            let named = [(Source::MusicBrainz, a.mbid), (Source::Wikidata, a.wikidata)];
            let known = named
                .into_iter()
                .filter_map(|(source, id)| RecordRef::new(source, RecordKind::Artist, id?).ok())
                .collect::<Vec<_>>();
            if self.ask_pictures(g, PictureOf::Artist(a.artist), &known, report).await? {
                report.portraits += 1;
                continue;
            }
            // What MusicBrainz names besides: the Spotify page, for the catalogue's portrait.
            let mut more = match known.iter().find(|r| r.source == Source::MusicBrainz) {
                Some(mb) => self.stand_ins(mb).await,
                None => Vec::new(),
            };
            more.extend(self.on_songs(&a.name, &a.songs).await);
            more.retain(|r| !known.contains(r));
            more.dedup();
            if self.ask_pictures(g, PictureOf::Artist(a.artist), &more, report).await? {
                report.portraits += 1;
            }
        }
        Ok(())
    }

    /// The artist of this name as the catalogue credits it on `songs`. The song is known to be the same one, so
    /// a namesake isn't meant: most artists who are only streamed have a name and nothing else.
    async fn on_songs(&self, name: &str, songs: &[String]) -> Vec<RecordRef> {
        let name = NameKey::artist(name);
        let mut found = Vec::new();
        for id in songs {
            let Ok(song) = RecordRef::new(Source::Catalogue, RecordKind::Track, id.clone()) else { continue };
            let record = self.record(&song).await.unwrap_or_else(|e| {
                debug!(error = %e, "a song of the catalogue can't be read; its artist gets no picture through it");
                None
            });
            let credited = record.iter().flat_map(|r| r.related(Related::CreditedArtist));
            found.extend(credited.filter(|a| NameKey::artist(&a.name) == name).map(|a| a.reference.clone()));
        }
        found
    }

    /// [`Metadata::ask_picture`] for each record in turn, until one has a picture; whether one did.
    async fn ask_pictures(
        &self,
        g: &Gallery,
        of: PictureOf,
        references: &[RecordRef],
        report: &mut GatherReport,
    ) -> Result<bool, MetadataError> {
        for reference in references {
            if self.ask_picture(g, of, reference, report).await? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Ask every source that has pictures of such a record, until one answers; whether one did.
    async fn ask_picture(
        &self,
        g: &Gallery,
        of: PictureOf,
        reference: &RecordRef,
        report: &mut GatherReport,
    ) -> Result<bool, MetadataError> {
        let key = picture_key(reference);
        for source in g.sources.iter().filter(|s| s.has(reference)) {
            let name = source.name();
            if report.is_down(name) || !self.store.lookup_due(name, &key).await? {
                continue;
            }
            report.asked += 1;
            let found = match source.fetch(reference).await {
                Ok(p) => p,
                Err(e) if e.class == RetryClass::Permanent => {
                    debug!(error = %e, "a picture can't be had; treated as none");
                    None
                }
                Err(SourceError { message, .. }) => {
                    warn!(source = %name, error = message, "pictures paused until the next pass");
                    report.stopped.push((name, message));
                    continue;
                }
            };
            let kept = match found {
                Some(p) => g.art.keep(&p.bytes).await.map(|k| NewPicture {
                    hash: k.hash,
                    mime: k.mime,
                    size: k.size,
                    page: p.page,
                    credit: p.credit,
                    licence: p.licence,
                }),
                None => None,
            };
            let mut tx = self.store.write().await?;
            let answer = if kept.is_some() { LookupAnswer::Linked } else { LookupAnswer::NotFound };
            tx.put_lookup(name, &key, answer).await?;
            if let Some(p) = &kept {
                tx.put_picture(of, name, p).await?;
            }
            tx.commit().await?;
            if kept.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The picture of a record that isn't the library's (an album on an artist's page, an artist
    /// suggested on Discover; owner, 2026-12-14: they showed a letter where a cover belongs), from
    /// the first source that has one, else from what the record names: an artist's Wikidata item
    /// and Spotify page (the catalogue file). Fetched once and kept in the art cache; "none" is
    /// remembered like the background pass's (`lookup_cache`, the same keys), so a page shown
    /// again asks nobody. `None` when nobody has one, or pictures are off.
    ///
    /// # Errors
    /// A store error, or [`MetadataError::Source`] when a source that may have it couldn't answer
    /// now ([`MetadataError::is_passing`]) and no other had one: that is not "none" [G-440].
    pub async fn outside_picture(&self, reference: &RecordRef) -> Result<Option<std::path::PathBuf>, MetadataError> {
        let Some(g) = &self.gallery else { return Ok(None) };
        let key = picture_key(reference);
        if let Some(kept) = g.art.remembered(&key).await {
            return Ok(Some(kept));
        }
        let mut unanswered = None;
        if let Some(bytes) = self.fetch_outside(g, reference, &mut unanswered).await? {
            return Ok(g.art.remember(&key, &bytes).await);
        }
        let stand_ins = match self.stand_in_records(reference).await {
            Ok(found) => found,
            Err(MetadataError::Source(e)) if e.class != RetryClass::Permanent => {
                unanswered.get_or_insert(e);
                Vec::new()
            }
            Err(e) => {
                debug!(error = %e, "no record to find a picture through");
                Vec::new()
            }
        };
        for r in &stand_ins {
            if let Some(bytes) = self.fetch_outside(g, r, &mut unanswered).await? {
                return Ok(g.art.remember(&key, &bytes).await);
            }
        }
        unanswered.map_or(Ok(None), |e| Err(e.into()))
    }

    /// The bytes of `reference`'s picture from the first source that has it and isn't known to
    /// have none. A source that fails now is passed over and kept in `unanswered` (the first one).
    async fn fetch_outside(
        &self,
        g: &Gallery,
        reference: &RecordRef,
        unanswered: &mut Option<SourceError>,
    ) -> Result<Option<Vec<u8>>, MetadataError> {
        let key = picture_key(reference);
        for source in g.sources.iter().filter(|s| s.has(reference)) {
            let name = source.name();
            if !self.store.lookup_due(name, &key).await? {
                continue;
            }
            match source.fetch(reference).await {
                Ok(Some(p)) => return Ok(Some(p.bytes)),
                Ok(None) => {}
                Err(e) if e.class == RetryClass::Permanent => debug!(error = %e, "a picture can't be had"),
                Err(e) => {
                    debug!(source = %name, error = %e, "no picture now; asked again next time");
                    unanswered.get_or_insert(e);
                    continue;
                }
            }
            let mut tx = self.store.write().await?;
            tx.put_lookup(name, &key, LookupAnswer::NotFound).await?;
            tx.commit().await?;
        }
        Ok(None)
    }

    /// [`Metadata::stand_in_records`], best effort: a source that can't answer names none.
    async fn stand_ins(&self, reference: &RecordRef) -> Vec<RecordRef> {
        self.stand_in_records(reference).await.unwrap_or_else(|e| {
            debug!(error = %e, "no record to find a picture through");
            Vec::new()
        })
    }

    /// Records that may picture this one when it has no picture of its own: a MusicBrainz
    /// artist's Wikidata item and Spotify page, a catalogue song's album.
    async fn stand_in_records(&self, reference: &RecordRef) -> Result<Vec<RecordRef>, MetadataError> {
        let wanted = matches!(
            (reference.source, reference.kind),
            (Source::MusicBrainz, RecordKind::Artist) | (Source::Catalogue, RecordKind::Track)
        );
        if !wanted {
            return Ok(Vec::new());
        }
        let Some(record) = self.record(reference).await? else { return Ok(Vec::new()) };
        if reference.kind == RecordKind::Track {
            return Ok(record.group().map(|g| g.reference.clone()).into_iter().collect());
        }
        let links = record.values(FieldId::Artist(ArtistField::Link)).filter_map(WebLink::parse).collect::<Vec<_>>();
        let wikidata = links.iter().filter_map(|l| l.wikidata_id()).map(|q| (Source::Wikidata, q));
        let spotify = links.iter().filter_map(|l| l.spotify_artist()).map(|id| (Source::Catalogue, id));
        Ok(wikidata.chain(spotify).filter_map(|(s, id)| RecordRef::new(s, RecordKind::Artist, id).ok()).collect())
    }
}

/// How a record's picture question is named in `lookup_cache` (the background pass's too).
fn picture_key(reference: &RecordRef) -> String {
    format!("front:{}:{}", reference.kind.as_str(), reference.external_id())
}
