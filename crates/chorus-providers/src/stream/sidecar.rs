//! What every sidecar-backed adapter shares: asking a search page, resolving through yt-dlp,
//! reading the extractor's health, and [`TracksOnly`], the whole adapter for a provider that has
//! only track search and resolve through the sidecar (YouTube, SoundCloud).

use chorus_domain::stream::{AlbumRef, ArtistRef, ExtractorHealth, ProviderId, StreamRef};
use chorus_domain::time::UnixMs;

use super::{
    BoxFuture, Kinds, LookUpClient, ProviderHealth, ProviderState, RemoteAlbum, RemoteArtist, RemoteHit, Resolved,
    SearchQuery, StreamError, StreamProvider, Transport, hits_from_items,
};
use crate::extract::Extractor;
use crate::extract::protocol::{self as p, ResolveItem, SearchScope, SidecarProvider};

/// One search page through the sidecar, as rows of `id`.
pub(crate) async fn search_page(
    x: &Extractor,
    id: ProviderId,
    provider: SidecarProvider,
    scope: SearchScope,
    q: &SearchQuery,
) -> Result<Vec<RemoteHit>, StreamError> {
    let req = p::Search { provider, query: q.text().to_owned(), scope, limit: q.limit() };
    let a = x.ask(&req).await.map_err(|e| StreamError::from_extract(id, e))?;
    Ok(hits_from_items(id, &a.value.items))
}

/// Resolve a YouTube or YouTube Music video through yt-dlp (shared by both adapters).
pub(crate) async fn resolve_video(x: &Extractor, provider: ProviderId, r: &StreamRef) -> Result<Resolved, StreamError> {
    let (sidecar, video) = match r {
        StreamRef::YtMusic(v) => (SidecarProvider::YtMusic, v),
        StreamRef::YouTube(v) => (SidecarProvider::YouTube, v),
        StreamRef::SoundCloud(_) | StreamRef::Bandcamp(_) => return Err(cant_resolve(provider, r)),
    };
    let a = x
        .ask(&p::Resolve { provider: sidecar, video_id: video.clone() })
        .await
        .map_err(|e| StreamError::from_extract(provider, e))?;
    Ok(resolved(r.clone(), a.value))
}

/// Resolve a SoundCloud or Bandcamp stream through the sidecar's yt-dlp.
pub(crate) async fn resolve_item(x: &Extractor, provider: ProviderId, r: &StreamRef) -> Result<Resolved, StreamError> {
    let req = ResolveItem::of(r).ok_or_else(|| cant_resolve(provider, r))?;
    let a = x.ask(&req).await.map_err(|e| StreamError::from_extract(provider, e))?;
    Ok(resolved(r.clone(), a.value))
}

fn cant_resolve(provider: ProviderId, r: &StreamRef) -> StreamError {
    StreamError::BadRequest(format!("{provider} can't resolve a {} stream", r.provider()))
}

/// The sidecar's resolve answer as a [`Resolved`].
pub(crate) fn resolved(stream: StreamRef, a: p::Resolved) -> Resolved {
    Resolved {
        stream,
        url: a.url,
        format_id: a.format_id,
        container: a.ext,
        codec: a.acodec,
        bitrate_kbps: a.abr.filter(|b| *b > 0),
        sample_rate: a.asr,
        size: a.filesize,
        transport: if a.protocol.is_some_and(|p| p.contains("m3u8")) { Transport::Hls } else { Transport::File },
        headers: a.http_headers.into_iter().collect(),
        expires_at: a.expires_at.map(|s| UnixMs(s.saturating_mul(1000))),
        available_at: a.available_at.map(|s| UnixMs(s.saturating_mul(1000))),
        duration_ms: a.duration_ms.filter(|d| *d > 0),
        skips: Vec::new(),
        tags: Vec::new(),
    }
}

/// A sidecar-backed provider's health: the extractor's, as a provider state.
pub(crate) fn extractor_health(x: &Extractor, provider: ProviderId) -> ProviderHealth {
    let h = x.status().health;
    let state = match &h {
        ExtractorHealth::Ok => ProviderState::Ok,
        ExtractorHealth::Degraded { warnings } => {
            ProviderState::Degraded { reason: warnings.first().cloned().unwrap_or_default() }
        }
        ExtractorHealth::Broken { error } => ProviderState::Broken { reason: error.clone() },
    };
    ProviderHealth { provider, state, extractor: Some(h) }
}

/// How an app asks YouTube by itself, as the running yt-dlp does.
pub(crate) fn look_up_clients(x: &Extractor) -> Vec<LookUpClient> {
    x.status().versions.map(|v| v.look_up_clients).unwrap_or_default()
}

/// A page kind this provider doesn't have.
pub(crate) fn unsupported<'a, T: Send + 'a>(
    id: ProviderId,
    what: &'static str,
) -> BoxFuture<'a, Result<T, StreamError>> {
    Box::pin(async move { Err(StreamError::Unsupported(id, what)) })
}

/// How a [`TracksOnly`] provider's streams resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Resolver {
    /// A video id through yt-dlp's YouTube extractor.
    Video,
    /// A provider item (a SoundCloud track id) through `resolve_item`.
    Item,
}

/// A provider with only track search and resolve, both through the sidecar: no album or artist
/// pages. [`super::youtube::new`] and [`super::soundcloud::new`] build one.
#[derive(Debug, Clone)]
pub struct TracksOnly {
    x: Extractor,
    id: ProviderId,
    provider: SidecarProvider,
    scope: SearchScope,
    resolver: Resolver,
}

impl TracksOnly {
    pub(crate) const fn new(
        x: Extractor,
        id: ProviderId,
        provider: SidecarProvider,
        scope: SearchScope,
        resolver: Resolver,
    ) -> Self {
        Self { x, id, provider, scope, resolver }
    }
}

impl StreamProvider for TracksOnly {
    fn id(&self) -> ProviderId {
        self.id
    }

    fn search<'a>(&'a self, q: &'a SearchQuery, kinds: Kinds) -> BoxFuture<'a, Result<Vec<RemoteHit>, StreamError>> {
        Box::pin(async move {
            if !kinds.tracks {
                return Ok(Vec::new());
            }
            search_page(&self.x, self.id, self.provider, self.scope, q).await
        })
    }

    fn resolve<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, Result<Resolved, StreamError>> {
        Box::pin(async move {
            match self.resolver {
                Resolver::Video => resolve_video(&self.x, self.id, r).await,
                Resolver::Item if r.provider() == self.id => resolve_item(&self.x, self.id, r).await,
                Resolver::Item => Err(cant_resolve(self.id, r)),
            }
        })
    }

    fn look_up_clients(&self) -> Vec<LookUpClient> {
        match self.resolver {
            Resolver::Video => look_up_clients(&self.x),
            Resolver::Item => Vec::new(),
        }
    }

    fn album<'a>(&'a self, _: &'a AlbumRef) -> BoxFuture<'a, Result<RemoteAlbum, StreamError>> {
        unsupported(self.id, "album pages")
    }

    fn artist<'a>(&'a self, _: &'a ArtistRef) -> BoxFuture<'a, Result<RemoteArtist, StreamError>> {
        unsupported(self.id, "artist pages")
    }

    fn health(&self) -> BoxFuture<'_, ProviderHealth> {
        Box::pin(async move { extractor_health(&self.x, self.id) })
    }
}
