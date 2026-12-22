//! The installation's Last.fm API account (docs/design/SCROBBLES.md §"The Last.fm API account").
//! The start flags win; otherwise the account an administrator enters in Settings, sealed in the
//! database under the server key and in use at once.

use std::sync::{Arc, PoisonError, RwLock};

use chorus_auth::seal::Sealer;
use chorus_domain::outbox::BaseUrl;
use chorus_domain::secret::Secret;
use chorus_domain::time::UnixMs;
use chorus_providers::lastfm::{ApiAccount, AppRefusal, AppStanding};
use chorus_store::Store;
use tracing::warn;

/// The Last.fm application: its API key and shared secret (installation-wide).
#[derive(Debug)]
pub struct LastFmApp {
    pub url: String,
    pub auth_url: String,
    api_key: Secret<String>,
    shared_secret: Secret<String>,
    /// What Last.fm has against it, as its clients heard.
    standing: Arc<AppStanding>,
}

/// How long deliveries stop after Last.fm refused the API account, before one tries again (the key
/// may have been fixed there; a new one entered here is used at once) [G-055].
const PAUSE_MS: i64 = 60 * 60 * 1000;

impl LastFmApp {
    /// An API account, as the start flags give it.
    pub fn new(url: String, auth_url: String, api_key: Secret<String>, shared_secret: Secret<String>) -> Self {
        Self { url, auth_url, api_key, shared_secret, standing: Arc::default() }
    }
}

/// The Last.fm-protocol endpoint of an account's address: Last.fm and Libre.fm serve `/2.0/`, and
/// a redirect from `/2.0` would turn a POST into a GET.
pub fn lastfm_endpoint(base_url: &BaseUrl) -> String {
    format!("{base_url}/")
}

/// `server_secret`'s name for the API account: its key and shared secret, one per line.
const LASTFM_APP: &str = "lastfm_app";

/// The Last.fm API account in use: the start flags', else the one an administrator entered
/// (sealed in the database), which takes effect at once.
#[derive(Debug)]
pub struct LastFmSlot {
    url: String,
    auth_url: String,
    /// The flags win: what they hold can't be changed while the server runs.
    from_flags: bool,
    app: RwLock<Option<Arc<LastFmApp>>>,
}

impl LastFmSlot {
    pub const fn new(url: String, auth_url: String, app: Option<Arc<LastFmApp>>) -> Self {
        Self { url, auth_url, from_flags: app.is_some(), app: RwLock::new(app) }
    }

    pub fn get(&self) -> Option<Arc<LastFmApp>> {
        self.app.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub const fn from_flags(&self) -> bool {
        self.from_flags
    }

    /// An API account at this server's Last.fm addresses, not in use yet.
    pub fn app(&self, api_key: String, shared_secret: String) -> LastFmApp {
        LastFmApp::new(self.url.clone(), self.auth_url.clone(), Secret::new(api_key), Secret::new(shared_secret))
    }

    /// Use the API account kept in the database, unless the flags gave one.
    pub async fn load(&self, store: &Store, sealer: &Sealer) -> anyhow::Result<()> {
        if self.from_flags {
            return Ok(());
        }
        let Some(record) = store.server_secret(LASTFM_APP).await? else { return Ok(()) };
        match sealer.open_server(LASTFM_APP, &record) {
            Ok(both) => {
                if let Some((key, secret)) = both.expose().split_once('\n') {
                    self.put(self.app(key.to_owned(), secret.to_owned()));
                } else {
                    warn!("the stored Last.fm API account is damaged; enter it again in Settings");
                }
            }
            Err(e) => warn!(error = %e, "the stored Last.fm API account can't be opened; enter it again in Settings"),
        }
        Ok(())
    }

    /// Keep an API account (checked by the caller) and use it from now on.
    pub async fn save(&self, store: &Store, sealer: &Sealer, app: LastFmApp) -> anyhow::Result<()> {
        let both = Secret::new(format!("{}\n{}", app.api_key.expose(), app.shared_secret.expose()));
        let record = sealer.seal_server(LASTFM_APP, &both)?;
        let mut tx = store.write().await?;
        tx.set_server_secret(LASTFM_APP, &record).await?;
        tx.lastfm_app_changed().await?;
        tx.commit().await?;
        self.put(app);
        Ok(())
    }

    fn put(&self, app: LastFmApp) {
        *self.app.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(app));
    }
}

impl LastFmApp {
    /// Whether an account at `base_url` is at the service that gave this API account.
    fn is_home(&self, base_url: &BaseUrl) -> bool {
        BaseUrl::parse(&self.url).is_ok_and(|u| u == *base_url)
    }

    /// Where the clients of an account at `base_url` note what is held against the API account.
    /// Another server knows nothing about Last.fm's keys: its word stays with that account.
    pub fn standing_for(&self, base_url: &BaseUrl) -> Arc<AppStanding> {
        if self.is_home(base_url) { self.standing.clone() } else { Arc::default() }
    }

    /// Last.fm refuses this API account, as last heard: why, and since when.
    pub fn refusal(&self) -> Option<AppRefusal> {
        self.standing.refusal()
    }

    /// Whether deliveries wait because of [`Self::refusal`].
    pub fn paused(&self, now: UnixMs) -> bool {
        self.refusal().is_some_and(|r| now.0.saturating_sub(r.last.0) < PAUSE_MS)
    }

    /// Where a person approves chorus for an account at `base_url`: the configured page for
    /// Last.fm itself, `<origin>/api/auth/` elsewhere (Libre.fm's layout).
    pub fn auth_url_for(&self, base_url: &BaseUrl) -> String {
        if self.is_home(base_url) { self.auth_url.clone() } else { format!("{}/api/auth/", base_url.origin()) }
    }

    /// A copy of the API account for one client (`ApiAccount` is deliberately not `Clone`).
    pub fn account(&self) -> ApiAccount {
        ApiAccount {
            api_key: Secret::new(self.api_key.expose().clone()),
            shared_secret: Secret::new(self.shared_secret.expose().clone()),
        }
    }
}
