//! A provider's circuit breaker ([`super::guard`]): repeated failures open it, then one probe decides. The state
//! machine is pure (time is passed in).

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::guard::lock;

/// When a breaker opens and for how long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BreakerPolicy {
    pub failures: usize,
    pub window: Duration,
    pub open_for: Duration,
}

impl Default for BreakerPolicy {
    fn default() -> Self {
        Self { failures: 3, window: Duration::from_secs(60), open_for: Duration::from_secs(5 * 60) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BreakerState {
    Closed {
        recent: VecDeque<Instant>,
    },
    Open {
        until: Instant,
    },
    /// This probe is out; `None`: the next call probes.
    HalfOpen {
        probe: Option<ProbeId>,
    },
}

/// Which probe: a late ticket of an earlier half-open spell must not settle a newer one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProbeId(u64);

/// What the breaker says about a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admit {
    Go,
    /// The half-open probe: its outcome decides the breaker.
    Probe(ProbeId),
    Refuse {
        until: Instant,
    },
}

/// A call's outcome as the breaker sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Success,
    Failure,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Breaker {
    policy: BreakerPolicy,
    state: BreakerState,
    last_failure: Option<String>,
    /// Probes let out so far; names the next one.
    probes: u64,
}

impl Breaker {
    pub const fn new(policy: BreakerPolicy) -> Self {
        Self { policy, state: BreakerState::Closed { recent: VecDeque::new() }, last_failure: None, probes: 0 }
    }

    pub fn admit(&mut self, now: Instant) -> Admit {
        match &mut self.state {
            BreakerState::Closed { .. } => Admit::Go,
            BreakerState::Open { until } if now < *until => Admit::Refuse { until: *until },
            BreakerState::Open { .. } | BreakerState::HalfOpen { probe: None } => {
                self.probes += 1;
                let id = ProbeId(self.probes);
                self.state = BreakerState::HalfOpen { probe: Some(id) };
                Admit::Probe(id)
            }
            // A probe is out: everyone else waits for its answer.
            BreakerState::HalfOpen { probe: Some(_) } => Admit::Refuse { until: now + Duration::from_secs(1) },
        }
    }

    pub fn record(&mut self, now: Instant, outcome: Outcome, why: Option<&str>) {
        if let Some(w) = why {
            self.last_failure = Some(w.to_owned());
        }
        let policy = self.policy;
        self.state = match (std::mem::replace(&mut self.state, BreakerState::HalfOpen { probe: None }), outcome) {
            (BreakerState::Closed { mut recent }, Outcome::Failure) => {
                recent.push_back(now);
                while recent.front().is_some_and(|t| now.saturating_duration_since(*t) > policy.window) {
                    recent.pop_front();
                }
                if recent.len() >= policy.failures {
                    BreakerState::Open { until: now + policy.open_for }
                } else {
                    BreakerState::Closed { recent }
                }
            }
            (BreakerState::Closed { recent }, Outcome::Success) => BreakerState::Closed { recent },
            (BreakerState::HalfOpen { .. }, Outcome::Success) => BreakerState::Closed { recent: VecDeque::new() },
            (BreakerState::HalfOpen { .. }, Outcome::Failure) => BreakerState::Open { until: now + policy.open_for },
            // A late answer from before the breaker opened changes nothing.
            (open @ BreakerState::Open { .. }, _) => open,
        };
    }

    /// `Some(until)` while the breaker refuses calls.
    pub fn open_until(&self, now: Instant) -> Option<Instant> {
        match self.state {
            BreakerState::Open { until } if now < until => Some(until),
            _ => None,
        }
    }

    /// The probe `id` never left (the rate limit sent it back): the next call probes instead.
    /// Without this the breaker waited for it forever. A probe that isn't out any more is ignored.
    pub fn return_probe(&mut self, id: ProbeId) {
        if self.state == (BreakerState::HalfOpen { probe: Some(id) }) {
            self.state = BreakerState::HalfOpen { probe: None };
        }
    }

    /// The probe `id` was asked and its caller gave up waiting: the provider still doesn't answer,
    /// so the breaker opens again. Given back, a provider that hangs would let one call through
    /// after another, each waiting its whole deadline.
    pub fn lose_probe(&mut self, now: Instant, id: ProbeId) {
        if self.state == (BreakerState::HalfOpen { probe: Some(id) }) {
            self.record(now, Outcome::Failure, Some("no answer before its caller gave up"));
        }
    }

    pub fn last_failure(&self) -> Option<&str> {
        self.last_failure.as_deref()
    }
}

/// How far a half-open probe got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProbeStage {
    /// Waiting for a rate token: the provider wasn't asked.
    Waiting,
    Asked,
}

/// The half-open probe's ticket. Dropped before its outcome is booked, it settles the probe:
/// given back when the provider wasn't asked ([`Breaker::return_probe`]), a failure when it was
/// ([`Breaker::lose_probe`]).
pub(super) struct ProbeTicket<'a> {
    breaker: &'a Mutex<Breaker>,
    /// `None`: an ordinary call, or booked.
    probe: Option<(ProbeId, ProbeStage)>,
}

