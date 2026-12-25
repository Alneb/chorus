//! What there is to read about an artist or album the library doesn't have [G-373]: which of
//! MusicBrainz's a page is, and the text and links behind that (docs/design/ARTIST-INFO.md §Outside
//! the library). No streaming provider is asked.
//!
//! * A page is its artist's when MusicBrainz links it to one artist, else when one artist of that name
//!   made an album that is on the page: never by the name alone.
//! * Whose a page is, is remembered for a while; "nobody's" for a week and longer (`lookup_cache`). The
//!   records are kept like every other.

use std::collections::{BTreeMap, BTreeSet};

use chorus_domain::entity::Recording;
use chorus_domain::id::Id;
use chorus_metadata::lookup::{Record, Related};
use chorus_metadata::model::{ArtistField, FieldId, RecordKind, RecordRef, ReleaseGroupField, Source};
use chorus_metadata::normal::NameKey;
use chorus_metadata::rules::release::is_plain_album;
use chorus_metadata::weblink::WebLink;
use chorus_store::LookupAnswer;

use super::albums::album_key;
use super::{Metadata, MetadataError};
use crate::info::About;

/// An artist's albums asked about, one after the other, to learn who they are.
const ALBUMS_ASKED: usize = 3;

/// An artist's page outside MusicBrainz.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArtistPage {
    /// Its web address, the ways MusicBrainz may write it.
    pub addresses: Vec<String>,
    /// The name and albums on it; empty when it wasn't read lately.
    pub name: String,
    pub albums: Vec<String>,
}

/// An album's page outside MusicBrainz.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AlbumPage {
    pub title: String,
    pub artists: Vec<String>,
    /// "album", "single", "ep"…
    pub kind: Option<String>,
}

impl Metadata {
    /// The text about a MusicBrainz artist or album and the pages it names. Empty when MusicBrainz is
    /// off or has no such record.
    pub async fn about(&self, reference: &RecordRef) -> Result<About, MetadataError> {
        if self.source(reference.source).is_err() {
            return Ok(About::default());
        }
        let Some(record) = self.record(reference).await? else { return Ok(About::default()) };
        let item = match item_of(&record) {
            Some(item) if self.source(Source::Wikidata).is_ok() => match self.record(&item).await {
                Err(e) if !e.is_passing() && matches!(e, MetadataError::Source(_)) => None,
                answer => answer?,
            },
            _ => None,
        };
        Ok(About::of_records(&record, item.as_ref()))
    }

    /// The story of a song: the article about the work it performs. Empty for a song without one, for one that performs
    /// several (a medley), and while Wikidata is off.
    pub async fn about_song(&self, song: Id<Recording>) -> Result<About, MetadataError> {
        const SOURCE: Source = Source::Wikidata;
        let works = self.store.work_ids(song).await?;
        let ([work], Ok(_)) = (&works[..], self.source(SOURCE)) else { return Ok(About::default()) };
        let Ok(reference) = RecordRef::new(SOURCE, RecordKind::Work, work.clone()) else { return Ok(About::default()) };
        // Most songs have no article: that is asked once in a while only.
        let key = format!("work:{work}");
        if !self.store.lookup_due(SOURCE, &key).await? {
            return Ok(About::default());
        }
        if let Some(item) = self.record(&reference).await? {
            return Ok(About::of_song(&item));
        }
        let mut tx = self.store.write().await?;
        tx.put_lookup(SOURCE, &key, LookupAnswer::NotFound).await?;
        tx.commit().await?;
        Ok(About::default())
    }

    /// The MusicBrainz artist whose page this is, when that is sure.
    pub async fn artist_of_page(&self, page: &ArtistPage) -> Result<Option<RecordRef>, MetadataError> {
        let Some(address) = page.addresses.first() else { return Ok(None) };
        // Without its albums less can be learned of a page, and "nobody's" is not the answer for later.
        let read = !page.name.is_empty() && !page.albums.is_empty();
        let key = format!("page:{address}");
        self.once(&key, read, async {
            let linked: BTreeSet<String> =
                self.source(Source::MusicBrainz)?.artists_at(&page.addresses).await?.into_iter().map(|a| a.1).collect();
            if let Some(id) = only(linked) {
                return Ok(musicbrainz(RecordKind::Artist, id));
            }
            self.artist_of_albums(page).await
        })
        .await
    }

