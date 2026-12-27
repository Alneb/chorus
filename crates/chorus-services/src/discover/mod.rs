//! Discovery (docs/design/DISCOVERY.md): the stream providers, their health, and (from B5) the
//! merged search over the library, the catalogue and the providers.
//!
//! [`Discover`] is one per server, like `Search` and `Scrobbles`: chorusd builds it with the
//! provider adapters (`chorus-providers::stream`, each behind its breaker and rate bucket) and
//! the extractor supervisor; tests build it with fakes. Adapters reach it as `state.discover`.
//!
//! Built so far (B1):
//! * [`Discover::search`]: every provider in parallel up to a deadline (1.5 s by default, §9);
//!   a provider that is late is reported `late`, never as an error, and its answer still lands
//!   in a 10-minute answer cache so repeating the search shows it ([`cache`]);
//! * [`hits`]: a hit's signed id, and what playing or keeping one does (B3);
//! * [`Discover::audio`]: a stream's bytes, proxied ([`RemoteAudio`]), resolved ahead by
//!   [`Discover::prepare`] (the top search hit, what plays next);
//! * [`Discover::providers`]: each provider's state and the extractor's health (G-189).

pub mod beyond;
pub mod cache;
pub mod cookies;
pub mod cover;
pub mod extractor_state;
pub mod guid;
pub mod hits;
pub mod identify;
pub mod length;
pub(crate) mod on_album;
pub mod once;
pub mod portraits;
pub mod readings;
pub mod search;
pub mod stand_in;
pub mod stream_cache;

use std::sync::{Arc, OnceLock};

use chorus_domain::skip::SkipSegment;
use chorus_domain::stream::{AlbumRef, ArtistRef, BandcampItemUrl, ProviderId, StreamRef};

pub use chorus_providers::extract::update::layout::EnvName;
pub use chorus_providers::extract::update::state::StateStore;
pub use chorus_providers::extract::update::{HoldChange, UpdateAlert, UpdateStatus, Updater, set_hold};
pub use chorus_providers::extract::{Counters, Extractor, Launch, Sandbox, Status as ExtractorStatus};
use chorus_providers::shops::Shops;
pub use chorus_providers::stream::canned::Canned;
pub use chorus_providers::stream::fetch::{ByteRange, FetchError, Opened, RemoteAudio};
pub use chorus_providers::stream::{
    Cause, Kinds, LookUpClient, PageWords, ProviderHealth, ProviderState, RemoteAlbum, RemoteArtist, RemoteHit,
    Resolved, SearchQuery, StreamError, StreamProvider, Transport,
};
use chorus_providers::stream::{budget, fetch, invidious};
pub use extractor_state::DbState;
pub use search::{ProviderOutcome, SearchAnswer, SearchStatus, Wait};

pub use stream_cache::{Kept, StreamCache};

/// What a resolve ahead ([`Discover::prepare`]) is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ahead {
    /// About to play: the queue's playing entry, a search hit being played.
    Playing,
    /// A guess: a search's top song, the queue's next entries. Shed when no worker is spare.
    Guess,
}

/// One per server: the providers and the extractor behind them.
#[derive(Debug, Clone)]
pub struct Discover {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    /// In the owner's preference order (DISCOVERY.md Q3), which is also the answer's order.
    providers: Vec<Arc<dyn StreamProvider>>,
    extractor: Option<Extractor>,
    /// The extractor's updater (G-161), when automatic updates are on.
    updater: Option<Arc<Updater>>,
    cache: cache::AnswerCache<cache::Key, Vec<RemoteHit>>,
    /// The searches the providers are answering now.
    asked: search::Asked,
    /// The providers that gave a person no answer.
    silent: search::Silent,
    /// The songs shown to apps that know only a library.
    beyond: beyond::Memory,
    albums: cache::AnswerCache<AlbumRef, RemoteAlbum>,
    artists: cache::AnswerCache<ArtistRef, RemoteArtist>,
    words: cache::AnswerCache<BandcampItemUrl, PageWords>,
    /// The music shops asked for covers nobody else has; unset: none.
    shops: OnceLock<Shops>,
    /// The HTTP client for audio, made on first use.
    audio: OnceLock<fetch::Client>,
    /// Who tells what else a song is called; unset: nobody.
    names: OnceLock<Arc<dyn readings::SongNames>>,
    /// The full sound of what people bought at Bandcamp; unset: nobody's.
    full: OnceLock<crate::bandcamp::full::FullSound>,
    /// Where played songs are kept; unset: nowhere.
    kept: OnceLock<StreamCache>,
    /// Resolve each search's top song in the background, so a
    /// play of it starts from the provider's URL cache instead of a 2–3 s resolve.
    pre_resolve: std::sync::atomic::AtomicBool,
    /// Wakes the search for saved albums' songs (`whole/save.rs`).
    saves: Arc<tokio::sync::Notify>,
    /// The downloads' wake-up and the one being fetched (`crate::downloads`).
    downloads: crate::downloads::Board,
    /// The streams being fetched now, for the player's waiting words (`crate::stream_status`).
    streams: crate::stream_status::Board,
    /// Other services' rows that play for refused ones.
    stand_ins: stand_in::StandIns,
    /// Albums no provider had a list of, and since when: their page is opened again and again.
    unlisted: std::sync::Mutex<std::collections::HashMap<i64, std::time::Instant>>,
}

