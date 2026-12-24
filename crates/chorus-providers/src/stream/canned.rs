//! A provider that answers from canned rows, for tests of everything above the adapters (the
//! discover service, the API routes, client-core and the TUI): no sidecar, no network. Its
//! search answers every row whose title and artists hold every word of the query (case-folded).

use chorus_domain::skip::SkipSegment;
use chorus_domain::stream::{AlbumRef, ArtistRef, ProviderId, RemoteRef, StreamRef, TrackKind, VideoId};
use chorus_domain::title::Title;

use super::{
    BoxFuture, Kinds, LookUpClient, ProviderHealth, ProviderState, RemoteAlbum, RemoteArtist, RemoteHit, Resolved,
    SearchQuery, StreamError, StreamProvider, Transport,
};

#[derive(Debug, Clone)]
pub struct Canned {
    pub id: ProviderId,
    pub rows: Vec<RemoteHit>,
    /// What it answers to a question in another language ([`SearchQuery::told_in`]), whatever the words.
    pub told: Vec<RemoteHit>,
    /// What every stream resolves to; `None`: none can be played.
    pub audio: Option<CannedAudio>,
    /// The one album page it has: every row, in order.
    pub album: Option<RemoteAlbum>,
    /// The one artist page it has.
    pub artist: Option<RemoteArtist>,
    /// What an app is told for its own look-ups.
    pub clients: Vec<LookUpClient>,
    /// The tags of every song's page.
    pub tags: Vec<String>,
}

/// The one file a [`Canned`] provider's streams play, and what to skip in it.
#[derive(Debug, Clone)]
pub struct CannedAudio {
    pub url: String,
    pub container: String,
    pub skips: Vec<SkipSegment>,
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
                    pages: Vec::new(),
                })
            })
            .collect();
        Self {
            id: ProviderId::YtMusic,
            rows,
            told: Vec::new(),
            audio: None,
            album: None,
            artist: None,
            clients: Vec::new(),
            tags: Vec::new(),
        }
    }

    #[must_use]
    pub fn playing(self, url: String, container: &str, skips: Vec<SkipSegment>) -> Self {
        Self { audio: Some(CannedAudio { url, container: container.to_owned(), skips }), ..self }
    }
}

fn says(h: &RemoteHit, words: &str) -> bool {
    let row = format!("{} {}", h.title, h.artists.join(" ")).to_lowercase();
    words.split_whitespace().all(|w| row.contains(w))
}

/// A row that is no song.
fn page_row(target: RemoteRef, title: &str) -> RemoteHit {
    RemoteHit {
        target,
        title: title.to_owned(),
        version: Title::parse(title).version(),
        artists: Vec::new(),
        album: None,
        duration_ms: None,
        year: None,
        thumbnail: None,
        explicit: false,
        album_type: None,
        plays: None,
        pages: Vec::new(),
    }
}

fn album_row(a: &RemoteAlbum) -> RemoteHit {
    RemoteHit {
        artists: a.artists.clone(),
        year: a.year,
        album_type: a.album_type.clone(),
        ..page_row(RemoteRef::Album(a.target.clone()), &a.title)
    }
}

impl StreamProvider for Canned {
    fn id(&self) -> ProviderId {
        self.id
    }

    fn search<'a>(&'a self, q: &'a SearchQuery, kinds: Kinds) -> BoxFuture<'a, Result<Vec<RemoteHit>, StreamError>> {
        Box::pin(async move {
            if q.tongue().is_some() {
                return Ok(self.told.clone());
            }
            let needle = q.text().to_lowercase();
            let named = self.album.iter().filter(|a| kinds.albums && needle.contains(&a.title.to_lowercase()));
            let people = self.artist.iter().filter(|a| kinds.artists && needle.contains(&a.name.to_lowercase()));
            let people = people.map(|a| page_row(RemoteRef::Artist(a.target.clone()), &a.name));
            let pages: Vec<RemoteHit> = named.map(album_row).chain(people).collect();
            Ok(pages
                .iter()
                .chain(&self.rows)
                .filter(|h| kinds.tracks || !h.target.kind().is_playable())
                .filter(|h| !h.target.kind().is_playable() || says(h, &needle))
                .take(usize::from(q.limit()))
                .cloned()
                .collect())
        })
    }

    fn resolve<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, Result<Resolved, StreamError>> {
        Box::pin(async move {
            let a = self.audio.as_ref().ok_or(StreamError::NotFound)?;
            let row = self.rows.iter().find(|h| matches!(&h.target, RemoteRef::Track { stream, .. } if stream == r));
            Ok(Resolved {
                stream: r.clone(),
                url: a.url.clone(),
                format_id: None,
                container: Some(a.container.clone()),
                codec: None,
                bitrate_kbps: None,
                sample_rate: None,
                size: None,
                transport: Transport::File,
                headers: Vec::new(),
                expires_at: None,
                available_at: None,
                duration_ms: row.and_then(|h| h.duration_ms),
                skips: a.skips.clone(),
                tags: self.tags.clone(),
            })
        })
    }

    fn skips<'a>(&'a self, _: &'a StreamRef) -> BoxFuture<'a, Vec<SkipSegment>> {
        Box::pin(async { self.audio.as_ref().map(|a| a.skips.clone()).unwrap_or_default() })
    }

    fn look_up_clients(&self) -> Vec<LookUpClient> {
        self.clients.clone()
    }

    fn album<'a>(&'a self, at: &'a AlbumRef) -> BoxFuture<'a, Result<RemoteAlbum, StreamError>> {
        Box::pin(async move { self.album.clone().filter(|a| a.target == *at).ok_or(StreamError::NotFound) })
    }

    fn artist<'a>(&'a self, at: &'a ArtistRef) -> BoxFuture<'a, Result<RemoteArtist, StreamError>> {
        Box::pin(async move { self.artist.clone().filter(|a| a.target == *at).ok_or(StreamError::NotFound) })
    }

    fn health(&self) -> BoxFuture<'_, ProviderHealth> {
        Box::pin(async { ProviderHealth { provider: self.id, state: ProviderState::Ok, extractor: None } })
    }
}
