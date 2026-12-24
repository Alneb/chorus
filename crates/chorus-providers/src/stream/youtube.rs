//! YouTube (not YouTube Music) through the sidecar's yt-dlp: the last tier of merged search,
//! for uploads that aren't on YouTube Music (rips, live sets, DISCOVERY.md §4). Only tracks:
//! YouTube has no album or artist pages chorus uses. Streams resolve like YouTube Music's (the
//! same video ids, the same Opus 251).

use chorus_domain::stream::{AlbumRef, ArtistRef, ProviderId, StreamRef};

use super::sidecar::{extractor_health, look_up_clients, resolve_video, search_page, unsupported, video};
use super::{
    BoxFuture, Kinds, LookUpClient, ProviderHealth, RemoteAlbum, RemoteArtist, RemoteHit, Resolved, SearchQuery,
    StreamError, StreamProvider,
};
use crate::extract::Extractor;
use crate::extract::protocol as p;

const ID: ProviderId = ProviderId::YouTube;

/// The YouTube provider: the videos page, resolved by video id.
#[derive(Debug, Clone)]
pub struct YouTube {
    x: Extractor,
}

pub const fn new(x: Extractor) -> YouTube {
    YouTube { x }
}

impl StreamProvider for YouTube {
    fn id(&self) -> ProviderId {
        ID
    }

    fn search<'a>(&'a self, q: &'a SearchQuery, kinds: Kinds) -> BoxFuture<'a, Result<Vec<RemoteHit>, StreamError>> {
        Box::pin(async move {
            if !kinds.tracks {
                return Ok(Vec::new());
            }
            search_page(&self.x, ID, p::SidecarProvider::YouTube, p::SearchScope::Videos, q).await
        })
    }

    fn song<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, Result<RemoteHit, StreamError>> {
        Box::pin(video(&self.x, ID, r))
    }

    fn resolve<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, Result<Resolved, StreamError>> {
        Box::pin(resolve_video(&self.x, ID, r))
    }

    fn look_up_clients(&self) -> Vec<LookUpClient> {
        look_up_clients(&self.x)
    }

    fn album<'a>(&'a self, _: &'a AlbumRef) -> BoxFuture<'a, Result<RemoteAlbum, StreamError>> {
        unsupported(ID, "album pages")
    }

    fn artist<'a>(&'a self, _: &'a ArtistRef) -> BoxFuture<'a, Result<RemoteArtist, StreamError>> {
        unsupported(ID, "artist pages")
    }

    fn health(&self) -> BoxFuture<'_, ProviderHealth> {
        Box::pin(async move { extractor_health(&self.x, ID) })
    }
}
