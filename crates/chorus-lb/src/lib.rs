//! chorus-lb: the scrobble hub's ingress for third-party scrobblers (docs/design/SCROBBLES.md).
//!
//! * [`listenbrainz`]: the ListenBrainz API under `/1/`: `submit-listens` (`single`,
//!   `playing_now`, `import`), `validate-token`, `user/{u}/playing-now`, `user/{u}/listens`.
//!   Pano Scrobbler, Web Scrobbler and multi-scrobbler point their "custom ListenBrainz" at chorus.
//! * `feedback`: loves and hates.
//! * `playlists`: the caller's playlists, as JSPF and XSPF.
//! * `others`: fresh releases, connected services and the like.
//! * `nothing`: what ListenBrainz has and chorus doesn't: its empty answers, or a clear 501.
//! * `metadata`: what the library knows of MusicBrainz's ids and of names.
//! * `charts`, `times`, `activity`: ListenBrainz's statistics of one's own listens, `stats/user/{u}/…`.
//! * [`audioscrobbler`]: the Last.fm 2.0 scrobble API under `/2.0/` (`auth.getMobileSession`,
//!   `track.scrobble`, `track.updateNowPlaying`) for clients that only speak Last.fm/GNU FM.
//!   Audioscrobbler 1.2 is not served (SCROBBLES.md says why).
//!
//! **Credentials:** a device API key of the user (`chorusd device add --kind scrobbler`), which
//! carries the `scrobble` scope. It is the ListenBrainz "user token", and the Last.fm password
//! and session key. Each app gets its own key, so it can be seen and revoked on its own.
//!
//! The adapter parses and validates the wire formats and calls `chorus_services::scrobble`, or
//! the services handle (`LbState::svc`) for reads; it never touches the store itself.

mod activity;
pub mod audioscrobbler;
mod charts;
mod feedback;
pub mod listenbrainz;
mod metadata;
mod nothing;
mod others;
mod playlists;
mod times;

use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use chorus_domain::scope::Scope;
use chorus_domain::time::UnixMs;
use chorus_services::Services;
use chorus_services::model::DeviceRow;
use chorus_services::scrobble::Scrobbles;
use tracing::warn;

/// What the adapter needs.
#[derive(Debug)]
pub struct LbState {
    pub scrobbles: Scrobbles,
}

impl LbState {
    /// The services, for the reads `Scrobbles` doesn't cover (keys, listens, likes): the
    /// adapter never touches the store (`tests/layers.rs`).
    pub(crate) const fn svc(&self) -> Services<'_> {
        self.scrobbles.services()
    }
}

/// Both APIs' routes.
pub fn router(state: Arc<LbState>) -> Router {
    listenbrainz::router()
        .merge(charts::router())
        .merge(times::router())
        .merge(activity::router())
        .merge(feedback::router())
        .merge(metadata::router())
        .merge(playlists::router())
        .merge(others::router())
        .merge(nothing::router())
        .merge(audioscrobbler::router())
        .layer(middleware::from_fn_with_state(state.clone(), seen_by_its_user))
        .with_state(state)
}

/// A key's questions are answered as its user sees the server [G-041]: from their own library. The Last.fm API
/// names its key elsewhere, and answers nothing of the library.
async fn seen_by_its_user(State(state): State<Arc<LbState>>, req: Request, next: Next) -> Response {
    let Some(key) = listenbrainz::header_token(req.headers()).map(str::to_owned) else { return next.run(req).await };
    let answer = match state.svc().accounts().device_for_api_key(&key).await {
        Ok(Some(d)) => state.svc().as_seen_by(d.user.id, next.run(req)).await,
        // Refused by whoever answers.
        Ok(None) => return next.run(req).await,
        Err(e) => Err(e),
    };
    answer.unwrap_or_else(|e| {
        warn!(error = %e, "whose library a scrobbler asks of couldn't be read");
        listenbrainz::LbError::internal().into_response()
    })
}

/// Why a credential was not accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyRefusal {
    /// No such live key.
    Unknown,
    /// A live key without the scope asked for (a capture-only key, say).
    NoScope,
    /// The lookup itself failed (logged).
    Internal,
}

/// The device behind a key, if it may scrobble.
pub(crate) async fn scrobbler(state: &LbState, key: &str) -> Result<DeviceRow, KeyRefusal> {
    device(state, key, Scope::Scrobble).await
}

/// The device behind a key, if the key has `scope`.
pub(crate) async fn device(state: &LbState, key: &str, scope: Scope) -> Result<DeviceRow, KeyRefusal> {
    match state.svc().accounts().device_for_api_key(key).await {
        Ok(Some(d)) if d.carries(scope) => Ok(d),
        Ok(Some(_)) => Err(KeyRefusal::NoScope),
        Ok(None) => Err(KeyRefusal::Unknown),
        Err(e) => {
            warn!(error = %e, "scrobbler key lookup failed");
            Err(KeyRefusal::Internal)
        }
    }
}

/// Seconds since the epoch (both APIs' timestamps) → chorus's milliseconds.
pub(crate) fn from_secs(s: i64) -> UnixMs {
    UnixMs(s.saturating_mul(1000))
}

/// chorus's milliseconds → whole seconds.
pub(crate) const fn to_secs(t: UnixMs) -> i64 {
    t.0.div_euclid(1000)
}

/// Listens dated more than this far in the future are refused (a wrong clock, not a listen).
pub(crate) use chorus_domain::listen::MAX_FUTURE_MS;