    /// The one artist of the page's name credited on one of its albums.
    async fn artist_of_albums(&self, page: &ArtistPage) -> Result<Option<RecordRef>, MetadataError> {
        let name = NameKey::artist(&page.name);
        // A name without a letter ("!!!") equals every other such name.
        if name.as_str().is_empty() {
            return Ok(None);
        }
        for title in page.albums.iter().take(ALBUMS_ASKED) {
            let hits = self.releases_named(title, std::slice::from_ref(&page.name)).await?;
            let credited = hits.iter().flat_map(|h| h.related(Related::CreditedArtist));
            let theirs = credited.filter(|a| {
                NameKey::artist(&a.name) == name || a.credited_as.as_deref().is_some_and(|n| NameKey::artist(n) == name)
            });
            if let Some(id) = only(theirs.map(|a| a.reference.external_id().to_owned()).collect()) {
                return Ok(musicbrainz(RecordKind::Artist, id));
            }
        }
        Ok(None)
    }

    /// The MusicBrainz album of this title, artist and kind, when there is only one.
    pub async fn album_of_page(&self, page: &AlbumPage) -> Result<Option<RecordRef>, MetadataError> {
        let Some(artist) = page.artists.first() else { return Ok(None) };
        let (title, artist) = (album_key(&page.title), NameKey::artist(artist));
        if title.is_empty() || artist.as_str().is_empty() {
            return Ok(None);
        }
        // The catalogue calls an EP a single; the other kinds ("compilation") are none of MusicBrainz's.
        let kind = page.kind.as_deref().filter(|k| matches!(*k, "album" | "single" | "ep"));
        let of_kind = |theirs: Option<&str>| match kind {
            None | Some("album") => kind.is_none() || theirs == kind,
            Some(_) => matches!(theirs, Some("single" | "ep")),
        };
        let key = format!("album:{}:{}:{title}", kind.unwrap_or_default(), artist.as_str());
        self.once(&key, true, async {
            // Each album of that name: whether it is a plain one, neither live nor a collection.
            let mut named: BTreeMap<String, bool> = BTreeMap::new();
            for hit in self.releases_named(&page.title, &page.artists).await? {
                let theirs = hit.values(FieldId::ReleaseGroup(ReleaseGroupField::PrimaryType)).next();
                if let Some(group) = hit.group().filter(|_| of_kind(theirs)) {
                    named.insert(group.reference.external_id().to_owned(), is_plain_album(&hit));
                }
            }
            if named.values().any(|plain| *plain) {
                named.retain(|_, plain| *plain);
            }
            Ok(only(named.into_keys().collect()).and_then(|id| musicbrainz(RecordKind::ReleaseGroup, id)))
        })
        .await
    }

    /// What `ask` finds, asked again only after a while; `keep_none`: also when it finds nothing.
    async fn once(
        &self,
        key: &str,
        keep_none: bool,
        ask: impl Future<Output = Result<Option<RecordRef>, MetadataError>> + Send,
    ) -> Result<Option<RecordRef>, MetadataError> {
        const SOURCE: Source = Source::MusicBrainz;
        if let Some(known) = self.known.get(&key.to_owned()) {
            return Ok(Some(known));
        }
        if self.source(SOURCE).is_err() || !self.store.lookup_due(SOURCE, key).await? {
            return Ok(None);
        }
        let found = match ask.await {
            Err(e) if !e.is_passing() && matches!(e, MetadataError::Source(_)) => None,
            answer => answer?,
        };
        if let Some(found) = &found {
            self.known.put(key.to_owned(), found.clone());
        } else if keep_none {
            let mut tx = self.store.write().await?;
            tx.put_lookup(SOURCE, key, LookupAnswer::NotFound).await?;
            tx.commit().await?;
        }
        Ok(found)
    }
}

/// The Wikidata item a MusicBrainz artist or album names.
fn item_of(record: &Record) -> Option<RecordRef> {
    let kind = record.reference.kind;
    let link = match kind {
        RecordKind::Artist => FieldId::Artist(ArtistField::Link),
        _ => FieldId::ReleaseGroup(ReleaseGroupField::Link),
    };
    let mut links = record.values(link).filter_map(WebLink::parse);
    let item = links.find_map(|l| l.wikidata_id().map(str::to_owned))?;
    RecordRef::new(Source::Wikidata, kind, item).ok()
}

fn only(ids: BTreeSet<String>) -> Option<String> {
    if ids.len() == 1 { ids.into_iter().next() } else { None }
}

fn musicbrainz(kind: RecordKind, id: String) -> Option<RecordRef> {
    RecordRef::new(Source::MusicBrainz, kind, id).ok()
}
