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
        /// A CUE sheet: cuts a file into segments.
        Cue = "cue",
        /// A rip log (EAC, XLD): evidence for `rip_verified`.
        Log = "log",
        Other = "other",
    }
}

crate::wire_enum! {
    /// What a copy holds (`copy.media`): audio, or a video (a Blu-ray concert chapter).
    pub enum CopyMedia {
        Audio = "audio",
        Video = "video",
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
    /// Where a remote (or CD) copy plays from: `copy.provider`, next to its id there
    /// (`copy.provider_ref`). Stored names; the same as `external_id` namespaces where they overlap.
    pub enum StreamProvider {
        YouTubeMusic = "ytmusic",
        YouTube = "youtube",
        Bandcamp = "bandcamp",
        SoundCloud = "soundcloud",
        Mixcloud = "mixcloud",
        /// Another chorus server (a friend's song).
        Chorus = "chorus",
        /// A disc in a drive; the ref is `<disc id>:<track>`.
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
        /// Played from a provider; nothing is stored.
        Stream = "stream",
        /// Sent from a client or the web UI.
        Upload = "upload",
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
            Some(Tree::Inbox | Tree::Playlists) | None => Self::Unknown,
        }
    }

    /// What a library file is, from the shape of its path (REFACTOR-base-schema.md §3): a folder
    /// naming its source decides first (`…/Spotify/…` → download, `…/Bandcamp/…` → purchase,
    /// `…/CDs/…` → a rip, or a transcode of one when lossy); then the tree (`Originals` → rip,
    /// a lossy file in `Sync` → transcode). Folder names match ignoring case and plurals. A
    /// tag or the owner overrides this later.
    pub fn infer(path: &LibPath, codec: Codec) -> Self {
        let lossless = codec.class() == crate::audio::AudioClass::Lossless;
        let mut tree = None;
        for part in path.as_path().iter().rev().skip(1) {
            let Some(name) = part.to_str() else { continue };
            if let Some(source) = Source::of(name) {
                return match source {
                    Source::Download => Self::Download,
                    Source::Purchase => Self::Purchase,
                    Source::Disc if lossless => Self::Rip,
                    Source::Disc => Self::Transcode,
                };
            }
            tree = tree.or_else(|| Tree::parse_loose(name));
        }
        match tree {
            Some(Tree::Sync) if !lossless => Self::Transcode,
            Some(Tree::Originals) => Self::Rip,
            Some(Tree::Discover) => Self::Download,
            _ => Self::Unknown,
        }
    }
}

/// The kinds of source a folder name can announce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Download,
    Purchase,
    Disc,
}

impl Source {
    /// By shape: the folder's letters, lower-cased, without a trailing "s".
    fn of(name: &str) -> Option<Self> {
        let word: String = name.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
        let word = word.strip_suffix('s').unwrap_or(&word);
        match word {
            "spotify"
            | "ytmusic"
            | "youtube"
            | "youtubemusic"
            | "download"
            | "soundcloud"
            | "deezer"
            | "tidal"
            | "listenbrainzrecommendation" => Some(Self::Download),
            "bandcamp" | "qobuz" | "purchase" | "store" | "itune" => Some(Self::Purchase),
            "cd" | "rip" | "cdrip" | "vinyl" => Some(Self::Disc),
            _ => None,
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
            Asset::LocalFile { tree: Tree::Discover | Tree::Inbox | Tree::Playlists, .. } => Tier::Trial,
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

    /// research/08: the owner's trees, on homeserver (`Originals/`, `Sync/`) and on the laptop
    /// (Sync's folders at the top).
    #[test]
    fn provenance_follows_the_path_shape() {
        let p = |s: &str, c: Codec| Provenance::infer(&LibPath::existing(s).unwrap(), c);
        assert_eq!(p("Originals/CDs/Jethro Tull - Thick as a Brick/01.flac", Codec::Flac), Provenance::Rip);
        assert_eq!(p("Sync/CDs/Jethro Tull - Thick as a Brick/01.opus", Codec::Opus), Provenance::Transcode);
        assert_eq!(p("CDs/Album/01.opus", Codec::Opus), Provenance::Transcode);
        assert_eq!(p("Sync/Spotify/A/B/01.ogg", Codec::Vorbis), Provenance::Download);
        assert_eq!(p("YTMusic/A/01.opus", Codec::Opus), Provenance::Download);
        assert_eq!(p("Originals/Bandcamp/A/01.flac", Codec::Flac), Provenance::Purchase);
        assert_eq!(p("Originals/OSTs/Game/01.flac", Codec::Flac), Provenance::Rip);
        assert_eq!(p("Sync/OSTs/Game/01.opus", Codec::Opus), Provenance::Transcode);
        assert_eq!(p("OSTs/Game/01.opus", Codec::Opus), Provenance::Unknown);
        assert_eq!(p("SORT/x.flac", Codec::Flac), Provenance::Unknown);
        // A song named like a source is not a folder.
        assert_eq!(p("Originals/A/Spotify.flac", Codec::Flac), Provenance::Rip);
    }
}
