//! Who is near the artists of the library and of the listens, kept like any record so that suggestions read them without waiting for anybody:
//!
//! * **similar artists**: the source of similar artists is asked about each one with a MusicBrainz
//!   id. Nothing but that id goes out: no user, listen, count or time;
//! * **shared songs**: the catalogue file counts who is credited on the same songs; its artists
//!   are Spotify's, so the artist's own Spotify page comes from its MusicBrainz record, and
//!   MusicBrainz says which of its artists the neighbours' pages are, many in one request. Only
//!   neighbours joined by that id are kept: never by name.
//!
//! * **whom the same people play**, where a service names artists as it likes: Last.fm's, when this server has an API
//!   account there, and YouTube Music's, only of pages chorus read for something else. An id it gives leads, a name
//!   only when it can mean one artist ([`who_they_are`]).
//!
//! The bands and members MusicBrainz states come with its artist records (`matching.rs`).

use std::collections::HashMap;

use chorus_domain::entity::Artist;
use chorus_domain::id::{ArtistId, Mbid};
use chorus_domain::retry::RetryClass;
use chorus_domain::stream::{ProviderId, RemoteRef};
use chorus_domain::time::UnixMs;
use chorus_metadata::lookup::SourceError;
use chorus_metadata::model::{RecordKind, RecordRef, Source};
use chorus_metadata::neighbours::{Liked, SharedSongs};
use chorus_metadata::weblink::WebLink;
use chorus_metadata::words::{PeoplesWords, Standing};
use chorus_providers::stream::RemoteArtist;
use chorus_store::{Store, StoreError};
use tracing::{info, warn};

use super::{AnySource, FRESH_MS, Metadata, MetadataError};

const DAY_MS: i64 = 24 * 3_600_000;

/// What a pass did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NeighboursReport {
    pub asked: u32,
    /// Artists whose answer named somebody.
    pub answered: u32,
    /// The source is down or asked us to wait; the next pass continues.
    pub stopped: Option<String>,
}

impl NeighboursReport {
    /// Every artist asked about was due, and none stopped the pass: more may be waiting.
    pub const fn is_full(&self, limit: u32) -> bool {
        self.stopped.is_none() && self.asked == limit
    }
}

impl Metadata {
    /// Ask about up to `limit` artists never asked about, or not for a month.
    pub async fn neighbours_pass(&self, limit: u32) -> Result<NeighboursReport, MetadataError> {
        const SOURCE: Source = Source::ListenBrainz;
        if self.source(SOURCE).is_err() {
            return Ok(NeighboursReport::default());
        }
        self.relate(SOURCE, limit, |artist| self.similar(artist)).await
    }

    /// Ask about one artist's similar ones; whether it named somebody.
    async fn similar(&self, artist: Mbid<Artist>) -> Result<bool, MetadataError> {
        let Ok(reference) = RecordRef::new(Source::ListenBrainz, RecordKind::Artist, artist.to_string()) else {
            return Ok(false);
        };
        Ok(self.record(&reference).await?.is_some_and(|r| !r.related.is_empty()))
    }

    /// Count up to `limit` artists' shared songs in the catalogue, those never counted or not for a
    /// month. Needs the catalogue and MusicBrainz.
    pub async fn shared_songs_pass(&self, limit: u32) -> Result<NeighboursReport, MetadataError> {
        let (Ok(catalogue), Ok(musicbrainz)) = (self.source(Source::Catalogue), self.source(Source::MusicBrainz))
        else {
            return Ok(NeighboursReport::default());
        };
        self.relate(Source::Catalogue, limit, |artist| self.keep_shared_songs(catalogue, musicbrainz, artist)).await
    }

    /// Count and keep one artist's shared songs; whether somebody shares them. Kept even when nobody
    /// does: the artist isn't counted again for a month.
    async fn keep_shared_songs(
        &self,
        catalogue: &dyn AnySource,
        musicbrainz: &dyn AnySource,
        artist: Mbid<Artist>,
    ) -> Result<bool, MetadataError> {
        let found = self.shared_songs(catalogue, musicbrainz, artist).await?;
        let Ok(reference) = RecordRef::new(Source::Catalogue, RecordKind::Artist, artist.to_string()) else {
            return Ok(false);
        };
        let mut tx = self.store.write().await?;
        tx.put_record(&found.record(reference)).await?;
        tx.commit().await?;
        Ok(!found.near.is_empty())
    }

