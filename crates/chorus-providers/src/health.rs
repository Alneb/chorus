//! How each outside service has answered since chorus started (the Server page's Sources tab,
//! docs/design/SERVER-PAGE.md). One process-wide record, keyed by the service name every provider
//! already passes to [`crate::http`]: an answer read there counts as a success or a failure, a
//! transport error as a failure. In memory only: a restart starts it again (nothing to migrate, and
//! the log keeps the history).
//!
//! Beside it each answer is counted by the hour ([`tally`]), for the page that says which services work: those counts
//! are taken away and stored every few minutes ([`take_hours`]).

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

/// One hour of one service, counted since [`take_hours`] last ran.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hour {
    pub ok: u32,
    pub failed: u32,
    pub last_ok: Option<UnixMs>,
    /// The last failure and what was said.
    pub failure: Option<(UnixMs, String)>,
}

/// By the hour since 1970 and the service.
pub type Hours = BTreeMap<(i64, String), Hour>;

static HOURS: Mutex<Hours> = Mutex::new(BTreeMap::new());

/// Count one answer of `service`, or its `trouble`. What isn't asked through [`crate::http`] calls it itself.
pub fn tally(service: &str, trouble: Option<&str>) {
    let now = crate::http::now();
    let mut hours = HOURS.lock().unwrap_or_else(PoisonError::into_inner);
    let h = hours.entry((now.0.div_euclid(3_600_000), service.to_owned())).or_default();
    match trouble {
        None => {
            h.ok = h.ok.saturating_add(1);
            h.last_ok = Some(now);
        }
        Some(why) => {
            h.failed = h.failed.saturating_add(1);
            h.failure = Some((now, crate::http::clip(why)));
        }
    }
}

/// What was counted since the last call.
pub fn take_hours() -> Hours {
    std::mem::take(&mut *HOURS.lock().unwrap_or_else(PoisonError::into_inner))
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
    tally(service, None);
    let now = crate::http::now();
    with(|r| {
        let h = r.entry(service.to_owned()).or_default();
        h.last_ok = Some(now);
        h.ok_count += 1;
        h.waiting_until = h.waiting_until.filter(|w| *w > now);
    });
}

/// A wait this short is waited out and the question asked again: the hours count only how that ends.
const SHORT_WAIT_MS: i64 = 60_000;

/// `service` failed with `message`; `class` says whether it asked to wait.
pub fn failed(service: &str, class: RetryClass, message: &str) {
    let now = crate::http::now();
    if !matches!(class, RetryClass::RateLimited { until } if until.0 - now.0 <= SHORT_WAIT_MS) {
        tally(service, Some(message));
    }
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
    fn a_short_wait_is_no_failure_of_the_hour_and_a_long_one_is() {
        let name = "health-test-waits";
        let until = |ms| RetryClass::RateLimited { until: UnixMs(crate::http::now().0 + ms) };
        failed(name, until(2_000), "asked to wait");
        let counted = || -> u32 {
            let hours = HOURS.lock().unwrap();
            hours.iter().filter(|((_, s), _)| s == name).map(|(_, h)| h.failed).sum()
        };
        assert_eq!(counted(), 0);
        failed(name, until(600_000), "asked to wait");
        assert_eq!(counted(), 1);
        assert_eq!(snapshot()[name].failed_count, 2, "the record since the start has both");
    }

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
