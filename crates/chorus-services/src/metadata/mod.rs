//! The metadata use cases (METADATA.md §6.4, §11): ask the sources, match the library's releases
//! with theirs, and show or correct what each source says.
//!
//! * [`Metadata`] holds the sources chorus-server wired (shared clients, so the background sweep
//!   and a person's request obey one rate limit) and keeps every record it fetches.
//! * [`matching`]: which release of a source ours is; the background sweep.
//! * [`by_map`]: who an artist is, by the map of music.
//! * [`by_page`]: who an artist is, by their page on Spotify.
//! * [`catalogue`]: which catalogue track a song is.
//! * [`albums`]: a whole album and an artist's albums, from the first source that has them.
//! * [`numbers`]: which place each song has on its album.
//! * [`identify`]: which recording a file sounds like.
//! * [`untagged`]: which song a file without tags is.
//! * [`pictures`]: articles, covers and portraits.
//! * [`words`]: genres from the words people tag music with.
//! * [`about`]: who and what a page outside the library is, and the text about it.
//!
//! Sources arrive as [`AnySource`]: the port of `chorus_metadata::lookup` made object-safe, so a
//! list can hold different ones.

pub mod about;
#[cfg(test)]
mod about_tests;
pub mod albums;
mod asking;
pub mod by_map;
pub mod by_page;
#[cfg(test)]
mod by_page_tests;
mod called;
pub mod catalogue;
pub use chorus_metadata::hearing::Heard;
pub use chorus_metadata::lookup::{DiscFound, Query, Record, Related};
pub use chorus_metadata::model::Facts;
pub use chorus_metadata::rules::release::Judged;
pub use matching::LookedUp;
pub mod explore;
#[cfg(any(test, feature = "test-util"))]
pub mod fixed;
pub mod genres;
pub mod identify;
pub mod matching;
#[cfg(test)]
mod matching_tests;
pub mod neighbours;
#[cfg(test)]
mod neighbours_tests;
pub mod numbers;
pub mod pictures;
#[cfg(test)]
mod pictures_tests;
mod readings;
pub mod relations;
pub mod songs;
#[cfg(test)]
mod songs_tests;
pub mod untagged;
mod which;
pub mod words;
#[cfg(test)]
mod words_tests;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use chorus_domain::retry::RetryClass;
use chorus_domain::time::UnixMs;
use chorus_metadata::aliases::{AliasBook, Relation};
use chorus_metadata::lookup::{Capabilities, GenreShare, MetadataSource, SourceError, Together};
use chorus_metadata::model::{ArtistField, FieldId, RecordKind, RecordRef, Source};
use chorus_metadata::relations::Relations;
use chorus_metadata::words::PeoplesWords;
use chorus_store::{Store, StoreError};
use tracing::warn;

use crate::discover::cache::AnswerCache;
use crate::hearing::HearingError;

/// Artists of one credit whose records are read to learn their other names.
const MAX_NAMED: usize = 2;

/// A kept record is used again for this long before the source is asked anew.
const FRESH_MS: i64 = 30 * 24 * 3_600_000;

/// A boxed answer of a source.
pub type Answer<'a, T> = Pin<Box<dyn Future<Output = Result<T, SourceError>> + Send + 'a>>;

/// The hits several questions share.
type Hits = Arc<Vec<Record>>;

/// Any [`MetadataSource`], object-safe.
pub trait AnySource: Send + Sync {
    fn name(&self) -> Source;
    fn can(&self) -> Capabilities;
    fn fetch<'a>(&'a self, reference: &'a RecordRef) -> Answer<'a, Option<Record>>;
    fn read(&self, reference: &RecordRef, payload: &str) -> Result<Record, SourceError>;
    fn find<'a>(&'a self, query: &'a Query, limit: usize) -> Answer<'a, Vec<Record>>;
    fn find_any<'a>(&'a self, queries: &'a [Query]) -> Answer<'a, Option<Vec<Record>>>;
    fn inside<'a>(&'a self, of: &'a RecordRef, limit: usize) -> Answer<'a, Vec<Record>>;
    fn best_known<'a>(&'a self, artist: &'a RecordRef, limit: usize) -> Answer<'a, Vec<Record>>;
    fn artists_at<'a>(&'a self, pages: &'a [String]) -> Answer<'a, Vec<(String, String)>>;
    fn album_of_disc<'a>(&'a self, disc_id: &'a str, barcode: Option<&'a str>) -> Answer<'a, Option<DiscFound>>;
    fn genres_of<'a>(&'a self, kind: RecordKind, ids: &'a [String]) -> Answer<'a, Vec<(String, Vec<GenreShare>)>>;
    fn relations_of<'a>(&'a self, of: &'a RecordRef, kept: Option<&'a str>) -> Answer<'a, Option<Relations>>;
}

