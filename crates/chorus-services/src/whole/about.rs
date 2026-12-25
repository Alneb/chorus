//! The text about an artist or album, wherever their page is [G-373]: ours as the library's pages have
//! it, the others' from MusicBrainz and Wikipedia (`metadata/about.rs`). The streaming providers are
//! never asked: of their pages only what was read a moment ago is used.

use std::time::Duration;

use chorus_domain::entity::Recording;
use chorus_domain::id::{ArtistUid, Id, Mbid};
use chorus_domain::stream::{ArtistRef, ProviderId};
use chorus_metadata::model::{FieldId, RecordRef, ReleaseGroupField, Source};
use chorus_metadata::weblink::WebLink;
use tracing::warn;

use super::{AlbumAt, ArtistAt, Whole, unknown};
use crate::error::{Result, ServiceError};
use crate::info::About;
use crate::metadata::about::{AlbumPage, ArtistPage};
use crate::metadata::{Metadata, MetadataError};
use crate::services::Services;

/// How long a caller waits. The question goes on after that, and its answer is there the next time.
const ABOUT_WAIT: Duration = Duration::from_secs(10);

impl Whole<'_> {
    /// What there is to read about an artist; empty when nobody has anything.
    pub async fn about_artist(&self, at: &ArtistAt) -> Result<About> {
        let mut seen = None;
        let page = match at {
            ArtistAt::Ours(_) if self.closed => return Err(ServiceError::NotFound("artist")),
            ArtistAt::Ours(uid) => {
                let id = self.store.resolve_uid(*uid).await?.id().ok_or(ServiceError::NotFound("artist"))?;
                return Services::new(self.store).info().artist(id).await;
            }
            ArtistAt::Record(r) if r.source == Source::MusicBrainz => {
                let r = r.clone();
                let about = self.told(async move |m| m.about(&r).await).await?;
                return self.with_ours(about).await;
            }
            ArtistAt::Record(r) => self.catalogue_page(r).await?,
            ArtistAt::Provider(p) => {
                seen = self.discover.seen_artist(p);
                let (name, albums) = seen.clone().map(|a| (a.name, a.albums)).unwrap_or_default();
                ArtistPage { addresses: addresses(p), name, albums: albums.into_iter().map(|a| a.title).collect() }
            }
        };
        let store = self.store.clone();
        let about = self.told(async move |m| {
            let Some(artist) = m.artist_of_page(&page).await? else { return Ok(About::default()) };
            if let (Some(read), Ok(id)) = (&seen, Mbid::parse(artist.external_id())) {
                crate::metadata::neighbours::page_of(&store, id, read).await;
            }
            m.about(&artist).await
        });
        self.with_ours(about.await?).await
    }

    /// Members and bands that are here lead to the library's page of them.
    async fn with_ours(&self, mut about: About) -> Result<About> {
        for (_, at) in about.members.iter_mut().chain(&mut about.member_of) {
            if let ArtistAt::Record(r) = at
                && let Some(uid) = self.ours_of(r).await?
            {
                *at = ArtistAt::Ours(uid);
            }
        }
        Ok(about)
    }

    /// The library's artist with this record, by their MusicBrainz id.
    pub(super) async fn ours_of(&self, artist: &RecordRef) -> Result<Option<ArtistUid>> {
        if self.closed || artist.source != Source::MusicBrainz {
            return Ok(None);
        }
        let Ok(id) = Mbid::parse(artist.external_id()) else { return Ok(None) };
        Ok(self.store.known_artists(&[id]).await?.remove(&id).map(|known| known.uid))
    }

    /// What there is to read about an album; empty when nobody has anything.
    pub async fn about_album(&self, at: &AlbumAt) -> Result<About> {
        let page = match at {
            AlbumAt::Ours(_) if self.closed => return Err(ServiceError::NotFound("album")),
            AlbumAt::Ours(uid) => {
                let id = self.store.resolve_uid(*uid).await?.id().ok_or(ServiceError::NotFound("album"))?;
                return Services::new(self.store).info().edition(id).await;
            }
            AlbumAt::Record(r) if r.source == Source::MusicBrainz => {
                let r = r.clone();
                return self.told(async move |m| m.about(&r).await).await;
            }
            AlbumAt::Record(r) => {
                let Some(m) = self.metadata else { return Ok(About::default()) };
                let Some(album) = m.album_of_record(r).await.map_err(unknown)? else { return Ok(About::default()) };
                let kind = album.values(FieldId::ReleaseGroup(ReleaseGroupField::PrimaryType)).next();
                let kind = kind.map(str::to_owned);
                AlbumPage { title: album.facts.title.unwrap_or_default(), artists: album.facts.artists, kind }
            }
            AlbumAt::Provider(p) => {
                let Some(a) = self.discover.seen_album(p) else { return Ok(About::default()) };
                AlbumPage { title: a.title, artists: a.artists, kind: a.album_type.map(|t| t.to_lowercase()) }
            }
        };
        self.told(async move |m| match m.album_of_page(&page).await? {
            Some(album) => m.about(&album).await,
            None => Ok(About::default()),
        })
        .await
    }

    /// The story of a song of the library: the article about it.
    pub async fn about_song(&self, song: Id<Recording>) -> Result<About> {
        self.told(async move |m| m.about_song(song).await).await
    }

    /// An artist of the catalogue: their Spotify page, and the albums the file has.
    async fn catalogue_page(&self, artist: &RecordRef) -> Result<ArtistPage> {
        let albums = match self.metadata {
            Some(m) => m.albums_of_record(artist).await.map_err(unknown)?,
            None => Vec::new(),
        };
        Ok(ArtistPage {
            addresses: vec![WebLink::spotify_artist_page(artist.external_id())],
            name: albums.iter().find_map(|a| a.facts.artists.first().cloned()).unwrap_or_default(),
            albums: albums.into_iter().filter_map(|a| a.facts.title).collect(),
        })
    }

    /// The sources' answer, when it comes in time. One that can't answer now is an error, so that nobody
    /// takes it for "nothing is known".
    async fn told<F>(&self, ask: impl FnOnce(Metadata) -> F) -> Result<About>
    where
        F: Future<Output = std::result::Result<About, MetadataError>> + Send + 'static,
    {
        let Some(m) = self.metadata else { return Ok(About::default()) };
        match tokio::time::timeout(ABOUT_WAIT, tokio::spawn(ask(m.clone()))).await {
            Ok(Ok(answer)) => answer.map_err(unknown),
            Ok(Err(e)) => {
                warn!(error = %e, "asking for a text broke off");
                Err(ServiceError::Conflict("asking for a text broke off".into()))
            }
            Err(_) => Err(ServiceError::Conflict("the text is still being looked for".into())),
        }
    }
}

/// A provider's artist page on the web, the ways MusicBrainz may write it.
fn addresses(page: &ArtistRef) -> Vec<String> {
    let key = page.key();
    if page.provider() == ProviderId::Bandcamp {
        let bare = key.trim_end_matches('/');
        return vec![format!("{bare}/"), bare.to_owned()];
    }
    // The number is on none of SoundCloud's public pages, so MusicBrainz won't have it: the albums must tell.
    if page.provider() == ProviderId::SoundCloud {
        return vec![format!("https://api.soundcloud.com/users/{key}")];
    }
    vec![format!("https://music.youtube.com/channel/{key}"), format!("https://www.youtube.com/channel/{key}")]
}
