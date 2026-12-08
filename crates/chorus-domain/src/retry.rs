//! Classifying failures of outside services.
//!
//! tuna's ListenBrainz sync cached a temporary network error as a permanent "no match", so a
//! track that failed once was never looked up again. In chorus every provider error carries a
//! [`RetryClass`] (provider error types implement [`Classify`]), and caches, the outbox and the
//! job queue decide what to do from it, so an unclassified error does not compile and a
//! transient one cannot be stored as a final answer.

use serde::{Deserialize, Serialize};

use crate::time::UnixMs;

/// What a failure means for retrying.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "class", rename_all = "snake_case")]
pub enum RetryClass {
    /// Network trouble, a 5xx, a timeout: retry with backoff. Never cached as a result.
    Transient,
    /// The request itself is wrong or the thing does not exist (a 404 on a lookup, a 400):
    /// retrying will not help. May be cached as a negative result.
    Permanent,
    /// Credentials missing, expired or refused: stop and tell the user; retrying spams.
    Auth,
    /// Told to slow down; do not try again before `until`.
    RateLimited { until: UnixMs },
}

impl RetryClass {
    /// Whether the outcome may be remembered as an answer (for example "no match").
    pub const fn cacheable(self) -> bool {
        matches!(self, Self::Permanent)
    }

    /// Whether an automatic retry makes sense.
    pub const fn retryable(self) -> bool {
        matches!(self, Self::Transient | Self::RateLimited { .. })
    }
}

/// Implemented by every provider error type.
pub trait Classify {
    fn retry_class(&self) -> RetryClass;
}

/// The default classification of an HTTP status, for providers that have nothing more specific.
/// 429 needs the `Retry-After` the caller parsed; without one, a minute is assumed.
pub fn classify_http(status: u16, now: UnixMs, retry_after_ms: Option<u64>) -> RetryClass {
    match status {
        401 | 403 => RetryClass::Auth,
        429 => {
            let wait = i64::try_from(retry_after_ms.unwrap_or(60_000)).unwrap_or(60_000);
            RetryClass::RateLimited { until: UnixMs(now.0.saturating_add(wait)) }
        }
        408 | 500..=599 => RetryClass::Transient,
        _ => RetryClass::Permanent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transient_errors_are_never_cacheable() {
        let now = UnixMs(1_000);
        assert!(!classify_http(503, now, None).cacheable());
        assert!(classify_http(503, now, None).retryable());
        assert!(classify_http(404, now, None).cacheable());
        assert_eq!(classify_http(401, now, None), RetryClass::Auth);
        assert_eq!(classify_http(429, now, Some(5_000)), RetryClass::RateLimited { until: UnixMs(6_000) });
    }
}
