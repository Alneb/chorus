//! Ratings and exclusions: a user's own marks on a song, an album or an artist
//! (REFACTOR-base-schema.md §9).
//!
//! * A rating is 1 to 5 [`Stars`]; "no rating" is the absence of a row, never a zero (Subsonic's
//!   `setRating?rating=0` removes it).
//! * An exclusion keeps a target out of one [`ExclusionScope`] (shuffle and radio today).
//! * Both attach to a [`Target`]: a recording, a release group (an album is a group, not one
//!   edition) or an artist. Merges move them with their target.

use serde::{Deserialize, Serialize};

use crate::id::{ArtistId, RecordingId, ReleaseGroupId};

/// A rating, 1 to 5. Zero is not a rating: it is "none", so it can't be stored by mistake.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct Stars(u8);

impl Stars {
    pub const MAX: u8 = 5;

    /// `None` outside 1..=5.
    pub const fn new(n: u8) -> Option<Self> {
        if n >= 1 && n <= Self::MAX { Some(Self(n)) } else { None }
    }

    /// Subsonic's `setRating` value: 0 clears, 1–5 set, anything else is refused (`Err`).
    pub const fn from_subsonic(n: u8) -> Result<Option<Self>, u8> {
        match n {
            0 => Ok(None),
            n => match Self::new(n) {
                Some(s) => Ok(Some(s)),
                None => Err(n),
            },
        }
    }

    pub const fn get(self) -> u8 {
        self.0
    }

    /// The love/hate a song has after it is rated: **the rating wins** (owner, 2026-12-11,
    /// reversing SCROBBLES.md question 16's "independent" default): 5★ = love, 1★ = hate, and
    /// 2–4★ clear love and hate (`None`). Subsonic apps have stars where chorus has love and
    /// hate, and love is what reaches ListenBrainz and Last.fm. Clearing the rating itself (no
    /// stars) is not a `Stars` and leaves the feeling alone (the caller's `Option<Stars>`).
    pub const fn feeling_after_rating(self) -> Option<crate::like::Feeling> {
        match self.0 {
            Self::MAX => Some(crate::like::Feeling::Love),
            1 => Some(crate::like::Feeling::Hate),
            _ => None,
        }
    }
}

impl<'de> Deserialize<'de> for Stars {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let n = u8::deserialize(d)?;
        Self::new(n).ok_or_else(|| serde::de::Error::custom(format!("a rating is 1 to 5 stars, not {n}")))
    }
}

/// What a user can rate or exclude.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum Target {
    Recording(RecordingId),
    ReleaseGroup(ReleaseGroupId),
    Artist(ArtistId),
}

crate::wire_enum! {
    /// Where an exclusion applies (`exclusion.scope`; the schema's CHECK lists the same names).
    pub enum ExclusionScope {
        /// Never picked by shuffle or radio; still playable on purpose.
        ShuffleRadio = "shuffle_radio",
        /// Never recommended from outside the library (M8, M9).
        Recommendations = "recommendations",
        /// Never shown in the release radar (M10).
        ReleaseRadar = "release_radar",
    }
}

crate::wire_enum! {
    /// What a native-API path names for a rating or an exclusion (`/api/ratings/{kind}/{id}`).
    /// A release stands for its group: an album's marks are on the group, so every edition
    /// shows them.
    pub enum TargetKind {
        Recording = "recording",
        ReleaseGroup = "release_group",
        Release = "release",
        Artist = "artist",
    }
}

crate::wire_enum! {
    /// What can be starred (`/api/stars/{kind}/{id}`): albums and artists. A song is liked
    /// instead (`/api/likes`), which also reaches ListenBrainz and Last.fm.
    pub enum StarKind {
        ReleaseGroup = "release_group",
        Release = "release",
        Artist = "artist",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stars_are_one_to_five_and_zero_means_none() {
        assert_eq!(Stars::new(0), None);
        assert_eq!(Stars::new(6), None);
        assert_eq!(Stars::new(5).map(Stars::get), Some(5));
        assert_eq!(Stars::from_subsonic(0), Ok(None));
        assert_eq!(Stars::from_subsonic(3), Ok(Stars::new(3)));
        assert_eq!(Stars::from_subsonic(9), Err(9));
        assert!(serde_json::from_str::<Stars>("0").is_err());
        assert_eq!(serde_json::from_str::<Stars>("4").unwrap(), Stars::new(4).unwrap());
    }

    #[test]
    fn five_stars_love_and_one_star_hates() {
        use crate::like::Feeling;
        let feelings: Vec<_> = (1..=5).map(|n| Stars::new(n).unwrap().feeling_after_rating()).collect();
        assert_eq!(feelings, [Some(Feeling::Hate), None, None, None, Some(Feeling::Love)]);
    }

    #[test]
    fn a_target_names_its_kind() {
        let t = Target::ReleaseGroup(crate::id::Id::from_raw(7));
        assert_eq!(serde_json::to_string(&t).unwrap(), r#"{"kind":"release_group","id":7}"#);
        assert_eq!(serde_json::from_str::<Target>(r#"{"kind":"release_group","id":7}"#).unwrap(), t);
    }
}
