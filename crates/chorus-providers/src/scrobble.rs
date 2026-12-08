//! The outgoing scrobble port: what the outbox worker (chorus-services) calls to deliver
//! listens, now-playing and loves to a service. Implemented by
//! [`crate::listenbrainz::ListenBrainz`] and [`crate::lastfm::LastFm`]; design and failure modes
//! in docs/design/SINKS-IMPORTS.md.
//!
//! Every delivery result is a `chorus_domain::outbox::Outcome`, one per listen and in order, so
//! the worker feeds it straight into `Delivery::after`. A sink never decides to retry or give
//! up itself; it only classifies (`Transient | Permanent | Auth | RateLimited`).

use std::future::Future;

use chorus_domain::listen::ListenText;
use chorus_domain::outbox::{Outcome, Sink};
use chorus_domain::time::UnixMs;

use crate::http::ProviderError;

/// One listen to deliver: when it started and its text (as submitted, with its identifiers).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinkListen {
    pub at: UnixMs,
    pub text: ListenText,
}

/// A service listens are forwarded to.
pub trait ScrobbleSink: Send + Sync {
    /// Which service this is (the outbox's `sink` column).
    fn sink(&self) -> Sink;

    /// Deliver listens, splitting them into the service's batch sizes. Returns exactly one
    /// outcome per listen, in order. A failure of the whole request (network, credentials, rate
    /// limit) is that outcome for every listen it carried.
    fn submit(&self, listens: &[SinkListen]) -> impl Future<Output = Vec<Outcome>> + Send;

    /// Show the track as playing now. Best effort: the worker doesn't retry these (Last.fm's
    /// guidance: "Now Playing requests that fail should not be retried").
    fn now_playing(&self, text: &ListenText) -> impl Future<Output = Result<(), ProviderError>> + Send;

    /// Love (or un-love) a track.
    fn set_love(&self, text: &ListenText, loved: bool) -> impl Future<Output = Result<(), ProviderError>> + Send;
}

/// The same refusal for every listen of a failed request.
pub(crate) fn all_refused(n: usize, e: &ProviderError) -> Vec<Outcome> {
    vec![Outcome::Refused { class: e.class, reason: e.message.clone() }; n]
}

/// Seconds since the epoch, as both services want them.
pub(crate) fn unix_seconds(at: UnixMs) -> i64 {
    at.0.div_euclid(1000)
}
