//! The words Last.fm's listeners tag music with (docs/design/GENRES.md) [G-330], read with the server's API account when
//! there is one. An account entered in Settings is used at once, and nobody's own Last.fm account is involved.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use chorus_domain::outbox::BaseUrl;
use chorus_domain::retry::RetryClass;
use chorus_domain::time::UnixMs;
use chorus_metadata::lookup::SourceError;
use chorus_metadata::model::Source;
use chorus_metadata::words::{Named, PeoplesWords, Standing, WordsFuture};
use chorus_providers::http::ProviderError;
use chorus_providers::lastfm::{LastFm, Titled};
use chorus_services::scrobble::now;
use tokio::time::Instant;

use crate::lastfm_app::{LastFmApp, lastfm_endpoint};
use crate::sinks::SinkConfig;

/// Between two questions.
const INTERVAL: Duration = Duration::from_secs(1);
/// An API account that was refused (its owner has no Pro, say) isn't tried again for this long; another one is.
const REST_MS: i64 = 24 * 3600 * 1000;

#[derive(Debug)]
pub struct LastFmWords {
    config: Arc<SinkConfig>,
    interval: Duration,
    /// When the last question was answered.
    last: tokio::sync::Mutex<Option<Instant>>,
    client: Mutex<Option<Client>>,
}

/// A client and the API account it is for.
#[derive(Debug, Clone)]
struct Client {
    app: Arc<LastFmApp>,
    lastfm: Arc<LastFm>,
    /// The account was refused: it rests until then.
    rests: Option<UnixMs>,
}

fn failed(e: ProviderError) -> SourceError {
    SourceError { origin: Source::LastFm, class: e.class, message: e.message }
}

impl LastFmWords {
    pub fn new(config: Arc<SinkConfig>) -> Self {
        Self::paced(config, INTERVAL)
    }

    /// With another pause between questions (tests).
    pub fn paced(config: Arc<SinkConfig>, interval: Duration) -> Self {
        Self { config, interval, last: tokio::sync::Mutex::default(), client: Mutex::default() }
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, Option<Client>> {
        self.client.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The client of the API account in use now.
    fn client(&self, app: Arc<LastFmApp>) -> Result<Arc<LastFm>, ProviderError> {
        let mut kept = self.kept();
        if let Some(c) = kept.as_ref().filter(|c| Arc::ptr_eq(&c.app, &app)) {
            return Ok(c.lastfm.clone());
        }
        let base = BaseUrl::parse(&app.url).map_err(|e| ProviderError::transient(e.to_string()))?;
        let lastfm = Arc::new(LastFm::new(&lastfm_endpoint(&base), &app.auth_url, app.account(), None)?);
        *kept = Some(Client { app, lastfm: lastfm.clone(), rests: None });
        Ok(lastfm)
    }

    async fn ask(&self, of: &Named) -> Result<Vec<(String, u32)>, SourceError> {
        let Some(app) = self.config.lastfm.get() else { return Ok(Vec::new()) };
        let client = self.client(app).map_err(failed)?;
        let mut last = self.last.lock().await;
        if let Some(t) = *last {
            tokio::time::sleep_until(t + self.interval).await;
        }
        let said = match of {
            Named::Artist { artist } => client.top_tags(artist, None).await,
            Named::Album { artist, title } => client.top_tags(artist, Some(Titled::Album(title))).await,
            Named::Song { artist, title } => client.top_tags(artist, Some(Titled::Track(title))).await,
        };
        *last = Some(Instant::now());
        drop(last);
        if let Err(e) = &said
            && e.class == RetryClass::Auth
            && let Some(c) = self.kept().as_mut().filter(|c| Arc::ptr_eq(&c.lastfm, &client))
        {
            c.rests = Some(UnixMs(now().0 + REST_MS));
        }
        said.map_err(failed)
    }
}

impl PeoplesWords for LastFmWords {
    fn source(&self) -> Source {
        Source::LastFm
    }

    fn standing(&self) -> Standing {
        let Some(app) = self.config.lastfm.get() else { return Standing::NoKey };
        let rests = |c: &Client| Arc::ptr_eq(&c.app, &app) && c.rests.is_some_and(|until| now() < until);
        if app.paused(now()) || self.kept().as_ref().is_some_and(rests) { Standing::Resting } else { Standing::Ready }
    }

    fn words<'a>(&'a self, of: &'a Named) -> WordsFuture<'a> {
        Box::pin(self.ask(of))
    }
}
