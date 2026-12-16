//! Who is near the artists of the library and of the listens (docs/REFACTOR-discovery-unified.md §4,
//! §5a), kept like any record so that suggestions read them without waiting for anybody:
//!
//! * **similar artists**: the source of similar artists is asked about each one with a MusicBrainz
//!   id. Nothing but that id goes out: no user, listen, count or time;
//! * **shared songs**: the catalogue file counts who is credited on the same songs; its artists
//!   are Spotify's, so the artist's own Spotify page comes from its MusicBrainz record, and
//!   MusicBrainz says which of its artists the neighbours' pages are, many in one request. Only
//!   neighbours joined by that id are kept: never by name.
//!
//! The bands and members MusicBrainz states come with its artist records (`matching.rs`).

use std::collections::HashMap;

use chorus_domain::entity::Artist;
use chorus_domain::id::Mbid;
use chorus_domain::retry::RetryClass;
use chorus_domain::time::UnixMs;
use chorus_metadata::lookup::SourceError;
use chorus_metadata::model::{ArtistField, FieldId, RecordKind, RecordRef, Source};
use chorus_metadata::neighbours::SharedSongs;
use chorus_metadata::weblink::WebLink;
use tracing::{info, warn};

use super::{AnySource, FRESH_MS, Metadata, MetadataError};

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
        let Ok(ours) = RecordRef::new(Source::MusicBrainz, RecordKind::Artist, artist.to_string()) else {
            return Ok(none);
        };
        let Some(record) = self.record(&ours).await? else { return Ok(none) };
        let pages = record.values(FieldId::Artist(ArtistField::Link)).filter_map(WebLink::parse);
        let Some(spotify) = pages.filter_map(|p| p.spotify_artist().map(str::to_owned)).min() else { return Ok(none) };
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
