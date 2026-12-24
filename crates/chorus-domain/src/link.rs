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
        /// Everybody else here who linked the same text by hand chose this recording.
        Shared = "shared",
        /// An audio fingerprint (AcoustID) matched a library recording.
        AcoustId = "acoustid",
        /// A provider's own id for the track (a YouTube Music or Bandcamp id) is on a library
        /// recording.
        Provider = "provider",
        /// The normalised artist, title (and release, if given) equal one library recording's.
        LibraryText = "library_text",
        /// A MusicBrainz lookup or search found the recording (scored by `matching`), and the
        /// library has it (by MBID, ISRC or MusicBrainz's own names). Fuzzy, so the weakest.
        MusicBrainz = "musicbrainz",
    }
}

crate::wire_enum! {
    /// What looking a text's song up at the stream providers gave (`listen_lookup.outcome`,
    /// `playlist_entry_lookup.outcome`).
    pub enum StreamLookup {
        /// Sure: the text is linked to it.
        Found = "found",
        /// Rows that may be it, none sure.
        Unsure = "unsure",
        /// Every provider answered, none has it.
        NoResult = "no_result",
        /// It names no title or no artist to look for (playlist entries only).
        NoName = "no_name",
        /// It broke off, or a provider gave no answer and the others don't have it; tried again soon.
        Failed = "failed",
    }
}

crate::wire_enum! {
    /// How far chorus is with finding the song a listened text names, as people are told it.
    pub enum TextState {
        /// It has its song.
        Linked = "linked",
        /// Not looked for at the stream providers yet (or the song it had is gone).
        Waiting = "waiting",
        /// Songs that may be it, none sure: the best guess plays, the listen doesn't count for it.
        Guessed = "guessed",
        /// Nobody asked has it.
        NotFound = "not_found",
        /// The last look-up broke off, or a provider didn't answer; tried again after a day.
        Failed = "failed",
        /// A person said it has no song here.
        Kept = "kept",
    }
}

impl TextState {
    /// The state of a text without a link, by what the stream providers last had for it.
    pub const fn unlinked(kept: bool, streams: Option<StreamLookup>) -> Self {
        match streams {
            _ if kept => Self::Kept,
            None | Some(StreamLookup::Found) => Self::Waiting,
            Some(StreamLookup::Unsure) => Self::Guessed,
            Some(StreamLookup::NoResult | StreamLookup::NoName) => Self::NotFound,
            Some(StreamLookup::Failed) => Self::Failed,
        }
    }
}

impl LinkMethod {
    /// The confidence a link found this way carries (for [`Self::MusicBrainz`], the ceiling: the
    /// link's own confidence is this times the match score).
    pub const fn confidence(self) -> f64 {
        match self {
            Self::Manual | Self::Library => 1.0,
            Self::Mbid => 0.99,
            Self::Isrc => 0.95,
            Self::Shared => 0.94,
            Self::AcoustId => 0.93,
            Self::Provider | Self::MusicBrainz => 0.9,
            Self::LibraryText => 0.8,
        }
    }

    /// Which method's answer wins, strongest highest. Not the confidence: an exact text match in
    /// our own library beats a fuzzy MusicBrainz score, however high.
    pub const fn rank(self) -> u8 {
        match self {
            Self::Manual => 8,
            Self::Library => 7,
            Self::Mbid => 6,
            Self::Isrc => 5,
            // A person looked, though not the one who heard it.
            Self::Shared => 4,
            // The same audio; it can still be another release's master of the song.
            Self::AcoustId => 3,
            // An exact id, but the provider's own: its track may map to another edition.
            Self::Provider => 2,
            Self::LibraryText => 1,
            Self::MusicBrainz => 0,
        }
    }

    /// Whether a person's "keep this unlinked" stops links found this way. Every guess respects
    /// it; a person's own link and a play of our own track (which *is* that track) don't.
    pub const fn respects_block(self) -> bool {
        match self {
            Self::Manual | Self::Library => false,
            Self::Mbid
            | Self::Isrc
            | Self::Shared
            | Self::AcoustId
            | Self::Provider
            | Self::LibraryText
            | Self::MusicBrainz => true,
        }
    }

