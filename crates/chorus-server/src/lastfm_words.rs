//! The words Last.fm's listeners tag music with (docs/design/GENRES.md) [G-330], and whom they play beside an artist
//! (docs/design/DISCOVERY.md, "Related artists") [G-181], read with the server's API account when
//! there is one. An account entered in Settings is used at once, and nobody's own Last.fm account is involved.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use chorus_domain::outbox::BaseUrl;
use chorus_domain::retry::RetryClass;
use chorus_domain::time::UnixMs;
use chorus_metadata::lookup::SourceError;
use chorus_metadata::model::Source;
use chorus_metadata::neighbours::Liked;
use chorus_metadata::words::{LikedFuture, Named, PeoplesWords, Standing, WordsFuture};
use chorus_providers::http::ProviderError;
use chorus_providers::lastfm::{LastFm, SimilarArtist, Titled, Whom};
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

/// The right to ask, and when the last question was answered.
type Turn<'a> = tokio::sync::MutexGuard<'a, Option<Instant>>;

fn failed(e: ProviderError) -> SourceError {
    SourceError { origin: Source::LastFm, class: e.class, message: e.message }
}

fn liked(a: SimilarArtist) -> Liked {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "from 0 to 1000")]
    let near = (a.near * 1000.0).ceil() as u32;
    Liked { mbid: a.mbid, name: a.name, near }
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
        let turn = self.turn().await;
        let said = match of {
            Named::Artist { artist } => client.top_tags(artist, None).await,
            Named::Album { artist, title } => client.top_tags(artist, Some(Titled::Album(title))).await,
            Named::Song { artist, title } => client.top_tags(artist, Some(Titled::Track(title))).await,
        };
        self.heard(&client, turn, said)
    }

    async fn similar(&self, mbid: &str, name: Option<&str>) -> Result<Vec<Liked>, SourceError> {
        for whom in std::iter::once(Whom::Id(mbid)).chain(name.map(Whom::Name)) {
            // A key that went meanwhile: nothing was learned of this artist.
            let app = self.config.lastfm.get().ok_or_else(|| failed(ProviderError::auth("no API key".to_owned())))?;
            let client = self.client(app).map_err(failed)?;
            let turn = self.turn().await;
            let said = client.similar(whom).await;
            let found = self.heard(&client, turn, said)?;
            if !found.is_empty() {
                return Ok(found.into_iter().map(liked).collect());
            }
        }
        Ok(Vec::new())
    }

    /// Wait for the next question's time. Nobody else asks until the turn is given back.
    async fn turn(&self) -> Turn<'_> {
        let last = self.last.lock().await;
        if let Some(t) = *last {
            tokio::time::sleep_until(t + self.interval).await;
        }
        last
    }

    /// The answer, and the end of the turn. A refusal of the API account is remembered.
    fn heard<T>(
        &self,
        client: &Arc<LastFm>,
        mut turn: Turn<'_>,
        said: Result<T, ProviderError>,
    ) -> Result<T, SourceError> {
        *turn = Some(Instant::now());
        drop(turn);
        if let Err(e) = &said
            && e.class == RetryClass::Auth
            && let Some(c) = self.kept().as_mut().filter(|c| Arc::ptr_eq(&c.lastfm, client))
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

    fn liked<'a>(&'a self, mbid: &'a str, name: Option<&'a str>) -> LikedFuture<'a> {
        Box::pin(self.similar(mbid, name))
    }
}