    /// Keep that `source` names nobody near `artist`, so it isn't asked again for a month.
    async fn keep_none(&self, source: Source, artist: Mbid<Artist>) -> Result<(), MetadataError> {
        let Ok(reference) = RecordRef::new(source, RecordKind::Artist, artist.to_string()) else { return Ok(()) };
        let mut none = SharedSongs::default().record(reference);
        if source == Source::ListenBrainz {
            "[]".clone_into(&mut none.payload); // its answer is a list
        }
        let mut tx = self.store.write().await?;
        tx.put_record(&none).await?;
        tx.commit().await?;
        Ok(())
    }

    /// One artist's neighbours by shared songs, in MusicBrainz ids; none when its MusicBrainz record
    /// has no Spotify page or the catalogue doesn't have it.
    async fn shared_songs(
        &self,
        catalogue: &dyn AnySource,
        musicbrainz: &dyn AnySource,
        artist: Mbid<Artist>,
    ) -> Result<SharedSongs, MetadataError> {
        let none = SharedSongs::default();
        let Some(spotify) = self.spotify_page(artist).await? else { return Ok(none) };
        let Ok(theirs) = RecordRef::new(Source::Catalogue, RecordKind::Artist, spotify) else { return Ok(none) };
        let Some(counted) = catalogue.fetch(&theirs).await? else { return Ok(none) };
        let mut found = SharedSongs::read(&counted.payload).map_err(|e| SourceError {
            origin: Source::Catalogue,
            class: RetryClass::Permanent,
            message: format!("unreadable shared songs: {e}"),
        })?;
        let pages: Vec<String> = found.near.iter().map(|n| WebLink::spotify_artist_page(&n.id)).collect();
        let known: HashMap<String, String> = musicbrainz.artists_at(&pages).await?.into_iter().collect();
        found.near.retain_mut(|n| {
            let id = known.get(&WebLink::spotify_artist_page(&n.id)).filter(|id| Mbid::<Artist>::parse(id).is_ok());
            id.map(|id| n.id.clone_from(id)).is_some()
        });
        Ok(found)
    }

    /// Ask Last.fm about up to `limit` artists never asked about, or not for a month. Nothing without an API account,
    /// or while a refused one rests. What it says is forgotten with its words (`words.rs`).
    pub async fn liked_pass(&self, limit: u32) -> Result<NeighboursReport, MetadataError> {
        let Some(service) = self.words.as_deref().filter(|s| s.standing() == Standing::Ready) else {
            return Ok(NeighboursReport::default());
        };
        self.relate(service.source(), limit, |artist| self.keep_liked(service, artist)).await
    }

    async fn keep_liked(&self, service: &dyn PeoplesWords, artist: Mbid<Artist>) -> Result<bool, MetadataError> {
        let name = self.store.sure_name(artist).await?;
        let list = service.liked(&artist.to_string(), name.as_deref()).await?;
        Ok(keep_list(&self.store, service.source(), artist, list).await?)
    }

    /// Ask `ask` about up to `limit` artists due at `source`; it answers whether it found somebody.
    /// A source that refuses stops the pass: asking on and on would be rude.
    async fn relate<F>(
        &self,
        source: Source,
        limit: u32,
        ask: impl Fn(Mbid<Artist>) -> F + Send,
    ) -> Result<NeighboursReport, MetadataError>
    where
        F: Future<Output = Result<bool, MetadataError>> + Send,
    {
        let mut report = NeighboursReport::default();
        let stale = UnixMs(crate::scrobble::now().0 - FRESH_MS);
        for artist in self.store.artists_to_relate(source, stale, limit).await? {
            report.asked += 1;
            match ask(artist).await {
                Ok(found) => report.answered += u32::from(found),
                // This artist's answer is no use and stays so: kept as "nobody", and on to the next.
                Err(MetadataError::Source(e)) if e.class == RetryClass::Permanent => {
                    warn!(error = %e, %artist, %source, "neighbours refused; kept as none");
                    self.keep_none(source, artist).await?;
                }
                Err(MetadataError::Source(e)) => {
                    report.stopped = Some(e.message);
                    break;
                }
                Err(e) => return Err(e),
            }
        }
        if report.asked > 0 {
            info!(%source, asked = report.asked, answered = report.answered, stopped = ?report.stopped, "neighbours");
        }
        Ok(report)
    }
}

