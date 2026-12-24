//! SoundCloud through the sidecar (DISCOVERY.md §4, B2): search and pages ask SoundCloud's own API
//! through yt-dlp's extractor (which keeps the client id current); resolve is yt-dlp's
//! (AAC 160 over HLS). Rows are `upload`s keyed by the numeric track id. Tracks SoundCloud only
//! plays in its own apps (DRM, 30 s Go+ previews) are dropped by the sidecar, so every row plays.
//!
//! An album is a playlist its owner says is a record; other playlists aren't shown. An artist is an
//! account with songs that is verified or followed. Records none of whose songs play are left out.

use chorus_domain::stream::{AlbumRef, ArtistRef, ProviderId, StreamRef};

use super::sidecar::{album_page, artist_page, extractor_health, resolve_item, search_page};
use super::ytmusic::search_pages;
use super::{
    BoxFuture, Kinds, ProviderHealth, RemoteAlbum, RemoteArtist, RemoteHit, Resolved, SearchQuery, StreamError,
    StreamProvider,
};
use crate::extract::Extractor;
use crate::extract::protocol::{SearchScope, SidecarProvider};

const ID: ProviderId = ProviderId::SoundCloud;

/// The SoundCloud provider: songs, albums and users, by their numbers.
#[derive(Debug, Clone)]
pub struct SoundCloud {
    x: Extractor,
}

pub const fn new(x: Extractor) -> SoundCloud {
    SoundCloud { x }
}

impl StreamProvider for SoundCloud {
    fn id(&self) -> ProviderId {
        ID
    }

    fn search<'a>(&'a self, q: &'a SearchQuery, kinds: Kinds) -> BoxFuture<'a, Result<Vec<RemoteHit>, StreamError>> {
        let ask = move |scope| search_page(&self.x, ID, SidecarProvider::SoundCloud, scope, q);
        Box::pin(search_pages(ID, kinds, SearchScope::Tracks, ask))
    }

    fn resolve<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, Result<Resolved, StreamError>> {
        Box::pin(async move {
            if r.provider() != ID {
                return Err(StreamError::BadRequest(format!("{ID} can't resolve a {} stream", r.provider())));
            }
            resolve_item(&self.x, ID, r).await
        })
    }

    fn album<'a>(&'a self, r: &'a AlbumRef) -> BoxFuture<'a, Result<RemoteAlbum, StreamError>> {
        Box::pin(album_page(&self.x, ID, r))
    }

    fn artist<'a>(&'a self, r: &'a ArtistRef) -> BoxFuture<'a, Result<RemoteArtist, StreamError>> {
        Box::pin(artist_page(&self.x, ID, r))
    }

    fn health(&self) -> BoxFuture<'_, ProviderHealth> {
        Box::pin(async move { extractor_health(&self.x, ID) })
    }
}
