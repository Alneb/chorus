//! The one normaliser (METADATA.md §6.1): every name form the rules need.
//!
//! **A facade until C-day** (§12, owner session 016: "facade first, move last"): the rules still
//! live in `chorus-domain` (`key.rs`, `title.rs`, `split.rs`, `release.rs`, `matching.rs`,
//! `listen.rs`), which other branches edit; they move here in one commit after the merges
//! (G-306), and callers that import from here then change nothing. New code imports the forms
//! from this module only.
//!
//! | Form | Rule (today's home) |
//! |---|---|
//! | [`NameKey`] (artist / text) | identity key: NFKC, case fold, accents kept, "the" dropped for artists (`key.rs`) |
//! | [`text_key`] | the text form of [`NameKey`] as a string (`listen::normalise`) |
//! | [`fold`] | similarity: [`text_key`] with accents dropped (`matching::fold`) |
//! | [`sort_key`] | list order (`key.rs`) |
//! | [`Title`] | core + decorations + [`RecordingVersion`] (`title.rs`) |
//! | [`split_credit`], [`from_values`] | the credit splitter with credit rules (`split.rs`) |
//! | [`PartialDate`], release vocabularies | `release.rs` |
//! | [`Length`] | milliseconds, with the source's precision |

use serde::{Deserialize, Serialize};

pub use chorus_domain::key::{KeyKind, NameKey, sort_key};
pub use chorus_domain::listen::normalise as text_key;
pub use chorus_domain::matching::fold;
pub use chorus_domain::release::{
    MediumFormat, PartialDate, PrimaryType, ReleaseStatus, SecondaryType, disc_folder, parse_medium_format,
    parse_release_types,
};
pub use chorus_domain::split::{NamePart, SplitCredit, every_name, from_values, split_credit};
pub use chorus_domain::title::{Decoration, RecordingVersion, Title, album_core, mentions_remaster, spellings};

chorus_domain::wire_enum! {
    /// How precisely a source states a length: some round to whole seconds (ListenBrainz
    /// listens, many stream rows), so a 400 ms difference from them says nothing.
    pub enum Precision {
        Millis = "ms",
        Seconds = "s",
    }
}

/// A length as a source states it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Length {
    pub ms: u64,
    pub precision: Precision,
}

impl Length {
    pub const fn millis(ms: u64) -> Self {
        Self { ms, precision: Precision::Millis }
    }

    pub const fn seconds(s: u64) -> Self {
        Self { ms: s * 1_000, precision: Precision::Seconds }
    }

    /// How far apart two lengths are, less the rounding either side may carry (half a second for
    /// a whole-second source), so a rounded length is never held against a match.
    pub const fn delta_ms(self, other: Self) -> u64 {
        let raw = self.ms.abs_diff(other.ms);
        let slack = self.precision.slack_ms() + other.precision.slack_ms();
        raw.saturating_sub(slack)
    }
}

impl Precision {
    /// The most a stated length may be off by rounding alone.
    const fn slack_ms(self) -> u64 {
        match self {
            Self::Millis => 0,
            Self::Seconds => 500,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_lengths_are_not_held_against_a_match() {
        assert_eq!(Length::millis(200_000).delta_ms(Length::millis(201_500)), 1_500);
        assert_eq!(Length::seconds(200).delta_ms(Length::millis(200_400)), 0);
        assert_eq!(Length::seconds(200).delta_ms(Length::seconds(203)), 2_000);
    }

    /// The facade is the same rules, not a copy: the forms agree with `chorus-domain`.
    #[test]
    fn the_facade_forms_agree_with_the_domain_rules() {
        assert_eq!(text_key("The Beatles"), NameKey::text("The Beatles").into_string());
        assert_eq!(NameKey::artist("The Beatles").as_str(), "beatles");
        assert_eq!(fold("Sigur Rós"), "sigur ros");
        assert_eq!(Title::parse("Cloudbusting - 2018 Remaster").core(), "Cloudbusting");
    }
}