/// Keep whom `source` lists beside `artist`; whether it named somebody known by an id. An empty list is kept too: it
/// isn't asked for again for a month.
async fn keep_list(store: &Store, source: Source, artist: Mbid<Artist>, list: Vec<Liked>) -> Result<bool, StoreError> {
    let Ok(reference) = RecordRef::new(source, RecordKind::Artist, artist.to_string()) else { return Ok(false) };
    let record = Liked::record(reference, &who_they_are(store, list).await?);
    let mut tx = store.write().await?;
    tx.put_record(&record).await?;
    tx.commit().await?;
    Ok(!record.related.is_empty())
}

/// Each with the one MusicBrainz id it surely has, or none. The service's own id leads, unless it is unknown here and
/// the name belongs to somebody else here: then one of the two is wrong. Without an id, the name must have one artist.
async fn who_they_are(store: &Store, mut list: Vec<Liked>) -> Result<Vec<Liked>, StoreError> {
    let names: Vec<&str> = list.iter().map(|l| l.name.as_str()).collect();
    let called = store.artists_called(&names).await?;
    let given: Vec<Option<Mbid<Artist>>> =
        list.iter().map(|l| l.mbid.as_deref().and_then(|m| Mbid::parse(m).ok())).collect();
    let here = store.known_artists(&given.iter().copied().flatten().collect::<Vec<_>>()).await?;
    for ((l, given), called) in list.iter_mut().zip(given).zip(called) {
        l.mbid = match (given, called.as_slice()) {
            (Some(id), those) if those.is_empty() || those.contains(&Some(id)) || here.contains_key(&id) => Some(id),
            (None, [one]) => *one,
            _ => None,
        }
        .map(|id| id.to_string());
    }
    Ok(list)
}

/// Keep whom a provider's page of `artist` lists beside them. The page was read for something else and is certainly
/// theirs. Only for an artist with a MusicBrainz id, once a day at most; what fails is only logged.
pub(crate) async fn page_names(store: &Store, artist: ArtistId, page: &RemoteArtist) {
    match store.artist_mbid(artist).await {
        Ok(Some(mbid)) => page_of(store, mbid, page).await,
        Ok(None) => {}
        Err(e) => warn!(error = %e, "a page's related artists weren't noted"),
    }
}

/// [`page_names`] beside what is going on: nobody waits for it.
pub(crate) fn page_names_soon(store: &Store, artist: ArtistId, page: &RemoteArtist) {
    let (store, page) = (store.clone(), page.clone());
    tokio::spawn(async move { page_names(&store, artist, &page).await });
}

/// [`page_names`] for an artist by their id.
pub(crate) async fn page_of(store: &Store, artist: Mbid<Artist>, page: &RemoteArtist) {
    const SOURCE: Source = Source::YouTubeMusic;
    if page.target.provider() != ProviderId::YtMusic || page.related.is_empty() {
        return;
    }
    let noted = async {
        let Ok(reference) = RecordRef::new(SOURCE, RecordKind::Artist, artist.to_string()) else { return Ok(()) };
        let since = crate::scrobble::now().0 - DAY_MS;
        if store.source_record(&reference).await?.is_some_and(|(_, at)| at.0 > since) {
            return Ok(());
        }
        keep_list(store, SOURCE, artist, listed(page)).await.map(drop)
    };
    if let Err(e) = noted.await {
        warn!(error = %e, "a page's related artists weren't noted");
    }
}

/// The related artists of a page. It gives an order and no numbers: the last counts half as much as the first.
fn listed(page: &RemoteArtist) -> Vec<Liked> {
    let n = u32::try_from(page.related.len()).unwrap_or(u32::MAX);
    let near = |place: u32| 1000 - 500 * place / n.max(1);
    let artists = page.related.iter().filter(|h| matches!(h.target, RemoteRef::Artist(_)));
    (0..).zip(artists).map(|(place, h)| Liked { mbid: None, name: h.title.clone(), near: near(place) }).collect()
}
