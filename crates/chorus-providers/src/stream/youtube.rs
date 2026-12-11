//! YouTube (not YouTube Music) through the sidecar's yt-dlp: the last tier of merged search,
//! for uploads that aren't on YouTube Music (rips, live sets, DISCOVERY.md §4). Only tracks:
//! YouTube has no album or artist pages chorus uses. Streams resolve like YouTube Music's (the
//! same video ids, the same Opus 251).

use chorus_domain::stream::{AlbumRef, ArtistRef, ExtractorHealth, ProviderId, StreamRef};
use chorus_domain::time::UnixMs;

use super::{
    BoxFuture, Kinds, ProviderHealth, ProviderState, RemoteAlbum, RemoteArtist, RemoteHit, Resolved, SearchQuery,
    StreamError, StreamProvider, hits_from_items,
};
use crate::extract::Extractor;
use crate::extract::protocol::{self as p, SearchScope, SidecarProvider};

const ID: ProviderId = ProviderId::YouTube;

#[derive(Debug, Clone)]
pub struct YouTube {
    x: Extractor,
}

impl YouTube {
    pub const fn new(x: Extractor) -> Self {
        Self { x }
    }
}

/// Resolve a YouTube or YouTube Music video through yt-dlp (shared by both adapters).
pub(crate) async fn resolve_video(x: &Extractor, provider: ProviderId, r: &StreamRef) -> Result<Resolved, StreamError> {
    let (sidecar, video) = match r {
        StreamRef::YtMusic(v) => (SidecarProvider::YtMusic, v),
        StreamRef::YouTube(v) => (SidecarProvider::YouTube, v),
        StreamRef::SoundCloud(_) | StreamRef::Bandcamp(_) => {
            return Err(StreamError::BadRequest(format!("{provider} can't resolve a {} stream", r.provider())));
        }
    };
    let a = x
        .ask(&p::Resolve { provider: sidecar, video_id: video.clone() })
        .await
        .map_err(|e| StreamError::from_extract(provider, e))?;
    Ok(resolved(r.clone(), a.value))
}

/// The sidecar's resolve answer as a [`Resolved`].
pub(crate) fn resolved(stream: StreamRef, a: p::Resolved) -> Resolved {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // bitrates and lengths are small and positive
    Resolved {
        stream,
        url: a.url,
        format_id: a.format_id,
        container: a.ext,
        codec: a.acodec,
        bitrate_kbps: a.abr.filter(|b| *b > 0.0).map(|b| b.round() as u32),
        sample_rate: a.asr,
        size: a.filesize,
        headers: a.http_headers.into_iter().collect(),
        expires_at: a.expires_at.map(|s| UnixMs(s.saturating_mul(1000))),
        available_at: a.available_at.map(|s| UnixMs(s.saturating_mul(1000))),
        duration_ms: a.duration_s.filter(|d| *d > 0.0).map(|d| (d * 1000.0).round() as u64),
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

impl StreamProvider for YouTube {
    fn id(&self) -> ProviderId {
        ID
    }

    fn search<'a>(&'a self, q: &'a SearchQuery, kinds: Kinds) -> BoxFuture<'a, Result<Vec<RemoteHit>, StreamError>> {
        Box::pin(async move {
            if !kinds.tracks {
                return Ok(Vec::new());
            }
            let req = p::Search {
                provider: SidecarProvider::YouTube,
                query: q.text().to_owned(),
                scope: SearchScope::Videos,
                limit: q.limit(),
            };
            let a = self.x.ask(&req).await.map_err(|e| StreamError::from_extract(ID, e))?;
            Ok(hits_from_items(ID, &a.value.items))
        })
    }

    fn resolve<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, Result<Resolved, StreamError>> {
        Box::pin(resolve_video(&self.x, ID, r))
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
