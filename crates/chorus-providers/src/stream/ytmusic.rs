//! YouTube Music through the sidecar's ytmusicapi (no account, DISCOVERY.md A7).
//!
//! Searches always ask the **filtered** pages (`songs`, `albums`, `artists`): the unfiltered
//! page's song rows carry no album and no duration (coldstore §157w), and those
//! two fields are the matcher's best evidence. The pages asked for run in parallel (~350 ms
//! each); a page that fails is logged and the others still answer. Streams resolve through
//! yt-dlp in the same process.
//!
//! **Search goes native first**: with an [`Innertube`] client the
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
            match n.search(q, scope).await {
                Ok(items) => return Ok(hits_from_items(ID, &items)),
                // Refused for asking too much: the sidecar would only ask once more from the same address.
                Err(e) if super::budget::refuses(&e.to_string()) => {
                    return Err(StreamError::Unavailable(ID, e.to_string()));
                }
                // The sidecar only knows English, which was asked before.
                Err(e) if q.tongue().is_some() => return Err(StreamError::Unavailable(ID, e.to_string())),
                Err(e) => {
                    tracing::warn!(provider = %ID, scope = ?scope, error = %e, "native search failed; the sidecar answers");
                }
            }
        }
        if q.tongue().is_some() {
            return Ok(Vec::new());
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

/// One search as a page for each of the `kinds`, all asked for at once: `ask` gives a scope's page, `songs` is
/// what the provider calls its songs.
pub(crate) async fn search_pages<F>(
    provider: ProviderId,
    kinds: Kinds,
    songs: SearchScope,
    ask: impl Fn(SearchScope) -> F + Send + Sync,
) -> Result<Vec<RemoteHit>, StreamError>
where
    F: Future<Output = Result<Vec<RemoteHit>, StreamError>> + Send,
{
    let page = |on: bool, scope| {
        let asked = on.then(|| ask(scope));
        async move { if let Some(page) = asked { Some(page.await) } else { None } }
    };
    let (songs, albums, artists) = tokio::join!(
        page(kinds.tracks, songs),
        page(kinds.albums, SearchScope::Albums),
        page(kinds.artists, SearchScope::Artists),
    );
    merge_pages(provider, [songs, albums, artists].into_iter().flatten().collect())
}

/// Partial answers from parallel pages: what answered, or the first failure when none did.
fn merge_pages(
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
        Box::pin(search_pages(ID, kinds, SearchScope::Songs, move |scope| self.page(q, scope)))
    }

    fn resolve<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, Result<Resolved, StreamError>> {
        Box::pin(super::sidecar::resolve_video(&self.x, ID, r))
    }

    fn look_up_clients(&self) -> Vec<super::LookUpClient> {
        super::sidecar::look_up_clients(&self.x)
    }

    fn album<'a>(&'a self, r: &'a AlbumRef) -> BoxFuture<'a, Result<RemoteAlbum, StreamError>> {
        Box::pin(super::sidecar::album_page(&self.x, ID, r))
    }

    fn artist<'a>(&'a self, r: &'a ArtistRef) -> BoxFuture<'a, Result<RemoteArtist, StreamError>> {
        Box::pin(super::sidecar::artist_page(&self.x, ID, r))
    }

    fn health(&self) -> BoxFuture<'_, ProviderHealth> {
        Box::pin(async move { super::sidecar::extractor_health(&self.x, ID) })
    }
}
