//! What every sidecar-backed adapter shares: asking for a search page, an album's or an artist's,
//! resolving through yt-dlp, and reading the extractor's health.

use chorus_domain::stream::{AlbumRef, ArtistRef, ExtractorHealth, ProviderId, StreamRef, VideoId};
use chorus_domain::time::UnixMs;

use super::{
    BoxFuture, LookUpClient, ProviderHealth, ProviderState, RemoteAlbum, RemoteArtist, RemoteHit, Resolved,
    SearchQuery, StreamError, Transport, hits_from_items, of_stream,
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

/// What YouTube Music plays from `video` on, itself first, as rows of `id`.
pub(crate) async fn watch_page(
    x: &Extractor,
    id: ProviderId,
    video: &VideoId,
    limit: u8,
) -> Result<Vec<RemoteHit>, StreamError> {
    let req = p::Watch { video_id: video.clone(), limit: limit.clamp(1, p::MAX_LIMIT) };
    let a = x.ask(&req).await.map_err(|e| StreamError::from_extract(id, e))?;
    Ok(hits_from_items(id, &a.value.tracks))
}

/// A video by its id: YouTube Music tells its names and length in one light request, where resolving takes three.
pub(crate) async fn video(x: &Extractor, id: ProviderId, r: &StreamRef) -> Result<RemoteHit, StreamError> {
    let (StreamRef::YtMusic(v) | StreamRef::YouTube(v)) = r else {
        return Err(StreamError::BadRequest(format!("{id} has no {} stream", r.provider())));
    };
    of_stream(watch_page(x, id, v, 1).await?, r)
}

/// Resolve a YouTube or YouTube Music video through yt-dlp (shared by both adapters).
pub(crate) async fn resolve_video(x: &Extractor, provider: ProviderId, r: &StreamRef) -> Result<Resolved, StreamError> {
    let (sidecar, video) = match r {
        StreamRef::YtMusic(v) => (SidecarProvider::YtMusic, v),
        StreamRef::YouTube(v) => (SidecarProvider::YouTube, v),
        StreamRef::SoundCloud(_) | StreamRef::Bandcamp(_) => return Err(cant_resolve(provider, r)),
    };
    let a = x
        .ask(&p::Resolve { provider: sidecar, video_id: video.clone(), cookies: super::budget::for_a_person() })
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

/// An album's page through the sidecar.
pub(crate) async fn album_page(x: &Extractor, id: ProviderId, r: &AlbumRef) -> Result<RemoteAlbum, StreamError> {
    let asked = p::Album::of(r).filter(|_| r.provider() == id);
    let asked = asked.ok_or_else(|| StreamError::BadRequest(format!("not an album of {id}: {}", r.key())))?;
    let a = x.ask(&asked).await.map_err(|e| StreamError::from_extract(id, e))?.value;
    Ok(RemoteAlbum {
        target: r.clone(),
        title: a.title,
        artists: a.artists.into_iter().map(|x| x.name).collect(),
        year: a.year,
        album_type: a.album_type,
        thumbnail: a.thumbnail,
        tracks: hits_from_items(id, &a.tracks),
        tags: Vec::new(),
    })
}

/// An artist's page through the sidecar.
pub(crate) async fn artist_page(x: &Extractor, id: ProviderId, r: &ArtistRef) -> Result<RemoteArtist, StreamError> {
    let asked = p::Artist::of(r).filter(|_| r.provider() == id);
    let asked = asked.ok_or_else(|| StreamError::BadRequest(format!("not an artist of {id}: {}", r.key())))?;
    let a = x.ask(&asked).await.map_err(|e| StreamError::from_extract(id, e))?.value;
    Ok(RemoteArtist {
        target: r.clone(),
        name: a.name,
        thumbnail: a.thumbnail,
        songs: hits_from_items(id, &a.songs),
        albums: hits_from_items(id, &a.albums),
        singles: hits_from_items(id, &a.singles),
        related: hits_from_items(id, &a.related),
    })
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