impl<'a> ProbeTicket<'a> {
    pub(super) fn new(breaker: &'a Mutex<Breaker>, admitted: Admit) -> Self {
        let probe = match admitted {
            Admit::Probe(id) => Some((id, ProbeStage::Waiting)),
            Admit::Go | Admit::Refuse { .. } => None,
        };
        Self { breaker, probe }
    }

    /// The provider is asked from here on.
    pub(super) fn asked(&mut self) {
        if let Some((_, stage)) = &mut self.probe {
            *stage = ProbeStage::Asked;
        }
    }

    /// The outcome is booked: nothing to give back.
    pub(super) fn booked(mut self) {
        self.probe = None;
    }
}

impl Drop for ProbeTicket<'_> {
    fn drop(&mut self) {
        match self.probe {
            None => {}
            Some((id, ProbeStage::Waiting)) => lock(self.breaker).return_probe(id),
            Some((id, ProbeStage::Asked)) => lock(self.breaker).lose_probe(Instant::now(), id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A breaker that opened, and a time when it lets a probe out.
    fn half_open() -> (Mutex<Breaker>, Instant) {
        let (t0, policy) = (Instant::now(), BreakerPolicy::default());
        let mut b = Breaker::new(policy);
        for _ in 0..policy.failures {
            b.record(t0, Outcome::Failure, Some("down"));
        }
        (Mutex::new(b), t0 + policy.open_for + Duration::from_secs(1))
    }

    /// A probe the rate limit sent back never asked the provider: the next call probes, instead of
    /// every call being refused for good.
    #[test]
    fn a_probe_that_never_left_lets_the_next_call_probe() {
        let (breaker, later) = half_open();
        let first = lock(&breaker).admit(later);
        assert!(matches!(first, Admit::Probe(_)));
        assert!(matches!(lock(&breaker).admit(later), Admit::Refuse { .. }), "one probe at a time");
        drop(ProbeTicket::new(&breaker, first));
        assert!(matches!(lock(&breaker).admit(later), Admit::Probe(_)));
    }

    /// Review of 2026-12-15, R2: a provider that hangs has each probe dropped by its caller's own
    /// deadline. Given back, the breaker stayed half-open for good, one hung call after another.
    #[test]
    fn a_probe_dropped_while_the_provider_hangs_opens_the_breaker_again() {
        let (breaker, later) = half_open();
        let mut ticket = ProbeTicket::new(&breaker, lock(&breaker).admit(later));
        ticket.asked();
        drop(ticket);
        assert!(lock(&breaker).open_until(Instant::now()).is_some());
    }

    /// Review of 2026-12-15, R2: a probe left over from an earlier half-open spell settles
    /// nothing: the newer one stays the only one out.
    #[test]
    fn a_stale_ticket_does_not_release_a_newer_probe() {
        let (breaker, later) = half_open();
        let mut stale = ProbeTicket::new(&breaker, lock(&breaker).admit(later));
        stale.asked();
        // A late failure of an ordinary call opens it again; then a new probe goes out.
        lock(&breaker).record(later, Outcome::Failure, Some("late"));
        let much_later = later + BreakerPolicy::default().open_for + Duration::from_secs(1);
        assert!(matches!(lock(&breaker).admit(much_later), Admit::Probe(_)));
        drop(stale);
        assert!(matches!(lock(&breaker).admit(much_later), Admit::Refuse { .. }), "the new probe is still out");
        assert_eq!(lock(&breaker).open_until(much_later), None, "and the breaker did not open");
    }

    #[test]
    fn three_failures_in_a_minute_open_the_breaker_then_one_probe_decides() {
        let t0 = Instant::now();
        let s = Duration::from_secs;
        let mut b = Breaker::new(BreakerPolicy::default());
        for i in 0..2 {
            assert_eq!(b.admit(t0 + s(i)), Admit::Go);
            b.record(t0 + s(i), Outcome::Failure, Some("down"));
        }
        // A failure that has left the window doesn't count.
        b.record(t0 + s(70), Outcome::Failure, Some("down"));
        assert_eq!(b.admit(t0 + s(70)), Admit::Go);
        b.record(t0 + s(71), Outcome::Failure, Some("down"));
        b.record(t0 + s(72), Outcome::Failure, Some("down"));
        assert_eq!(b.admit(t0 + s(73)), Admit::Refuse { until: t0 + s(72) + s(300) });
        assert_eq!(b.last_failure(), Some("down"));
        // After five minutes: one probe; others wait for it.
        assert!(matches!(b.admit(t0 + s(373)), Admit::Probe(_)));
        assert!(matches!(b.admit(t0 + s(373)), Admit::Refuse { .. }));
        b.record(t0 + s(374), Outcome::Failure, None);
        assert!(b.open_until(t0 + s(375)).is_some(), "a failed probe opens it again");
        assert!(matches!(b.admit(t0 + s(700)), Admit::Probe(_)));
        b.record(t0 + s(701), Outcome::Success, None);
        assert_eq!(b.admit(t0 + s(702)), Admit::Go);
    }
}
