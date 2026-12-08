//! chorus-lb: the scrobble hub's ingress for third-party scrobblers (docs/design/SCROBBLES.md).
//!
//! * [`listenbrainz`]: the ListenBrainz API under `/1/`: `submit-listens` (`single`,
//!   `playing_now`, `import`), `validate-token`, `user/{u}/playing-now`, `user/{u}/listens`.
//!   Pano Scrobbler, Web Scrobbler and multi-scrobbler point their "custom ListenBrainz" at chorus.
//! * [`audioscrobbler`]: the Last.fm 2.0 scrobble API under `/2.0/` (`auth.getMobileSession`,
//!   `track.scrobble`, `track.updateNowPlaying`) for clients that only speak Last.fm/GNU FM.
//!   Audioscrobbler 1.2 is not served (SCROBBLES.md says why).
//!
//! **Credentials:** a device API key of the user (`chorusd device add --kind scrobbler`), which
//! carries the `scrobble` scope. It is the ListenBrainz "user token", and the Last.fm password
//! and session key. Each app gets its own key, so it can be seen and revoked on its own.
//!
//! The adapter parses and validates the wire formats and calls `chorus_services::scrobble`;
//! it never writes to the store itself.

pub mod audioscrobbler;
pub mod listenbrainz;

use std::sync::Arc;

use axum::Router;
use chorus_domain::scope::Scope;
use chorus_domain::time::UnixMs;
use chorus_services::scrobble::Scrobbles;
use chorus_store::DeviceRow;
use tracing::warn;

/// What the adapter needs.
#[derive(Debug)]
pub struct LbState {
    pub scrobbles: Scrobbles,
}

/// Both APIs' routes.
pub fn router(state: Arc<LbState>) -> Router {
    listenbrainz::router().merge(audioscrobbler::router()).with_state(state)
}

/// Why a credential was not accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyRefusal {
    /// No such live key.
    Unknown,
    /// A live key without the `scrobble` scope (a capture-only key, say).
    NoScope,
    /// The lookup itself failed (logged).
    Internal,
}

/// The device behind a key, if it may scrobble.
pub(crate) async fn scrobbler(state: &LbState, key: &str) -> Result<DeviceRow, KeyRefusal> {
    match chorus_auth::device_for_api_key(state.scrobbles.store(), key).await {
        Ok(Some(d)) if d.allows(Scope::Scrobble) => Ok(d),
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
pub(crate) const MAX_FUTURE_MS: i64 = 24 * 3600 * 1000;
