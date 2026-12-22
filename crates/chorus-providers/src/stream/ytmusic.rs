//! YouTube Music through the sidecar's ytmusicapi (no account, DISCOVERY.md A7).
//!
//! Searches always ask the **filtered** pages (`songs`, `albums`, `artists`): the unfiltered
//! page's song rows carry no album and no duration (research/13 §4, coldstore §157w), and those
//! two fields are the matcher's best evidence. The pages asked for run in parallel (~350 ms
//! each); a page that fails is logged and the others still answer. Streams resolve through
//! yt-dlp in the same process.
//!
//! **Search goes native first** (research/19-stream-speed.md): with an [`Innertube`] client the
//! pages are asked from Rust, and the sidecar answers only a page the native client couldn't
//! (an unknown answer shape, a refused request). Search then no longer waits for the sidecar's
//! cold start or queues behind its resolves, and keeps working while the extractor updates.

use chorus_domain::stream::{AlbumRef, ArtistRef, ProviderId, StreamRef, VideoId};

use super::innertube::Innertube;
use super::{
    BoxFuture, Kinds, ProviderHealth, RemoteAlbum, RemoteArtist, RemoteHit, Resolved, SearchQuery, StreamError,
    StreamProvider, hits_from_items,
};
use crate::extract::Extractor;
use crate::extract::protocol::{self as p, SearchScope, SidecarProvider};

const ID: ProviderId = ProviderId::YtMusic;

#[derive(Debug, Clone)]
pub struct YtMusic {
    x: Extractor,
    native: Option<Innertube>,
}

impl YtMusic {
    /// Every call through the sidecar.
    pub const fn new(x: Extractor) -> Self {
        Self { x, native: None }
    }

    /// Searches from Rust first, the sidecar as the fallback.
    pub const fn with_native(x: Extractor, native: Innertube) -> Self {
        Self { x, native: Some(native) }
    }

    async fn page(&self, q: &SearchQuery, scope: SearchScope) -> Result<Vec<RemoteHit>, StreamError> {
        if let Some(n) = &self.native {
            match n.search(q.text(), scope, q.limit()).await {
                Ok(items) => return Ok(hits_from_items(ID, &items)),
                // Refused for asking too much: the sidecar would only ask once more from the same address.
                Err(e) if super::budget::refuses(&e.to_string()) => {
                    return Err(StreamError::Unavailable(ID, e.to_string()));
                }
                Err(e) => {
                    tracing::warn!(provider = %ID, scope = ?scope, error = %e, "native search failed; the sidecar answers");
                }
            }
        }
        self.sidecar_page(q, scope).await
    }

    async fn sidecar_page(&self, q: &SearchQuery, scope: SearchScope) -> Result<Vec<RemoteHit>, StreamError> {
        super::sidecar::search_page(&self.x, ID, SidecarProvider::YtMusic, scope, q).await
    }

    /// A song's radio: YouTube Music's watch playlist (G-036's `Radio` source uses it).
    pub async fn watch(&self, video: &VideoId, limit: u8) -> Result<Vec<RemoteHit>, StreamError> {
        let req = p::Watch { video_id: video.clone(), limit: limit.clamp(1, p::MAX_LIMIT) };
        let a = self.x.ask(&req).await.map_err(|e| StreamError::from_extract(ID, e))?;
        Ok(hits_from_items(ID, &a.value.tracks))
    }
}

/// Partial answers from parallel pages: what answered, or the first failure when none did.
pub(crate) fn merge_pages(
    provider: ProviderId,
    pages: Vec<Result<Vec<RemoteHit>, StreamError>>,
) -> Result<Vec<RemoteHit>, StreamError> {
    let mut hits = Vec::new();
    let mut first_err = None;
    let mut answered = false;
    for page in pages {
        match page {
            Ok(h) => {
                answered = true;
                hits.extend(h);
            }
            Err(e) => {
                tracing::warn!(provider = %provider, error = %e, "one search page failed; the others still answer");
                first_err.get_or_insert(e);
            }
        }
    }
    match first_err {
        Some(e) if !answered => Err(e),
        _ => Ok(hits),
    }
}

impl StreamProvider for YtMusic {
    fn id(&self) -> ProviderId {
        ID
    }

    fn search<'a>(&'a self, q: &'a SearchQuery, kinds: Kinds) -> BoxFuture<'a, Result<Vec<RemoteHit>, StreamError>> {
        Box::pin(async move {
            let ask = |on: bool, scope| async move { if on { Some(self.page(q, scope).await) } else { None } };
            let (songs, albums, artists) = tokio::join!(
                ask(kinds.tracks, SearchScope::Songs),
                ask(kinds.albums, SearchScope::Albums),
                ask(kinds.artists, SearchScope::Artists),
            );
            merge_pages(ID, [songs, albums, artists].into_iter().flatten().collect())
        })
    }

    fn resolve<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, Result<Resolved, StreamError>> {
        Box::pin(super::sidecar::resolve_video(&self.x, ID, r))
    }

    fn look_up_clients(&self) -> Vec<super::LookUpClient> {
        super::sidecar::look_up_clients(&self.x)
    }

    fn album<'a>(&'a self, r: &'a AlbumRef) -> BoxFuture<'a, Result<RemoteAlbum, StreamError>> {
        Box::pin(async move {
            let AlbumRef::YtMusic(browse) = r else {
                return Err(StreamError::BadRequest(format!("not a YouTube Music album: {}", r.key())));
            };
            let a = self
                .x
                .ask(&p::Album { browse_id: browse.clone() })
                .await
                .map_err(|e| StreamError::from_extract(ID, e))?;
            let a = a.value;
            Ok(RemoteAlbum {
                target: r.clone(),
                title: a.title,
                artists: a.artists.into_iter().map(|x| x.name).collect(),
                year: a.year,
                album_type: a.album_type,
                thumbnail: a.thumbnail,
                tracks: hits_from_items(ID, &a.tracks),
            })
        })
    }

    fn artist<'a>(&'a self, r: &'a ArtistRef) -> BoxFuture<'a, Result<RemoteArtist, StreamError>> {
        Box::pin(async move {
            let ArtistRef::YtMusic(channel) = r else {
                return Err(StreamError::BadRequest(format!("not a YouTube Music artist: {}", r.key())));
            };
            let a = self
                .x
                .ask(&p::Artist { channel_id: channel.clone() })
                .await
                .map_err(|e| StreamError::from_extract(ID, e))?;
            let a = a.value;
            Ok(RemoteArtist {
                target: r.clone(),
                name: a.name,
                thumbnail: a.thumbnail,
                songs: hits_from_items(ID, &a.songs),
                albums: hits_from_items(ID, &a.albums),
                singles: hits_from_items(ID, &a.singles),
                related: hits_from_items(ID, &a.related),
            })
        })
    }

    fn health(&self) -> BoxFuture<'_, ProviderHealth> {
        Box::pin(async move { super::sidecar::extractor_health(&self.x, ID) })
    }
}
