//! Time for the player and the fake backend: a monotonic clock (positions, intervals) and a wall
//! clock (play-event `at`). Injected, so tests drive time by hand instead of sleeping.

use std::fmt::Debug;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chorus_domain::time::UnixMs;

pub trait Clock: Send + Sync + Debug {
    /// Time since an arbitrary fixed origin; never goes backwards.
    fn monotonic(&self) -> Duration;
    /// The wall clock (it may jump: NTP, time zones on phones).
    fn wall(&self) -> UnixMs;
}

/// The real clocks.
#[derive(Debug)]
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    pub fn new() -> Self {
        Self { origin: Instant::now() }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn monotonic(&self) -> Duration {
        self.origin.elapsed()
    }

    fn wall(&self) -> UnixMs {
        let ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
        UnixMs(i64::try_from(ms).unwrap_or(i64::MAX))
    }
}

/// A clock that moves only when told to ([`ManualClock::advance`]); its wall time is a fixed
/// start plus the monotonic time.
#[derive(Debug, Clone)]
pub struct ManualClock {
    elapsed: Arc<Mutex<Duration>>,
    wall0: UnixMs,
}

impl ManualClock {
    pub fn new(wall0: UnixMs) -> Self {
        Self { elapsed: Arc::new(Mutex::new(Duration::ZERO)), wall0 }
    }

    pub fn advance(&self, by: Duration) {
        *self.elapsed.lock().unwrap_or_else(PoisonError::into_inner) += by;
    }
}

impl Clock for ManualClock {
    fn monotonic(&self) -> Duration {
        *self.elapsed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wall(&self) -> UnixMs {
        UnixMs(self.wall0.0.saturating_add(i64::try_from(self.monotonic().as_millis()).unwrap_or(i64::MAX)))
    }
}
