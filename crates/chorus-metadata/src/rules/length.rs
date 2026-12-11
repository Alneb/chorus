//! The one table of length rules (METADATA.md §6.3): each purpose names a profile, and no other
//! code compares lengths. Constants are today's, unchanged: `Merge` from `identity` (owner,
//! session 006), `Listen` from `matching`, `Own` and `Stream` from the owner's tolerances
//! (sessions 015/016; discovery's `stream_match` profiles).

use chorus_domain::identity::{REVIEW_LENGTH_MS, SAME_LENGTH_MS};
use chorus_domain::matching::{LENGTH_GRACE_MS, LENGTH_VETO_MS};

use crate::normal::Length;

chorus_domain::wire_enum! {
    /// A set of length tolerances.
    pub enum LengthProfile {
        /// Two owned recordings: within 2 s one, within 5 s a question.
        Merge = "merge",
        /// Linking an owned thing to an outside source, or owning a stream: max(3 s, 1 %).
        Own = "own",
        /// Playing a stream: max(6 s, 2.5 %).
        Stream = "stream",
        /// A listen's text: 3 s grace, 30 s veto.
        Listen = "listen",
    }
}

chorus_domain::wire_enum! {
    /// Where a length difference falls in a profile.
    pub enum LengthFit {
        /// Inside the tolerance: the same length.
        Same = "same",
        /// Outside the tolerance but not far: a question (`Merge`) or a penalty (`Listen`).
        Close = "close",
        /// Another version.
        Far = "far",
    }
}

/// `Own`: max(3 s, 1 %).
const OWN_FLOOR_MS: u64 = 3_000;
const OWN_PER_MILLE: u64 = 10;
/// `Stream`: max(6 s, 2.5 %).
const STREAM_FLOOR_MS: u64 = 6_000;
const STREAM_PER_MILLE: u64 = 25;

impl LengthProfile {
    /// The largest difference that still counts as the same length, for a reference length.
    pub const fn tolerance_ms(self, reference_ms: u64) -> u64 {
        match self {
            Self::Merge => SAME_LENGTH_MS,
            Self::Own => max(OWN_FLOOR_MS, reference_ms * OWN_PER_MILLE / 1_000),
            Self::Stream => max(STREAM_FLOOR_MS, reference_ms * STREAM_PER_MILLE / 1_000),
            Self::Listen => LENGTH_GRACE_MS,
        }
    }

    /// The largest difference that is still `Close`. `Own` and `Stream` have no band: their
    /// scorers grade inside the tolerance (discovery's `stream_match` until C-day).
    const fn close_ms(self, reference_ms: u64) -> u64 {
        match self {
            Self::Merge => REVIEW_LENGTH_MS,
            Self::Listen => LENGTH_VETO_MS,
            Self::Own | Self::Stream => self.tolerance_ms(reference_ms),
        }
    }

    /// Where two lengths fall (the longer is the reference for percentages; rounding is
    /// forgiven by [`Length::delta_ms`]).
    pub const fn fit(self, a: Length, b: Length) -> LengthFit {
        let reference = max(a.ms, b.ms);
        let delta = a.delta_ms(b);
        if delta <= self.tolerance_ms(reference) {
            LengthFit::Same
        } else if delta <= self.close_ms(reference) {
            LengthFit::Close
        } else {
            LengthFit::Far
        }
    }
}

const fn max(a: u64, b: u64) -> u64 {
    if a > b { a } else { b }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fit(p: LengthProfile, a: u64, b: u64) -> LengthFit {
        p.fit(Length::millis(a), Length::millis(b))
    }

    #[test]
    fn the_owners_tolerances() {
        use LengthFit::{Close, Far, Same};
        // Merge: 2 s / 5 s (session 006); Red 388 s vs 375 s are different mixes.
        assert_eq!(fit(LengthProfile::Merge, 200_000, 202_000), Same);
        assert_eq!(fit(LengthProfile::Merge, 200_000, 204_000), Close);
        assert_eq!(fit(LengthProfile::Merge, 388_000, 375_000), Far);
        // Own: max(3 s, 1 %): a 10-minute track may differ by 6 s.
        assert_eq!(fit(LengthProfile::Own, 200_000, 203_000), Same);
        assert_eq!(fit(LengthProfile::Own, 600_000, 606_000), Same);
        assert_eq!(fit(LengthProfile::Own, 200_000, 204_000), Far);
        // Stream: max(6 s, 2.5 %).
        assert_eq!(fit(LengthProfile::Stream, 200_000, 206_000), Same);
        assert_eq!(fit(LengthProfile::Stream, 400_000, 410_000), Same);
        assert_eq!(fit(LengthProfile::Stream, 200_000, 207_000), Far);
        // Listen: 3 s grace, 30 s veto.
        assert_eq!(fit(LengthProfile::Listen, 200_000, 220_000), Close);
        assert_eq!(fit(LengthProfile::Listen, 200_000, 231_000), Far);
    }
}
