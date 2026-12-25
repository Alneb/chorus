//! What a person started last is what plays. A song still being looked for, or a radio still being made, gives way
//! when something else was started meanwhile.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::app::Chorus;

/// Counts what is started.
#[derive(Clone, Default)]
pub struct Starts(Arc<AtomicU64>);

/// One of them.
pub struct Start {
    of: Starts,
    nth: u64,
}

impl Starts {
    /// Something is started now.
    pub fn begin(&self) -> Start {
        Start { of: self.clone(), nth: self.0.fetch_add(1, Ordering::Relaxed) + 1 }
    }

    fn is_last(&self, nth: u64) -> bool {
        self.0.load(Ordering::Relaxed) == nth
    }
}

impl Start {
    /// Nothing else was started since.
    pub fn is_last(&self) -> bool {
        self.of.is_last(self.nth)
    }
}

#[uniffi::export]
impl Chorus {
    /// The app looks for what to play now; [`Self::still_wanted`] takes the number.
    pub fn looks_for(&self) -> u64 {
        self.live().map_or(0, |l| l.starts.begin().nth)
    }

    /// Whether nothing else was started since.
    pub fn still_wanted(&self, start: u64) -> bool {
        self.live().is_some_and(|l| l.starts.is_last(start))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_start_gives_way_to_a_newer_one() {
        let starts = Starts::default();
        let radio = starts.begin();
        assert!(radio.is_last());
        let album = starts.begin();
        assert!(!radio.is_last());
        assert!(album.is_last());
    }
}
