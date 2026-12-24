//! How each outside service has answered since chorus started (the Server page's Sources tab,
//! docs/design/SERVER-PAGE.md). One process-wide record, keyed by the service name every provider
//! already passes to [`crate::http`]: an answer read there counts as a success or a failure, a
//! transport error as a failure. In memory only: a restart starts it again (nothing to migrate, and
//! the log keeps the history).

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use chorus_domain::retry::RetryClass;
use chorus_domain::time::UnixMs;

/// One service's record.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Health {
    pub last_ok: Option<UnixMs>,
    pub last_failure: Option<UnixMs>,
    /// The last failure's message (already without URLs or keys: [`crate::http::ProviderError`]).
    pub failure: Option<String>,
    pub ok_count: u64,
    pub failed_count: u64,
    /// The service asked chorus to wait until then.
    pub waiting_until: Option<UnixMs>,
}

impl Health {
    /// The last call failed (a later success clears it).
    pub fn failing(&self) -> bool {
        match (self.last_failure, self.last_ok) {
            (Some(f), Some(ok)) => f > ok,
            (Some(_), None) => true,
            (None, _) => false,
        }
    }
}

static RECORD: Mutex<BTreeMap<String, Health>> = Mutex::new(BTreeMap::new());

fn with<R>(f: impl FnOnce(&mut BTreeMap<String, Health>) -> R) -> R {
    f(&mut RECORD.lock().unwrap_or_else(PoisonError::into_inner))
}

/// `service` may be asked: it is listed before it was.
pub fn known(service: &str) {
    with(|r| {
        r.entry(service.to_owned()).or_default();
    });
}

/// `service` answered.
pub fn ok(service: &str) {
    let now = crate::http::now();
    with(|r| {
        let h = r.entry(service.to_owned()).or_default();
        h.last_ok = Some(now);
        h.ok_count += 1;
        h.waiting_until = h.waiting_until.filter(|w| *w > now);
    });
}

/// `service` failed with `message`; `class` says whether it asked to wait.
pub fn failed(service: &str, class: RetryClass, message: &str) {
    let now = crate::http::now();
    with(|r| {
        let h = r.entry(service.to_owned()).or_default();
        h.last_failure = Some(now);
        h.failure = Some(crate::http::clip(message));
        h.failed_count += 1;
        if let RetryClass::RateLimited { until } = class {
            h.waiting_until = Some(until);
        }
    });
}

/// Every service heard from, by name.
pub fn snapshot() -> BTreeMap<String, Health> {
    with(|r| r.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_success_after_a_failure_clears_failing() {
        let name = "health-test-service";
        failed(name, RetryClass::Transient, "connection refused");
        assert!(snapshot()[name].failing());
        ok(name);
        let h = &snapshot()[name];
        assert!(!h.failing());
        assert_eq!((h.ok_count, h.failed_count), (1, 1));
        assert_eq!(h.failure.as_deref(), Some("connection refused"), "the last failure stays readable");
    }
}