/// A provider that knew no such album isn't asked again for this long.
const UNLISTED_FOR: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

/// A provider's stream, kept on the way when this server keeps them.
#[derive(Debug)]
pub struct StreamAudio {
    audio: RemoteAudio,
    keep: Option<StreamCache>,
}

impl StreamAudio {
    pub const fn resolved(&self) -> &Resolved {
        self.audio.resolved()
    }

    /// See [`RemoteAudio::wait_available`].
    pub async fn wait_available(&self) {
        self.audio.wait_available().await;
    }

    /// Fetch it whole into the stream cache. `None`: this server doesn't keep it (no cache, or a
    /// stream in pieces).
    pub async fn keep(self) -> Result<Option<Kept>, FetchError> {
        match self.keep {
            Some(cache) if self.audio.resolved().transport == Transport::File => cache.bring(self.audio).await,
            _ => Ok(None),
        }
    }

    /// Whether the provider gives it, found out before anybody was answered: the fetch into the stream cache
    /// begins. Nothing where nothing is kept; [`Self::open`] says it then.
    pub async fn begin(&self) -> Result<(), FetchError> {
        match &self.keep {
            Some(cache) if self.audio.resolved().transport == Transport::File => cache.begin(&self.audio).await,
            _ => Ok(()),
        }
    }

    /// Ask the provider for another address: this one stopped working.
    pub async fn renew(&mut self) -> Result<(), StreamError> {
        self.audio.renew().await
    }

    /// See [`RemoteAudio::forget`].
    pub fn forget(&self) {
        self.audio.forget();
    }

    /// Start reading `range`.
    pub async fn open(self, range: ByteRange) -> Result<Opened, FetchError> {
        match self.keep {
            Some(cache) => cache.open(self.audio, range).await,
            None => self.audio.open(range).await,
        }
    }
}

/// What `/api/discover/providers` reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvidersReport {
    pub providers: Vec<ProviderHealth>,
    pub extractor: Option<ExtractorStatus>,
}

impl Discover {
    /// A server with no stream providers (tests, tools, a server started without discovery):
    /// searches answer nothing, with no provider listed.
    pub fn none() -> Self {
        Self::new(Vec::new(), None)
    }

    /// Notified when an album was saved whose songs have to be looked for.
    pub fn saves_wake(&self) -> Arc<tokio::sync::Notify> {
        self.inner.saves.clone()
    }

    /// Notified when songs were asked to be fetched into the library.
    pub fn downloads_wake(&self) -> Arc<tokio::sync::Notify> {
        self.inner.downloads.wake()
    }

    /// The song being fetched into the library now.
    pub fn downloads_board(&self) -> &crate::downloads::Board {
        &self.inner.downloads
    }

    /// The streams playing now, and recent failures.
    pub fn streams_board(&self) -> &crate::stream_status::Board {
        &self.inner.streams
    }

    pub fn new(providers: Vec<Arc<dyn StreamProvider>>, extractor: Option<Extractor>) -> Self {
        Self::with_updater(providers, extractor, None)
    }

