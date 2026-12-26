//! What the API needs from outside its crate, plugged in by the `chorusd` binary
//! (design/API-ADMIN.md §Ports): the ListenBrainz/Last.fm clients that check a credential before
//! it is saved ([`SinkLinks`]) and the listen-history import pipeline ([`ListenImports`]). Both
//! live in chorus-server (over chorus-providers), which depends on this crate, so the API reaches
//! them through these traits; tests plug in fakes.
//!
//! On-demand lyrics lookups ([`LyricsFetch`]) are a port too: LRCLIB's client lives in
//! chorus-server with the background sweep, which shares it.
//!
//! [`Ports`] also keeps the two flows' in-memory state: Last.fm web-auths in progress and the
//! listen imports (see [`crate::imports`]; their state is in the database since G-002).

use std::collections::HashMap;
use std::fmt::Debug;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use chorus_domain::entity::Recording;
use chorus_domain::id::{Id, UserId};
use chorus_domain::listen::ImportFormat;
use chorus_domain::outbox::{BaseUrl, Sink};
use chorus_domain::secret::Secret;
use chorus_domain::time::UnixMs;
use chorus_services::lyrics_fetch::LookupNow;
use chorus_services::metadata::MetadataError;
use chorus_services::playlist_files::exports::Found as Export;
use chorus_wire::discogs::{DiscogsList, DiscogsPage};
use chorus_wire::imports::ImportFileReport;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Why a credential couldn't be checked or linked. Texts never hold a credential.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkError {
    /// The service refused it (a wrong token, a denied approval): the caller's to fix (400).
    Refused(String),
    /// The service couldn't be reached or answered nonsense (502).
    Unavailable(String),
    /// This server can't do it (no Last.fm API account) (409).
    NotConfigured(&'static str),
}

/// A linked Last.fm session: the account name and its session key.
#[derive(Debug)]
pub struct LastFmSession {
    pub name: String,
    pub key: Secret<String>,
}

/// Checking and linking sink credentials (chorus-server's ListenBrainz and Last.fm clients), at
/// any server that speaks the protocol.
pub trait SinkLinks: Send + Sync + Debug {
    /// Whether Last.fm can be linked at all on this server.
    fn lastfm_available(&self) -> bool;
    /// Why Last.fm refuses this server's API account, and since when, while it does [G-055].
    fn lastfm_refusal(&self) -> Option<(String, UnixMs)> {
        None
    }
    /// Where an account goes when the caller names no server.
    fn default_url(&self, protocol: Sink) -> BaseUrl;
    /// Check a ListenBrainz token with the server at `url`; the account name it belongs to.
    fn check_lb_token<'a>(
        &'a self,
        url: &'a BaseUrl,
        token: &'a Secret<String>,
    ) -> BoxFuture<'a, Result<String, LinkError>>;
    /// How many listens `user` has at the ListenBrainz at `url`; `None`: it can't be known now.
    fn lb_listens<'a>(&'a self, _url: &'a BaseUrl, _user: &'a str) -> BoxFuture<'a, Option<u64>> {
        Box::pin(std::future::ready(None))
    }
    /// Check this server's Last.fm API account with Last.fm, keep it and use it from now on.
    fn set_lastfm_app(&self, key: Secret<String>, secret: Secret<String>) -> BoxFuture<'_, Result<(), LinkError>>;
    /// Start Last.fm's web-auth at `url`: (request token, the page the person approves it on).
    fn lastfm_start<'a>(&'a self, url: &'a BaseUrl) -> BoxFuture<'a, Result<(String, String), LinkError>>;
    /// The session once the person approved the token; `None` while they haven't yet.
    fn lastfm_session<'a>(
        &'a self,
        url: &'a BaseUrl,
        token: &'a str,
    ) -> BoxFuture<'a, Result<Option<LastFmSession>, LinkError>>;
}

/// The listen-history import pipeline (chorus-server `import`).
pub trait ListenImports: Send + Sync + Debug {
    /// Import one uploaded file (`name` is the name it was uploaded as) for `user`. A file that
    /// isn't an export of `format` is reported as ignored, not failed. `forward`: the listens go on
    /// to the user's scrobble accounts. `Err` stops the import;
    /// listens stored before it are kept.
    fn import_file<'a>(
        &'a self,
        user: UserId,
        format: ImportFormat,
        name: &'a str,
        path: &'a Path,
        forward: bool,
    ) -> BoxFuture<'a, Result<ImportFileReport, String>>;
}

/// Looking up one recording's lyrics now (chorus-server's LRCLIB client, the one the background
/// sweep uses, so both share its one-request-a-second pacing). `None` when lookups are off.
pub trait LyricsFetch: Send + Sync + Debug {
    fn lookup_now(&self, recording: Id<Recording>) -> BoxFuture<'_, Option<Result<LookupNow, String>>>;
}

