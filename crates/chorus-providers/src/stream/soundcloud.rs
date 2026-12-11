//! SoundCloud through the sidecar (DISCOVERY.md §4, B2): search asks SoundCloud's own search API
//! through yt-dlp's extractor (which keeps the client id current); resolve is yt-dlp's
//! (AAC 160 over HLS). Rows are `upload`s keyed by the numeric track id. Tracks SoundCloud only
//! plays in its own apps (DRM, 30 s Go+ previews) are dropped by the sidecar, so every row plays.
//! No album or artist pages yet (SoundCloud's playlists and users: G-163).

use chorus_domain::stream::{AlbumRef, ArtistRef, ProviderId, StreamRef};

use super::youtube::{extractor_health, resolved};
use super::{
    BoxFuture, Kinds, ProviderHealth, RemoteAlbum, RemoteArtist, RemoteHit, Resolved, SearchQuery, StreamError,
    StreamProvider, hits_from_items,
};
use crate::extract::Extractor;
use crate::extract::protocol::{self as p, ResolveItem, SearchScope, SidecarProvider};

const ID: ProviderId = ProviderId::SoundCloud;

#[derive(Debug, Clone)]
pub struct SoundCloud {
    x: Extractor,
}

impl SoundCloud {
    pub const fn new(x: Extractor) -> Self {
        Self { x }
    }
}

/// Resolve a SoundCloud or Bandcamp stream through the sidecar's yt-dlp.
pub(crate) async fn resolve_item(x: &Extractor, provider: ProviderId, r: &StreamRef) -> Result<Resolved, StreamError> {
    let req = ResolveItem::of(r)
        .ok_or_else(|| StreamError::BadRequest(format!("{provider} can't resolve a {} stream", r.provider())))?;
    let a = x.ask(&req).await.map_err(|e| StreamError::from_extract(provider, e))?;
    Ok(resolved(r.clone(), a.value))
}

impl StreamProvider for SoundCloud {
    fn id(&self) -> ProviderId {
        ID
    }

    fn search<'a>(&'a self, q: &'a SearchQuery, kinds: Kinds) -> BoxFuture<'a, Result<Vec<RemoteHit>, StreamError>> {
        Box::pin(async move {
            if !kinds.tracks {
                return Ok(Vec::new());
            }
            let req = p::Search {
                provider: SidecarProvider::SoundCloud,
                query: q.text().to_owned(),
                scope: SearchScope::Tracks,
                limit: q.limit(),
            };
            let a = self.x.ask(&req).await.map_err(|e| StreamError::from_extract(ID, e))?;
            Ok(hits_from_items(ID, &a.value.items))
        })
    }

    fn resolve<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, Result<Resolved, StreamError>> {
        Box::pin(async move {
            if r.provider() != ID {
                return Err(StreamError::BadRequest(format!("{ID} can't resolve a {} stream", r.provider())));
            }
            resolve_item(&self.x, ID, r).await
        })
    }

    fn album<'a>(&'a self, _: &'a AlbumRef) -> BoxFuture<'a, Result<RemoteAlbum, StreamError>> {
        Box::pin(async { Err(StreamError::Unsupported(ID, "album pages")) })
    }

    fn artist<'a>(&'a self, _: &'a ArtistRef) -> BoxFuture<'a, Result<RemoteArtist, StreamError>> {
        Box::pin(async { Err(StreamError::Unsupported(ID, "artist pages")) })
    }

    fn health(&self) -> BoxFuture<'_, ProviderHealth> {
        Box::pin(async move { extractor_health(&self.x, ID) })
    }
}
