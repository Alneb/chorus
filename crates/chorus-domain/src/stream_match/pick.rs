//! The matcher's decisions: what to do with a row ([`Pick`]), why its artist counts
//! ([`ArtistBasis`]), and the permit an own copy needs ([`OwnPermit`]: never from a confirm-first
//! pick without the user's [`UserConfirmation`] of that one stream; owner, session 016).

use super::{MatchProfile, StreamScore};

/// Where the wanted song was first published, as far as anyone knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SongOrigin {
    /// A release (an album, a single): the ordinary case, and the default when nothing is known.
    #[default]
    Release,
    /// A video first (a fan compilation, a sessions video, a channel's own piece): a video row
    /// from any uploader can be the right answer (owner, 2026-12-11, session 016). Known from a
    /// label, a listen's origin URL (G-257), or metadata (DISCOVERY.md §21).
    Video,
}

/// Why the row's artist counts as the wanted one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtistBasis {
    /// The row credits the artist (or an alias of it).
    Credited,
    /// A video whose title names the artist or album: someone else's upload, shown as "upload".
    NamedInTitle,
    /// A video of a video-origin song ([`SongOrigin::Video`]) from an uploader that names
    /// neither: right for streaming, kept as a file only when the user confirms it.
    VideoOrigin,
    /// None of the above.
    Unmatched,
}

/// What to do with a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    /// Sure: play it (or keep it) without asking.
    Take,
    /// Right by every rule, but only the user may say yes to it for this purpose.
    Confirm(ConfirmWhy),
    /// Not sure: show it, never act on it alone.
    Ask,
}

/// Why a pick needs the user's yes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmWhy {
    /// A video-origin song from an uploader that isn't the artist: owning it needs an explicit
    /// confirmation of that one match, never an automatic one (owner, session 016).
    VideoOrigin,
    /// The song by every rule, posted by somebody who isn't the artist: it may be a cover that doesn't say so.
    Upload,
}

/// The user said yes to keeping the file of one match, named by its stream (`K`: the stream's
/// key, e.g. `StreamRef`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserConfirmation<K> {
    pub stream: K,
}

/// Permission to keep a file of one match. The only way to build one is [`OwnPermit::grant`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnPermit<K> {
    stream: K,
    basis: OwnBasis,
}

/// What an [`OwnPermit`] rests on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnBasis {
    /// The match is sure under the owning profile.
    Sure,
    /// The user confirmed this match.
    Confirmed,
}

impl<K: PartialEq> OwnPermit<K> {
    /// A permit for `stream` when its score is sure for owning, or confirm-first and the user
    /// confirmed exactly this stream. `None` otherwise.
    pub fn grant(score: &StreamScore, stream: K, confirmation: Option<&UserConfirmation<K>>) -> Option<Self> {
        let basis = match score.pick(MatchProfile::Own) {
            Pick::Take => OwnBasis::Sure,
            Pick::Confirm(_) if confirmation.is_some_and(|c| c.stream == stream) => OwnBasis::Confirmed,
            Pick::Confirm(_) | Pick::Ask => return None,
        };
        Some(Self { stream, basis })
    }

    pub const fn basis(&self) -> OwnBasis {
        self.basis
    }

    pub const fn stream(&self) -> &K {
        &self.stream
    }
}
