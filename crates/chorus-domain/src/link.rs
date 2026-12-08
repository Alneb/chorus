//! Links from a listen's text ([`MessyKey`](crate::listen::MessyKey)) to a recording.
//!
//! A link is a [`Match<RecordingId>`](crate::why::Match): a target, a confidence and a reason,
//! plus the [`LinkMethod`] that found it. Links are per *key*, not per listen, so relinking a key
//! relinks every listen with that text at once (Alistral's MSID idea; docs/design/SCROBBLES.md
//! §Resolver).

use crate::id::RecordingId;
use crate::why::{Confidence, Match, Why, WhyError, WhySource};

crate::wire_enum! {
    /// How a link was found, strongest first. Stored with the link (`listen_link.method`).
    pub enum LinkMethod {
        /// A person chose it. Never overwritten by the resolver.
        Manual = "manual",
        /// The listen came from our own library (a Subsonic or chorus client played our track).
        Library = "library",
        /// The submitted recording MBID is in the library.
        Mbid = "mbid",
        /// The submitted ISRC is on exactly one recording in the library.
        Isrc = "isrc",
        /// The normalised artist, title (and release, if given) equal one library recording's.
        LibraryText = "library_text",
    }
}

impl LinkMethod {
    /// The confidence a link found this way carries.
    pub const fn confidence(self) -> f64 {
        match self {
            Self::Manual | Self::Library => 1.0,
            Self::Mbid => 0.99,
            Self::Isrc => 0.95,
            Self::LibraryText => 0.8,
        }
    }

    /// How the UI files the reason.
    pub const fn why_source(self) -> WhySource {
        match self {
            Self::Manual => WhySource::User,
            Self::Library | Self::Mbid | Self::Isrc => WhySource::ExactId,
            Self::LibraryText => WhySource::TagMatch,
        }
    }

    /// Whether a link found this way may replace an existing link found by `old`. The resolver
    /// only ever *improves* a link (an equal one keeps the first, so two library recordings with
    /// the same text don't flip the link back and forth), and never touches a person's choice;
    /// a person may always change it.
    pub fn may_replace(self, old: Self) -> bool {
        self == Self::Manual || (old != Self::Manual && self.confidence() > old.confidence())
    }
}

/// A resolved link.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub found: Match<RecordingId>,
    pub method: LinkMethod,
}

impl Link {
    /// A link found by `method`, explained by `why`.
    pub fn new(recording: RecordingId, method: LinkMethod, why: impl Into<String>) -> Result<Self, WhyError> {
        let found = Match {
            target: recording,
            confidence: Confidence::new(method.confidence())?,
            why: Why::new(method.why_source(), why)?,
        };
        Ok(Self { found, method })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::Id;

    #[test]
    fn manual_links_are_never_replaced_and_weaker_ones_never_win() {
        assert!(!LinkMethod::Mbid.may_replace(LinkMethod::Manual));
        assert!(LinkMethod::Mbid.may_replace(LinkMethod::LibraryText));
        assert!(!LinkMethod::LibraryText.may_replace(LinkMethod::Isrc));
        assert!(!LinkMethod::Library.may_replace(LinkMethod::Library));
        assert!(LinkMethod::Manual.may_replace(LinkMethod::Manual));
        assert!(Link::new(Id::from_raw(1), LinkMethod::Isrc, " ").is_err());
        let l = Link::new(Id::from_raw(1), LinkMethod::Isrc, "ISRC GBAYE0601498").unwrap();
        assert!((l.found.confidence.get() - 0.95).abs() < f64::EPSILON);
    }
}