impl<S: MetadataSource> AnySource for S {
    fn name(&self) -> Source {
        self.source()
    }
    fn can(&self) -> Capabilities {
        self.capabilities()
    }
    fn fetch<'a>(&'a self, reference: &'a RecordRef) -> Answer<'a, Option<Record>> {
        Box::pin(self.by_id(reference))
    }
    fn read(&self, reference: &RecordRef, payload: &str) -> Result<Record, SourceError> {
        self.decode(reference, payload)
    }
    fn album_of_disc<'a>(&'a self, disc_id: &'a str, barcode: Option<&'a str>) -> Answer<'a, Option<DiscFound>> {
        Box::pin(self.of_disc(disc_id, barcode))
    }
    fn find<'a>(&'a self, query: &'a Query, limit: usize) -> Answer<'a, Vec<Record>> {
        Box::pin(self.candidates(query, limit))
    }
    fn find_any<'a>(&'a self, queries: &'a [Query]) -> Answer<'a, Option<Vec<Record>>> {
        Box::pin(self.candidates_of_any(queries))
    }
    fn inside<'a>(&'a self, of: &'a RecordRef, limit: usize) -> Answer<'a, Vec<Record>> {
        Box::pin(self.contents(of, limit))
    }
    fn best_known<'a>(&'a self, artist: &'a RecordRef, limit: usize) -> Answer<'a, Vec<Record>> {
        Box::pin(MetadataSource::best_known(self, artist, limit))
    }
    fn artists_at<'a>(&'a self, pages: &'a [String]) -> Answer<'a, Vec<(String, String)>> {
        Box::pin(MetadataSource::artists_at(self, pages))
    }
    fn genres_of<'a>(&'a self, kind: RecordKind, ids: &'a [String]) -> Answer<'a, Vec<(String, Vec<GenreShare>)>> {
        Box::pin(self.genres(kind, ids))
    }
    fn relations_of<'a>(&'a self, of: &'a RecordRef, kept: Option<&'a str>) -> Answer<'a, Option<Relations>> {
        Box::pin(self.relations(of, kept))
    }
}

