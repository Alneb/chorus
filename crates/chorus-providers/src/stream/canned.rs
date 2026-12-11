//! A provider that answers from canned rows, for tests of everything above the adapters (the
//! discover service, the API routes, client-core and the TUI): no sidecar, no network. Its
//! search answers every row whose title or artists contain the query (case-folded).

use chorus_domain::stream::{AlbumRef, ArtistRef, ProviderId, RemoteRef, StreamRef, TrackKind, VideoId};
use chorus_domain::title::Title;

use super::{
    BoxFuture, Kinds, ProviderHealth, ProviderState, RemoteAlbum, RemoteArtist, RemoteHit, Resolved, SearchQuery,
    StreamError, StreamProvider,
};

#[derive(Debug, Clone)]
pub struct Canned {
    pub id: ProviderId,
    pub rows: Vec<RemoteHit>,
}

impl Canned {
    /// A YouTube Music provider holding one song per `(video id, title, artist, seconds)`.
    pub fn ytmusic(songs: &[(&str, &str, &str, u64)]) -> Self {
        let rows = songs
            .iter()
            .filter_map(|(id, title, artist, secs)| {
                Some(RemoteHit {
                    target: RemoteRef::Track {
                        stream: StreamRef::YtMusic(VideoId::parse(id).ok()?),
                        kind: TrackKind::Song,
                    },
                    title: (*title).to_owned(),
                    artists: vec![(*artist).to_owned()],
                    album: None,
                    duration_ms: Some(secs * 1000),
                    year: None,
                    thumbnail: None,
                    explicit: false,
                    version: Title::parse(title).version(),
                    album_type: None,
                    plays: None,
                })
            })
            .collect();
        Self { id: ProviderId::YtMusic, rows }
    }
}

impl StreamProvider for Canned {
    fn id(&self) -> ProviderId {
        self.id
    }

    fn search<'a>(&'a self, q: &'a SearchQuery, kinds: Kinds) -> BoxFuture<'a, Result<Vec<RemoteHit>, StreamError>> {
        Box::pin(async move {
            let needle = q.text().to_lowercase();
            Ok(self
                .rows
                .iter()
                .filter(|h| kinds.tracks || !h.target.kind().is_playable())
                .filter(|h| {
                    h.title.to_lowercase().contains(&needle)
                        || h.artists.iter().any(|a| a.to_lowercase().contains(&needle))
                })
                .take(usize::from(q.limit()))
                .cloned()
                .collect())
        })
    }

    fn resolve<'a>(&'a self, _: &'a StreamRef) -> BoxFuture<'a, Result<Resolved, StreamError>> {
        Box::pin(async { Err(StreamError::NotFound) })
    }

    fn album<'a>(&'a self, _: &'a AlbumRef) -> BoxFuture<'a, Result<RemoteAlbum, StreamError>> {
        Box::pin(async { Err(StreamError::NotFound) })
    }

    fn artist<'a>(&'a self, _: &'a ArtistRef) -> BoxFuture<'a, Result<RemoteArtist, StreamError>> {
        Box::pin(async { Err(StreamError::NotFound) })
    }

    fn health(&self) -> BoxFuture<'_, ProviderHealth> {
        Box::pin(async { ProviderHealth { provider: self.id, state: ProviderState::Ok, extractor: None } })
    }
}