/// Pages of Discogs to read, asked for live (`chorusd` has them with a token).
pub trait DiscogsPages: Send + Sync + Debug {
    fn page<'a>(&'a self, kind: &'a str, id: u64) -> BoxFuture<'a, Result<Option<DiscogsPage>, MetadataError>>;
    fn list<'a>(
        &'a self,
        kind: &'a str,
        id: u64,
        page: u32,
    ) -> BoxFuture<'a, Result<Option<DiscogsList>, MetadataError>>;
    fn search<'a>(&'a self, words: &'a str, page: u32) -> BoxFuture<'a, Result<DiscogsList, MetadataError>>;
}

/// The default when nothing is plugged in (tests, tools): every call says it isn't available.
#[derive(Debug, Clone, Copy)]
pub struct Unwired;

const UNWIRED: &str = "not available on this server";

impl SinkLinks for Unwired {
    fn lastfm_available(&self) -> bool {
        false
    }

    fn default_url(&self, protocol: Sink) -> BaseUrl {
        protocol.default_url()
    }

    fn check_lb_token<'a>(&'a self, _: &'a BaseUrl, _: &'a Secret<String>) -> BoxFuture<'a, Result<String, LinkError>> {
        Box::pin(async { Err(LinkError::NotConfigured(UNWIRED)) })
    }

    fn set_lastfm_app(&self, _: Secret<String>, _: Secret<String>) -> BoxFuture<'_, Result<(), LinkError>> {
        Box::pin(async { Err(LinkError::NotConfigured(UNWIRED)) })
    }

    fn lastfm_start<'a>(&'a self, _: &'a BaseUrl) -> BoxFuture<'a, Result<(String, String), LinkError>> {
        Box::pin(async { Err(LinkError::NotConfigured(UNWIRED)) })
    }

    fn lastfm_session<'a>(
        &'a self,
        _: &'a BaseUrl,
        _: &'a str,
    ) -> BoxFuture<'a, Result<Option<LastFmSession>, LinkError>> {
        Box::pin(async { Err(LinkError::NotConfigured(UNWIRED)) })
    }
}

impl ListenImports for Unwired {
    fn import_file<'a>(
        &'a self,
        _: UserId,
        _: ImportFormat,
        _: &'a str,
        _: &'a Path,
        _: bool,
    ) -> BoxFuture<'a, Result<ImportFileReport, String>> {
        Box::pin(async { Err(format!("listen imports are {UNWIRED}")) })
    }
}

impl LyricsFetch for Unwired {
    fn lookup_now(&self, _: Id<Recording>) -> BoxFuture<'_, Option<Result<LookupNow, String>>> {
        Box::pin(async { None })
    }
}

/// Last.fm's request tokens live 60 minutes.
const LASTFM_TOKEN_LIFE: Duration = Duration::from_secs(60 * 60);
/// How long the playlists found in an export wait to be chosen.
const EXPORT_LIFE: Duration = Duration::from_secs(3600);
/// A Last.fm web-auth in progress: who started it, for which server, and what it starts with.
#[derive(Debug, Clone)]
pub(crate) struct PendingLastFm {
    pub user: UserId,
    pub base_url: BaseUrl,
    pub backfill_since: Option<UnixMs>,
    at: Instant,
}

/// The ports and the in-memory state of their flows.
#[derive(Debug)]
pub struct Ports {
    pub links: Arc<dyn SinkLinks>,
    pub imports: Arc<dyn ListenImports>,
    /// On-demand lyrics lookups (off unless `chorusd` plugs LRCLIB in: [`Ports::with_lyrics`]).
    pub lyrics: Arc<dyn LyricsFetch>,
    /// Where uploaded export files wait while they are imported (`chorusd` puts it next to the
    /// database; not `/tmp`, which may be RAM).
    pub spool: PathBuf,
    /// The metadata sources `chorusd` wired (MusicBrainz, the catalogue file): none until
    /// [`Ports::with_metadata`].
    pub metadata: Option<chorus_services::metadata::Metadata>,
    /// Discogs, with a token ([`Ports::with_discogs`]).
    pub discogs: Option<Arc<dyn DiscogsPages>>,
    /// The radios' map of music and their turns (`chorusd` opens the map: [`Ports::with_map`]).
    pub radio: crate::radio::Desk,
    /// The song file, for songs to try (`chorusd` opens it: [`Ports::with_songs`]).
    pub songs: Option<chorus_services::songs_to_try::Songs>,
    /// The server's recent warnings and errors (`chorusd`'s log layer fills it: [`Ports::with_log`]).
    pub log: crate::status::LogRing,
    /// What copies the audio CDs put into the server's drives.
    pub discs: Option<chorus_services::discs::Copier>,
    /// Last.fm web-auths started, by request token.
    lastfm_pending: Mutex<HashMap<String, PendingLastFm>>,
    /// The export each person looked at last, until its playlists are chosen.
    exports: Mutex<HashMap<UserId, LookedAt>>,
}