    /// How the UI files the reason.
    pub const fn why_source(self) -> WhySource {
        match self {
            Self::Manual | Self::Shared => WhySource::User,
            Self::Library | Self::Mbid | Self::Isrc | Self::AcoustId | Self::Provider => WhySource::ExactId,
            Self::LibraryText | Self::MusicBrainz => WhySource::TagMatch,
        }
    }

    /// Whether a link found this way may replace an existing link found by `old`. The resolver
    /// only ever *improves* a link (an equal one keeps the first, so two library recordings with
    /// the same text don't flip the link back and forth), and never touches a person's choice;
    /// a person may always change it.
    pub fn may_replace(self, old: Self) -> bool {
        self == Self::Manual || (old != Self::Manual && self.rank() > old.rank())
    }

    /// SCROBBLES.md Q28 (owner: "upgrade text links when a later listen carries an MBID"):
    /// whether a new listen of a text already linked this way is worth resolving again, because
    /// it carries an id (`has_mbid`, `has_isrc`) whose link would replace this one. The resolver
    /// then finds the stronger link (or none, and the old one stays).
    pub fn upgradable_by(self, has_mbid: bool, has_isrc: bool) -> bool {
        (has_mbid && Self::Mbid.may_replace(self)) || (has_isrc && Self::Isrc.may_replace(self))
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

    /// A link with its own confidence (a scored match), never above the method's.
    pub fn scored(
        recording: RecordingId,
        method: LinkMethod,
        confidence: f64,
        why: impl Into<String>,
    ) -> Result<Self, WhyError> {
        let found = Match {
            target: recording,
            confidence: Confidence::new(confidence.min(method.confidence()))?,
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
        assert!(LinkMethod::LibraryText.may_replace(LinkMethod::MusicBrainz));
        assert!(!LinkMethod::MusicBrainz.may_replace(LinkMethod::LibraryText), "a fuzzy score never beats exact text");
        assert!(!LinkMethod::MusicBrainz.may_replace(LinkMethod::MusicBrainz));
        let ranks: Vec<_> = LinkMethod::ALL.iter().map(|m| m.rank()).collect();
        assert!(ranks.windows(2).all(|w| w[0] > w[1]), "declared strongest first");
        let m = Link::scored(Id::from_raw(1), LinkMethod::MusicBrainz, 0.97, "MusicBrainz").unwrap();
        assert!((m.found.confidence.get() - 0.9).abs() < f64::EPSILON, "capped at the method's ceiling");
        assert!(Link::new(Id::from_raw(1), LinkMethod::Isrc, " ").is_err());
        let l = Link::new(Id::from_raw(1), LinkMethod::Isrc, "ISRC GBAYE0601498").unwrap();
        assert!((l.found.confidence.get() - 0.95).abs() < f64::EPSILON);
    }

    #[test]
    fn a_text_link_is_upgraded_by_an_id_and_a_manual_one_never() {
        assert!(LinkMethod::LibraryText.upgradable_by(true, false));
        assert!(LinkMethod::MusicBrainz.upgradable_by(false, true));
        assert!(LinkMethod::Isrc.upgradable_by(true, false), "an MBID beats an ISRC");
        assert!(!LinkMethod::Isrc.upgradable_by(false, true), "nothing stronger to find");
        assert!(!LinkMethod::LibraryText.upgradable_by(false, false), "no id: nothing new to learn");
        assert!(!LinkMethod::Manual.upgradable_by(true, true), "a person's choice stays");
        assert!(!LinkMethod::Library.upgradable_by(true, true));
        assert!(LinkMethod::Shared.upgradable_by(true, false), "the id was sent with this very listen");
        assert!(
            LinkMethod::Shared.may_replace(LinkMethod::LibraryText)
                && !LinkMethod::Shared.may_replace(LinkMethod::Manual)
        );
    }
}