    /// [`Discover::new`] with the extractor's updater (its background task is the caller's).
    pub fn with_updater(
        mut providers: Vec<Arc<dyn StreamProvider>>,
        extractor: Option<Extractor>,
        updater: Option<Arc<Updater>>,
    ) -> Self {
        providers.sort_by_key(|p| p.id());
        Self {
            inner: Arc::new(Inner {
                providers,
                extractor,
                updater,
                cache: cache::AnswerCache::default(),
                asked: search::Asked::default(),
                silent: search::Silent::default(),
                beyond: beyond::Memory::default(),
                albums: cache::AnswerCache::lasting(cache::PAGE_TTL),
                artists: cache::AnswerCache::lasting(cache::PAGE_TTL),
                words: cache::AnswerCache::lasting(cache::PAGE_TTL),
                shops: OnceLock::new(),
                audio: OnceLock::new(),
                names: OnceLock::new(),
                full: OnceLock::new(),
                kept: OnceLock::new(),
                pre_resolve: std::sync::atomic::AtomicBool::new(false),
                saves: Arc::default(),
                downloads: crate::downloads::Board::default(),
                streams: crate::stream_status::Board::default(),
                stand_ins: stand_in::StandIns::default(),
                unlisted: std::sync::Mutex::default(),
            }),
        }
    }

    /// Whether the providers were asked for this album's list lately and had none.
    pub(crate) fn nobody_lists(&self, album: chorus_domain::id::Id<chorus_domain::entity::Release>) -> bool {
        let mut all = self.inner.unlisted.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        all.retain(|_, since| since.elapsed() < UNLISTED_FOR);
        all.contains_key(&album.raw())
    }

    pub(crate) fn note_nobody_lists(&self, album: chorus_domain::id::Id<chorus_domain::entity::Release>) {
        let mut all = self.inner.unlisted.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        all.insert(album.raw(), std::time::Instant::now());
    }

    /// Ask these shops for covers from now on (once, at the server's start).
    pub fn ask_shops(&self, shops: Shops) {
        let _ = self.inner.shops.set(shops);
    }

    pub(crate) fn shops(&self) -> Option<&Shops> {
        self.inner.shops.get()
    }

    /// Keep played songs in `cache` from now on (once, at the server's start).
    pub fn keep_streams(&self, cache: StreamCache) {
        let _ = self.inner.kept.set(cache);
    }

    /// The played songs' cache, when this server keeps them.
    pub fn stream_cache(&self) -> Option<&StreamCache> {
        self.inner.kept.get()
    }

    /// Play what people bought at Bandcamp in its full sound (once, when the server starts).
    pub fn play_full(&self, full: crate::bandcamp::full::FullSound) {
        let _ = self.inner.full.set(full);
    }

    pub fn full_sound(&self) -> Option<&crate::bandcamp::full::FullSound> {
        self.inner.full.get()
    }

    /// A song played before, if it is still here.
    pub fn kept(&self, stream: &StreamRef) -> Option<Kept> {
        self.inner.kept.get()?.kept(stream)
    }

