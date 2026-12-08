//! Likes: how a user feels about a recording (docs/design/SCROBBLES.md §Likes).
//!
//! A like is [`Feeling::Love`] or [`Feeling::Hate`]; "no feeling" is the absence of a like, so
//! a cleared like can't linger as a third stored state (`Option<Feeling>` everywhere it can be
//! cleared). ListenBrainz's feedback score maps onto it one to one (1, -1, 0); Last.fm only knows
//! love, so hate and none both mean "not loved" there; Subsonic's star is love.
//!
//! What a like is about ([`LikeTarget`]) is a library recording when chorus knows it, and
//! otherwise what the client named: the text (linked later by its `MessyKey`, like a listen's)
//! or only a recording MBID. A like is never refused because the library lacks the track: the
//! hub forwards loves to ListenBrainz/Last.fm for tracks heard elsewhere too.

use crate::entity::Recording;
use crate::id::{Mbid, RecordingId};
use crate::listen::ListenText;

crate::wire_enum! {
    /// How a user feels about a recording (the `liked.feeling` column).
    pub enum Feeling {
        Love = "love",
        Hate = "hate",
    }
}

/// A ListenBrainz feedback score other than 1, -1 or 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("score must be 1 (love), -1 (hate) or 0 (remove), not {0}")]
pub struct BadScore(pub i64);

impl Feeling {
    /// ListenBrainz's `score`: 1 love, -1 hate, 0 remove the feedback.
    pub const fn lb_score(feeling: Option<Self>) -> i8 {
        match feeling {
            Some(Self::Love) => 1,
            Some(Self::Hate) => -1,
            None => 0,
        }
    }

    /// The feeling a ListenBrainz score asks for (`None` = remove it).
    pub const fn from_lb_score(score: i64) -> Result<Option<Self>, BadScore> {
        match score {
            1 => Ok(Some(Self::Love)),
            -1 => Ok(Some(Self::Hate)),
            0 => Ok(None),
            other => Err(BadScore(other)),
        }
    }

    /// Whether Last.fm should show the track loved (it has no hate).
    pub const fn lastfm_loved(feeling: Option<Self>) -> bool {
        matches!(feeling, Some(Self::Love))
    }
}

/// What a like is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LikeTarget {
    /// A library recording (Subsonic `star`, the native API, or a text the resolver linked).
    Recording(RecordingId),
    /// A track not (yet) in the library, by its text; linked later like a listen's text.
    Text(Box<ListenText>),
    /// Only a recording MBID that isn't in the library (ListenBrainz feedback by MBID).
    Mbid(Mbid<Recording>),
}

/// Subsonic `unstar` means "no longer loved". It clears a love; a hate (set through
/// ListenBrainz) is not a star, so unstarring leaves it alone.
pub const fn after_unstar(current: Option<Feeling>) -> Option<Feeling> {
    match current {
        Some(Feeling::Love) | None => None,
        Some(Feeling::Hate) => Some(Feeling::Hate),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listenbrainz_scores_round_trip() {
        for f in [Some(Feeling::Love), Some(Feeling::Hate), None] {
            assert_eq!(Feeling::from_lb_score(i64::from(Feeling::lb_score(f))), Ok(f));
        }
        assert_eq!(Feeling::from_lb_score(2), Err(BadScore(2)));
    }

    #[test]
    fn lastfm_and_subsonic_only_know_love() {
        assert!(Feeling::lastfm_loved(Some(Feeling::Love)));
        assert!(!Feeling::lastfm_loved(Some(Feeling::Hate)));
        assert!(!Feeling::lastfm_loved(None));
        assert_eq!(after_unstar(Some(Feeling::Love)), None);
        assert_eq!(after_unstar(Some(Feeling::Hate)), Some(Feeling::Hate));
    }
}
