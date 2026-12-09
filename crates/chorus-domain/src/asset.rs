//! Where a recording can be played from, and the tier derived from it.
//!
//! The key idea of chorus's model: **what a song is** (a `Recording`) is separate from **where it
//! can be played** (its [`Asset`]s). One recording may have a FLAC in `ORIGINALS/`, an Opus in
//! `Sync/`, a YouTube Music stream, and a track on a CD in the drive, all at once.
//!
//! The library, discovery, the stream tier, captures and CDs are all the same model. "Promoting"
//! a discovered track means acquiring a better asset, nothing else.
//!
//! [`Tier`] is **computed** from the assets by [`tier_of`], never stored. A stored tier could
//! disagree with the files (a trial file deleted, a stream later downloaded); a derived one
//! cannot.

use serde::Serialize;

use crate::audio::Codec;
use crate::path::{LibPath, Tree};
use crate::provider::ProviderRef;

/// A MusicBrainz-style disc id (28 characters, base64 variant) identifying a CD's table of
/// contents. Computed by the CD reader (cdtoc), validated there.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct DiscId(pub String);

/// A [`ProviderRef`] proven playable by streaming ([`ProviderRef::is_playable`]). The only
/// thing an [`Asset::Remote`] can hold, so a Deezer or Discogs id can never become a "stream".
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct PlayableRef(ProviderRef);

impl PlayableRef {
    pub fn new(r: ProviderRef) -> Option<Self> {
        r.is_playable().then_some(Self(r))
    }

    pub fn get(&self) -> &ProviderRef {
        &self.0
    }
}

/// One playable source of a recording.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Asset {
    /// A file in the library.
    LocalFile { path: LibPath, tree: Tree, codec: Codec },
    /// A remote stream (YouTube Music, Bandcamp, SoundCloud).
    Remote { source: PlayableRef },
    /// A track on a CD currently or previously seen in a drive.
    CdTrack { disc: DiscId, number: u8 },
}

crate::wire_enum! {
    /// What a file in the library is (`file.kind`).
    pub enum FileKind {
        Audio = "audio",
        Video = "video",
        Playlist = "playlist",
        Lyrics = "lyrics",
        Image = "image",
    }
}

crate::wire_enum! {
    /// Where a copy's bytes live (`copy.kind`).
    pub enum CopyKind {
        /// A library file.
        Local = "local",
        /// A stream chorus cached while it played: size-capped, evictable.
        Cached = "cached",
        /// A stream only.
        Remote = "remote",
        /// A track on a disc in a drive.
        Cd = "cd",
    }
}

crate::wire_enum! {
    /// Whether a copy is still usable (`copy.status`).
    pub enum CopyStatus {
        Present = "present",
        /// The file is gone or the stream is dead.
        Missing = "missing",
        /// Replaced by a better copy, kept until cleanup.
        Retired = "retired",
    }
}

crate::wire_enum! {
    /// How a copy came to be (`copy.provenance`), REFACTOR-base-schema.md §4.
    pub enum Provenance {
        Rip = "rip",
        /// A rip checked against AccurateRip/CTDB.
        RipVerified = "rip_verified",
        /// Made by chorus or another tool from another copy (`copy.provenance_of`).
        Transcode = "transcode",
        Download = "download",
        Purchase = "purchase",
        StreamCache = "stream_cache",
        /// Recorded from a playing stream.
        Capture = "capture",
        Unknown = "unknown",
    }
}

impl Provenance {
    /// What a copy found in this tree is assumed to be until something says otherwise.
    pub const fn default_for(tree: Option<Tree>) -> Self {
        match tree {
            Some(Tree::Originals) => Self::Rip,
            Some(Tree::Sync | Tree::Discover) => Self::Download,
            Some(Tree::Inbox) | None => Self::Unknown,
        }
    }
}

/// How "owned" a recording is, from the listener's point of view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    /// In the curated library (`ORIGINALS/` or `Sync/`), or on a disc you own.
    Library,
    /// A file in `Discover/` or still in the inbox: on disk, not yet curated.
    Trial,
    /// No file: playable only by streaming.
    Stream,
    /// Known (from a scrobble, a recommendation, a capture that could not be resolved) but not
    /// playable from anywhere.
    Unavailable,
}

/// The best tier any of the assets gives. Ordering: Library > Trial > Stream > Unavailable.
pub fn tier_of(assets: &[Asset]) -> Tier {
    assets
        .iter()
        .map(|a| match a {
            Asset::LocalFile { tree: Tree::Originals | Tree::Sync, .. } | Asset::CdTrack { .. } => Tier::Library,
            Asset::LocalFile { tree: Tree::Discover | Tree::Inbox, .. } => Tier::Trial,
            Asset::Remote { .. } => Tier::Stream,
        })
        .min() // `Tier`'s derived Ord puts Library first
        .unwrap_or(Tier::Unavailable)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(tree: Tree, p: &str) -> Asset {
        Asset::LocalFile { path: LibPath::existing(p).unwrap(), tree, codec: Codec::Opus }
    }

    #[test]
    fn tier_is_the_best_asset() {
        let stream = Asset::Remote { source: PlayableRef::new(ProviderRef::YtmVideo("abcdefghijk".into())).unwrap() };
        assert!(PlayableRef::new(ProviderRef::DeezerTrack(1)).is_none());
        assert_eq!(tier_of(&[]), Tier::Unavailable);
        assert_eq!(tier_of(std::slice::from_ref(&stream)), Tier::Stream);
        assert_eq!(tier_of(&[stream.clone(), file(Tree::Discover, "Discover/x.opus")]), Tier::Trial);
        assert_eq!(
            tier_of(&[stream, file(Tree::Discover, "Discover/x.opus"), file(Tree::Sync, "Sync/x.opus")]),
            Tier::Library
        );
    }
}