/// Why a metadata call failed.
#[derive(Debug, thiserror::Error)]
pub enum MetadataError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Source(#[from] SourceError),
    #[error("the source {0} is off on this server")]
    Off(Source),
    #[error("{0} not found")]
    NotFound(&'static str),
    #[error("reading the audio: {0}")]
    Hearing(#[from] HearingError),
}

impl MetadataError {
    /// The source is down or asked us to wait: try again later, nothing was learned.
    pub const fn is_passing(&self) -> bool {
        match self {
            Self::Source(e) => !matches!(e.class, RetryClass::Permanent),
            Self::Store(_) | Self::Off(_) | Self::NotFound(_) | Self::Hearing(_) => false,
        }
    }
}

/// The sources wired to this server, over its library.
#[derive(Clone)]
pub struct Metadata {
    store: Store,
    sources: Vec<Arc<dyn AnySource>>,
    gallery: Option<pictures::Gallery>,
    identifier: Option<identify::Identifier>,
    words: Option<Arc<dyn PeoplesWords>>,
    /// AcoustID and Discogs are asked about files without tags too, by themselves: only where the owner chose it.
    untagged_outside: bool,
    /// Lists of albums and editions, which no source document holds.
    lists: Arc<AnswerCache<RecordRef, Vec<Record>>>,
    /// [`Self::alias_book`], and when the last record in it was fetched.
    names: Arc<tokio::sync::Mutex<(Arc<AliasBook>, UnixMs)>>,
    /// Whose the pages outside the library are, by [`about`]'s keys.
    known: Arc<AnswerCache<String, RecordRef>>,
}

impl std::fmt::Debug for Metadata {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<Source> = self.sources.iter().map(|s| s.name()).collect();
        f.debug_struct("Metadata").field("sources", &names).finish_non_exhaustive()
    }
}

impl Metadata {
    pub fn new(store: Store, sources: Vec<Arc<dyn AnySource>>) -> Self {
        let (lists, known) = Default::default();
        Self {
            store,
            sources,
            gallery: None,
            identifier: None,
            words: None,
            untagged_outside: false,
            lists,
            names: Arc::new(tokio::sync::Mutex::new((Arc::default(), UnixMs(0)))),
            known,
        }
    }

    /// The sources that are on, the picture and sound ones included.
    pub fn on(&self) -> Vec<Source> {
        let others = self.gallery.iter().flat_map(pictures::Gallery::names);
        let others = others.chain(self.identifier.iter().map(identify::Identifier::name));
        let all: std::collections::BTreeSet<Source> = self.sources.iter().map(|s| s.name()).chain(others).collect();
        all.into_iter().collect()
    }

    /// The source, if it is on.
    fn source(&self, source: Source) -> Result<&dyn AnySource, MetadataError> {
        self.sources.iter().find(|s| s.name() == source).map(AsRef::as_ref).ok_or(MetadataError::Off(source))
    }

    /// The album an audio CD is, with all its songs, and which of its discs. `None`: MusicBrainz doesn't know it.
    pub async fn album_of_disc(
        &self,
        disc_id: &str,
        barcode: Option<&str>,
    ) -> Result<Option<(Record, u32)>, MetadataError> {
        let Some(found) = self.source(Source::MusicBrainz)?.album_of_disc(disc_id, barcode).await? else {
            return Ok(None);
        };
        Ok(self.record(&found.release).await?.map(|album| (album, found.disc)))
    }

    /// A source's record: the kept one while it is fresh, else asked for and kept. MusicBrainz
    /// follows its own merges, so the record's id may differ from the one asked for.
    pub async fn record(&self, reference: &RecordRef) -> Result<Option<Record>, MetadataError> {
        let source = self.source(reference.source)?;
        let now = crate::scrobble::now();
        if let Some((payload, at)) = self.store.source_record(reference).await?
            && is_fresh(at, now)
        {
            return Ok(Some(source.read(reference, &payload)?));
        }
        let Some(record) = source.fetch(reference).await? else { return Ok(None) };
        if !record.payload.is_empty() {
            let mut tx = self.store.write().await?;
            tx.put_record(&record).await?;
            tx.commit().await?;
        }
        Ok(Some(record))
    }

    /// Ask several questions in few requests: for each, every hit any of those asked with it had; `None` for one
    /// that must be asked by itself. When the source fails, so are the rest.
    async fn find_together(&self, source: Source, queries: &[Query]) -> Result<Vec<Option<Hits>>, MetadataError> {
        let source = self.source(source)?;
        let mut told: Vec<Option<Hits>> = vec![None; queries.len()];
        let mut parts = Together::of(queries.len());
        while let Some(part) = parts.take() {
            match source.find_any(&queries[part.clone()]).await {
                Ok(Some(hits)) => told[part].fill(Some(Arc::new(hits))),
                Ok(None) => parts.halve(&part),
                Err(e) if e.class == RetryClass::Permanent => {
                    warn!(error = %e, "the source refused several questions together; they are asked one by one");
                }
                Err(_) => break,
            }
        }
        Ok(told)
    }

    /// Other spellings and band members, from the artist records kept (METADATA.md §8.1). The
    /// full book, with the catalogue's and the listens' names, is G-307.
    ///
    /// Kept: reading every record took seconds, for each song somebody played. Only what was fetched since is read.
    pub async fn alias_book(&self) -> Result<Arc<AliasBook>, MetadataError> {
        let mut kept = self.names.lock().await;
        let (book, since) = &mut *kept;
        let fetched = self.store.source_records(RecordKind::Artist, *since).await?;
        // Those of the last moment are read again: another may have come in the same one.
        *since = fetched.iter().map(|r| r.2).max().unwrap_or(*since);
        if fetched.is_empty() {
            return Ok(book.clone());
        }
        let known = Arc::make_mut(book);
        for (reference, payload, _) in fetched {
            // Their artist records list neighbours and no names.
            if matches!(reference.source, Source::ListenBrainz | Source::Catalogue) {
                continue;
            }
            let Ok(source) = self.source(reference.source) else { continue };
            let Ok(artist) = source.read(&reference, &payload) else { continue };
            names(&artist, known);
        }
        Ok(book.clone())
    }

    /// The book with what the artists that `record` credits are called, where it credits none by a name of `ours`:
    /// it may write them in another script. `None` when there is nothing to learn.
    pub(super) async fn learn_names(
        &self,
        record: &Record,
        ours: &[String],
        book: &AliasBook,
    ) -> Result<Option<AliasBook>, MetadataError> {
        let credit = || record.related(Related::CreditedArtist);
        let is_ours = |name: &str| ours.iter().any(|o| book.same(o, name));
        if ours.is_empty() || credit().any(|a| is_ours(&a.name) || a.credited_as.as_deref().is_some_and(is_ours)) {
            return Ok(None);
        }
        let mut more = None;
        for artist in credit().take(MAX_NAMED) {
            match self.record(&artist.reference).await {
                Ok(Some(artist)) => names(&artist, more.get_or_insert_with(|| book.clone())),
                Ok(None) => {}
                Err(MetadataError::Source(e)) if e.class == RetryClass::Permanent => {
                    warn!(error = %e, "an artist's record can't be read; their other names stay unknown");
                }
                Err(e) => return Err(e),
            }
        }
        Ok(more)
    }
}

/// What an artist's record says of names, into `book`.
fn names(artist: &Record, book: &mut AliasBook) {
    let Some(name) = artist.facts.title.as_deref() else { return };
    let aliases = artist.values(FieldId::Artist(ArtistField::Alias)).map(|a| (a, name, Relation::Same));
    let members = artist.related(Related::Member).map(|m| (m.name.as_str(), name, Relation::BandMember));
    for (a, b, relation) in aliases.chain(members) {
        // Only stream sources are refused, and they have no artist records.
        let _ = book.add(a, b, relation, artist.reference.source);
    }
}

const fn is_fresh(at: UnixMs, now: UnixMs) -> bool {
    now.0 - at.0 < FRESH_MS
}