#[derive(Debug)]
struct LookedAt {
    id: String,
    found: Arc<Vec<Export>>,
    at: Instant,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // The state stays consistent between statements, so a panic elsewhere doesn't spoil it.
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Ports {
    pub fn new(links: Arc<dyn SinkLinks>, imports: Arc<dyn ListenImports>) -> Self {
        Self {
            links,
            imports,
            lyrics: Arc::new(Unwired),
            spool: std::env::temp_dir().join("chorus-imports"),
            metadata: None,
            discogs: None,
            radio: crate::radio::Desk::default(),
            songs: None,
            log: crate::status::LogRing::default(),
            discs: None,
            lastfm_pending: Mutex::default(),
            exports: Mutex::default(),
        }
    }

    /// Look lyrics up on demand through `lyrics`.
    #[must_use]
    pub fn with_lyrics(mut self, lyrics: Arc<dyn LyricsFetch>) -> Self {
        self.lyrics = lyrics;
        self
    }

    /// Ask these metadata sources (shared with the background sweeps: one rate limit).
    #[must_use]
    pub fn with_metadata(mut self, metadata: chorus_services::metadata::Metadata) -> Self {
        self.metadata = Some(metadata);
        self
    }

    /// Show pages of Discogs.
    #[must_use]
    pub fn with_discogs(mut self, discogs: Option<Arc<dyn DiscogsPages>>) -> Self {
        self.discogs = discogs;
        self
    }

    /// Radios go by this map of music; without one, by what the metadata sources say of the library's artists.
    #[must_use]
    pub fn with_map(mut self, map: Option<chorus_services::radio::Map>) -> Self {
        self.radio = crate::radio::Desk::new(map);
        self
    }

    /// Songs to try come from this song file too, also for who has no `ListenBrainz` account.
    #[must_use]
    pub fn with_songs(mut self, songs: Option<chorus_services::songs_to_try::Songs>) -> Self {
        self.songs = songs;
        self
    }

    /// Show the server's warnings and errors from `log` on the Server page.
    #[must_use]
    pub fn with_log(mut self, log: crate::status::LogRing) -> Self {
        self.log = log;
        self
    }

    /// Show what `discs` copies, and copy one again.
    #[must_use]
    pub fn with_discs(mut self, discs: Option<chorus_services::discs::Copier>) -> Self {
        self.discs = discs;
        self
    }

    /// Spool uploads under `dir` instead of the system temp dir.
    #[must_use]
    pub fn with_spool(mut self, dir: PathBuf) -> Self {
        self.spool = dir;
        self
    }

    /// Nothing plugged in (see [`Unwired`]).
    pub fn none() -> Self {
        Self::new(Arc::new(Unwired), Arc::new(Unwired))
    }

    /// Remember that `user` started a Last.fm web-auth with `token` for an account at `base_url`.
    pub(crate) fn lastfm_started(&self, user: UserId, token: &str, base_url: BaseUrl, backfill_since: Option<UnixMs>) {
        let mut pending = lock(&self.lastfm_pending);
        pending.retain(|_, p| p.at.elapsed() < LASTFM_TOKEN_LIFE);
        pending.insert(token.to_owned(), PendingLastFm { user, base_url, backfill_since, at: Instant::now() });
    }

    /// The web-auth `user` started with `token`, unless it expired (someone else's is `None`).
    pub(crate) fn lastfm_pending(&self, user: UserId, token: &str) -> Option<PendingLastFm> {
        lock(&self.lastfm_pending).get(token).filter(|p| p.user == user && p.at.elapsed() < LASTFM_TOKEN_LIFE).cloned()
    }

    /// Keep what was found in `user`'s export, in place of their last one. By what it is asked for again.
    pub(crate) fn keep_export(&self, user: UserId, found: Vec<Export>) -> String {
        let id = uuid::Uuid::now_v7().to_string();
        let mut kept = lock(&self.exports);
        kept.retain(|_, k| k.at.elapsed() < EXPORT_LIFE);
        kept.insert(user, LookedAt { id: id.clone(), found: Arc::new(found), at: Instant::now() });
        id
    }

    pub(crate) fn export(&self, user: UserId, id: &str) -> Option<Arc<Vec<Export>>> {
        let kept = lock(&self.exports);
        kept.get(&user).filter(|k| k.id == id && k.at.elapsed() < EXPORT_LIFE).map(|k| k.found.clone())
    }

    pub(crate) fn lastfm_done(&self, token: &str) {
        lock(&self.lastfm_pending).remove(token);
    }
}
