//! What the API needs from outside its crate, plugged in by the `chorusd` binary
//! (design/API-ADMIN.md §Ports): the ListenBrainz/Last.fm clients that check a credential before
//! it is saved ([`SinkLinks`]) and the listen-history import pipeline ([`ListenImports`]). Both
//! live in chorus-server (over chorus-providers), which depends on this crate, so the API reaches
//! them through these traits; tests plug in fakes.
//!
//! [`Ports`] also keeps the two flows' in-memory state: Last.fm web-auths in progress and the
//! listen imports of this process (see [`crate::imports`]).

use std::collections::HashMap;
use std::fmt::Debug;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use chorus_domain::id::UserId;
use chorus_domain::listen::ImportSource;
use chorus_domain::secret::Secret;
use chorus_wire::imports::{ImportFileReport, ImportId, ImportStatus};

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

/// Checking and linking sink credentials (chorus-server's ListenBrainz and Last.fm clients).
pub trait SinkLinks: Send + Sync + Debug {
    /// Whether Last.fm can be linked at all on this server.
    fn lastfm_available(&self) -> bool;
    /// Check a ListenBrainz token with the service; the account name it belongs to.
    fn check_lb_token<'a>(&'a self, token: &'a Secret<String>) -> BoxFuture<'a, Result<String, LinkError>>;
    /// Start Last.fm's web-auth: (request token, the page the person approves it on).
    fn lastfm_start(&self) -> BoxFuture<'_, Result<(String, String), LinkError>>;
    /// The session once the person approved the token; `None` while they haven't yet.
    fn lastfm_session<'a>(&'a self, token: &'a str) -> BoxFuture<'a, Result<Option<LastFmSession>, LinkError>>;
}

/// The listen-history import pipeline (chorus-server `import`).
pub trait ListenImports: Send + Sync + Debug {
    /// Import one uploaded file (`name` is the name it was uploaded as) for `user`. A file that
    /// isn't an export of `format` is reported as ignored, not failed. `Err` stops the import;
    /// listens stored before it are kept.
    fn import_file<'a>(
        &'a self,
        user: UserId,
        format: ImportSource,
        name: &'a str,
        path: &'a Path,
    ) -> BoxFuture<'a, Result<ImportFileReport, String>>;
}

/// The default when nothing is plugged in (tests, tools): every call says it isn't available.
#[derive(Debug, Clone, Copy)]
pub struct Unwired;

const UNWIRED: &str = "not available on this server";

impl SinkLinks for Unwired {
    fn lastfm_available(&self) -> bool {
        false
    }

    fn check_lb_token<'a>(&'a self, _: &'a Secret<String>) -> BoxFuture<'a, Result<String, LinkError>> {
        Box::pin(async { Err(LinkError::NotConfigured(UNWIRED)) })
    }

    fn lastfm_start(&self) -> BoxFuture<'_, Result<(String, String), LinkError>> {
        Box::pin(async { Err(LinkError::NotConfigured(UNWIRED)) })
    }

    fn lastfm_session<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Result<Option<LastFmSession>, LinkError>> {
        Box::pin(async { Err(LinkError::NotConfigured(UNWIRED)) })
    }
}

impl ListenImports for Unwired {
    fn import_file<'a>(
        &'a self,
        _: UserId,
        _: ImportSource,
        _: &'a str,
        _: &'a Path,
    ) -> BoxFuture<'a, Result<ImportFileReport, String>> {
        Box::pin(async { Err(format!("listen imports are {UNWIRED}")) })
    }
}

/// Last.fm's request tokens live 60 minutes.
const LASTFM_TOKEN_LIFE: Duration = Duration::from_secs(60 * 60);
/// Finished imports kept for their reports (the oldest go first), per process.
const KEPT_IMPORTS: usize = 100;

/// One listen import of this process.
#[derive(Debug, Clone)]
pub(crate) struct ImportJob {
    pub user: UserId,
    pub status: ImportStatus,
}

/// The ports and the in-memory state of their flows.
#[derive(Debug)]
pub struct Ports {
    pub links: Arc<dyn SinkLinks>,
    pub imports: Arc<dyn ListenImports>,
    /// Where uploaded export files wait while they are imported (`chorusd` puts it next to the
    /// database; not `/tmp`, which may be RAM).
    pub spool: PathBuf,
    /// Last.fm web-auths started: request token → (who started it, when).
    lastfm_pending: Mutex<HashMap<String, (UserId, Instant)>>,
    jobs: Mutex<Jobs>,
}

#[derive(Debug, Default)]
pub(crate) struct Jobs {
    next: ImportId,
    pub by_id: std::collections::BTreeMap<ImportId, ImportJob>,
}

impl Jobs {
    /// A new job's id; the oldest finished ones beyond [`KEPT_IMPORTS`] are forgotten.
    pub fn add(&mut self, user: UserId, mut status: ImportStatus) -> ImportId {
        self.next += 1;
        status.id = self.next;
        self.by_id.insert(self.next, ImportJob { user, status });
        let finished: Vec<ImportId> = self
            .by_id
            .iter()
            .filter(|(_, j)| j.status.finished_at.is_some())
            .map(|(id, _)| *id)
            .collect();
        for id in finished.iter().take(finished.len().saturating_sub(KEPT_IMPORTS)) {
            self.by_id.remove(id);
        }
        self.next
    }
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
            spool: std::env::temp_dir().join("chorus-imports"),
            lastfm_pending: Mutex::default(),
            jobs: Mutex::default(),
        }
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

    /// Remember that `user` started a Last.fm web-auth with `token`.
    pub(crate) fn lastfm_started(&self, user: UserId, token: &str) {
        let mut pending = lock(&self.lastfm_pending);
        pending.retain(|_, (_, at)| at.elapsed() < LASTFM_TOKEN_LIFE);
        pending.insert(token.to_owned(), (user, Instant::now()));
    }

    /// Whether `user` started a web-auth with `token` that hasn't expired.
    pub(crate) fn lastfm_is_pending(&self, user: UserId, token: &str) -> bool {
        lock(&self.lastfm_pending).get(token).is_some_and(|(u, at)| *u == user && at.elapsed() < LASTFM_TOKEN_LIFE)
    }

    pub(crate) fn lastfm_done(&self, token: &str) {
        lock(&self.lastfm_pending).remove(token);
    }

    pub(crate) fn jobs(&self) -> MutexGuard<'_, Jobs> {
        lock(&self.jobs)
    }
}