    /// Turn the top hit's background resolve on or off (off by default; the server turns it on).
    pub fn set_pre_resolve(&self, on: bool) {
        self.inner.pre_resolve.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    pub(crate) fn pre_resolve(&self) -> bool {
        self.inner.pre_resolve.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn provider(&self, id: ProviderId) -> Result<&Arc<dyn StreamProvider>, StreamError> {
        self.inner
            .providers
            .iter()
            .find(|p| p.id() == id)
            .ok_or_else(|| StreamError::Unavailable(id, "this server doesn't use it".into()))
    }

    /// A stream's audio, its URL resolved (at once when it was before).
    pub async fn audio(&self, stream: &StreamRef) -> Result<StreamAudio, StreamError> {
        let p = self.provider(stream.provider())?;
        let client = if let Some(c) = self.inner.audio.get() {
            c.clone()
        } else {
            let c = fetch::client().map_err(|e| StreamError::Unavailable(p.id(), e.message))?;
            self.inner.audio.get_or_init(|| c).clone()
        };
        let audio = RemoteAudio::resolve(p.clone(), client, stream).await?;
        Ok(StreamAudio { audio, keep: self.inner.kept.get().cloned() })
    }

    /// Whether [`Discover::album`] answers without asking the provider.
    pub fn has_album(&self, at: &AlbumRef) -> bool {
        self.inner.albums.get(at).is_some()
    }

    /// A provider's album with all its tracks.
    pub async fn album(&self, at: &AlbumRef) -> Result<RemoteAlbum, StreamError> {
        if let Some(known) = self.inner.albums.get(at) {
            return Ok(known);
        }
        let mut album = self.provider(at.provider())?.album(at).await?;
        // A provider's album page pictures the album, not each song: a song taken from it into
        // the library keeps the album's picture as its cover (else it has none).
        for t in &mut album.tracks {
            if t.thumbnail.is_none() {
                t.thumbnail.clone_from(&album.thumbnail);
            }
        }
        self.inner.albums.put(at.clone(), album.clone());
        Ok(album)
    }

    /// What the artist wrote on a page of theirs at Bandcamp.
    pub async fn page_words(&self, page: &BandcampItemUrl) -> Result<PageWords, StreamError> {
        if let Some(known) = self.inner.words.get(page) {
            return Ok(known);
        }
        let words = self.provider(ProviderId::Bandcamp)?.page_words(page).await?;
        self.inner.words.put(page.clone(), words.clone());
        Ok(words)
    }

    /// A provider's album read a moment ago; nobody is asked.
    pub(crate) fn seen_album(&self, at: &AlbumRef) -> Option<RemoteAlbum> {
        self.inner.albums.get(at)
    }

    /// A provider's artist page read a moment ago; nobody is asked.
    pub(crate) fn seen_artist(&self, at: &ArtistRef) -> Option<RemoteArtist> {
        self.inner.artists.get(at)
    }

    /// A provider's artist page.
    pub async fn artist(&self, at: &ArtistRef) -> Result<RemoteArtist, StreamError> {
        if let Some(known) = self.inner.artists.get(at) {
            return Ok(known);
        }
        let asked = self.provider(at.provider())?.artist(at).await;
        if budget::who() == budget::Who::Person {
            self.inner.silent.heard(at.provider(), asked.as_ref().err());
        }
        let artist = asked?;
        self.inner.artists.put(at.clone(), artist.clone());
        Ok(artist)
    }

    /// How an app asks `stream`'s provider for it by itself (docs/design/CLIENT-LOOKUPS.md): empty when
    /// the provider wants more than one plain request.
    pub fn look_up_clients(&self, stream: &StreamRef) -> Vec<LookUpClient> {
        self.provider(stream.provider()).map(|p| p.look_up_clients()).unwrap_or_default()
    }

    /// The parts of a stream to skip while it plays (empty when no source knows any).
    pub async fn skips(&self, stream: &StreamRef) -> Result<Vec<SkipSegment>, StreamError> {
        // They are the video's: another service's recording has none of its talk.
        if self.stand_in(stream).is_some() {
            return Ok(Vec::new());
        }
        Ok(self.provider(stream.provider())?.skips(stream).await)
    }

    /// Resolve these streams in the background, when the server may ([`Self::set_pre_resolve`]):
    /// a play that starts meanwhile joins the resolve instead of starting its own. A guess
    /// ([`Ahead::Guess`]) runs as the extractor's background work: each resolve takes a worker
    /// only while another stays free for a person, and is shed otherwise. What is about to play
    /// ([`Ahead::Playing`]) is never shed (review B2: one busy check for a whole batch had let
    /// guesses queue in front of searches, and shed the playing entry with them).
    pub fn prepare(&self, streams: Vec<StreamRef>, ahead: Ahead) {
        if !self.pre_resolve() {
            return;
        }
        for stream in streams {
            // Here already: nothing to ask.
            if self.kept(&stream).is_some() {
                continue;
            }
            let Ok(p) = self.provider(stream.provider()).cloned() else { continue };
            tokio::spawn(async move {
                let t = std::time::Instant::now();
                let resolve = p.resolve(&stream);
                let out = match ahead {
                    // An Invidious site is asked by the play itself, not before.
                    Ahead::Playing => invidious::ahead(resolve).await,
                    Ahead::Guess => chorus_providers::extract::background(resolve).await,
                };
                let took_ms = t.elapsed().as_millis();
                match out {
                    Ok(_) => tracing::debug!(%stream, took_ms, ?ahead, "stream resolved ahead"),
                    Err(e) => tracing::debug!(%stream, took_ms, ?ahead, error = %e, "stream not resolved ahead"),
                }
            });
        }
    }

    pub fn updater(&self) -> Option<&Arc<Updater>> {
        self.inner.updater.as_ref()
    }

    pub fn extractor(&self) -> Option<&Extractor> {
        self.inner.extractor.as_ref()
    }

    /// Each provider's health (breaker state included) and the extractor's.
    pub async fn providers(&self) -> ProvidersReport {
        let mut providers = Vec::with_capacity(self.inner.providers.len());
        for p in &self.inner.providers {
            providers.push(p.health().await);
        }
        ProvidersReport { providers, extractor: self.inner.extractor.as_ref().map(Extractor::status) }
    }
}
