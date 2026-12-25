//! Where a recording can be played from: its copies (`copy`), what they are and where they came
//! from.
//!
//! The key idea of chorus's model: **what a song is** (a `Recording`) is separate from **where it
//! can be played** (its copies). One recording may have a FLAC rip, an Opus transcode, a YouTube
//! Music stream and a track on a CD in the drive, all at once; "promoting" a discovered track means
//! acquiring a better copy, nothing else (ADR 0004).
//!
//! A copy's origin ([`Origin`]) is how it came to be ([`Provenance`]) and, for a download or a
//! purchase, from which service ([`Service`]). A library file's origin is read from the shape of its
//! path (`CDs/…`, `Spotify/…`, `Bought/…`) every scan, so a moved file follows its folder; the owner's
//! own choice (a manual edit) is never replaced.

use crate::audio::Codec;
use crate::path::{LibPath, Tree};
use crate::stream::ProviderId;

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
    /// How a copy came to be (`copy.provenance`).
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

crate::wire_enum! {
    /// The service a downloaded or bought copy came from (`copy.service`): from its folder
    /// (`Spotify/`, `YTMusic/`, `Bandcamp/`) or from chorus's own download of a stream.
    pub enum Service {
        Spotify = "spotify",
        YouTubeMusic = "ytmusic",
        YouTube = "youtube",
        SoundCloud = "soundcloud",
        Bandcamp = "bandcamp",
        Deezer = "deezer",
        Tidal = "tidal",
        Qobuz = "qobuz",
        ITunes = "itunes",
    }
}

crate::wire_enum! {
    /// Who set a copy's origin (`copy.origin_by`), weakest first: a later, weaker source never
    /// overwrites a stronger one. A scan's guess from the
    /// folder is re-read every scan; chorus's own download record knows the service for sure; the
    /// owner's hand edit beats both.
    pub enum OriginBy {
        /// Read from the file's folder ([`Origin::infer`]); re-read at every scan.
        Scan = "scan",
        /// Chorus downloaded the file itself and recorded where from.
        Download = "download",
        /// The owner said so (a manual edit).
        Owner = "owner",
    }
}

impl OriginBy {
    const fn rank(self) -> u8 {
        match self {
            Self::Scan => 0,
            Self::Download => 1,
            Self::Owner => 2,
        }
    }

    /// Whether `by` may replace an origin this source set: never a weaker source.
    pub const fn yields_to(self, by: Self) -> bool {
        by.rank() >= self.rank()
    }
}

impl From<ProviderId> for Service {
    fn from(p: ProviderId) -> Self {
        match p {
            ProviderId::YtMusic => Self::YouTubeMusic,
            ProviderId::YouTube => Self::YouTube,
            ProviderId::SoundCloud => Self::SoundCloud,
            ProviderId::Bandcamp => Self::Bandcamp,
        }
    }
}

impl Provenance {
    /// What a library root (a top folder, `library_root.default_provenance`) holds until something
    /// says otherwise: what a lossless file there would be.
    pub fn default_for(dir: &str) -> Self {
        match Source::of(dir) {
            Some(source) => source.origin(true).provenance,
            None => Tree::parse_loose(dir).map_or(Self::Unknown, |tree| tree_default(tree, true)),
        }
    }

    /// Whether this value can only have come from a path's shape, so a later look at the path may
    /// correct it. Chorus's own facts (a verified rip, a capture, a stream) are kept.
    pub const fn from_path(self) -> bool {
        matches!(self, Self::Rip | Self::Transcode | Self::Download | Self::Purchase | Self::Upload | Self::Unknown)
    }
}

/// Where a copy came from: how it came to be, and the service for a download or a purchase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Origin {
    pub provenance: Provenance,
    pub service: Option<Service>,
}

impl Origin {
    pub const UNKNOWN: Self = Self { provenance: Provenance::Unknown, service: None };

    /// What a library file is, from the shape of its path. The
    /// outermost folder naming a source decides (`Spotify/` → a Spotify download, `Bought/` and
    /// `Bandcamp/` → a purchase, `CDs/` → a rip, or a transcode of one when lossy): the owner's
    /// layout is `<Source>/<Artist>/<Album>/`, so an artist or album named like a source ("Tidal",
    /// "Vinyl") deeper down never decides. Without one, the old trees (`ORIGINALS/` → rip, a lossy
    /// file in `Sync/` → transcode). Folder names match ignoring case, punctuation and plurals.
    pub fn infer(path: &LibPath, codec: Codec) -> Self {
        let lossless = codec.class() == crate::audio::AudioClass::Lossless;
        let folders = || path.as_path().parent().into_iter().flat_map(std::path::Path::iter).filter_map(|p| p.to_str());
        if let Some(source) = folders().find_map(Source::of) {
            return source.origin(lossless);
        }
        let tree = folders().find_map(Tree::parse_loose);
        Self { provenance: tree.map_or(Provenance::Unknown, |t| tree_default(t, lossless)), service: None }
    }

    /// This copy's origin once its file is at a path that says `found` ([`Self::infer`]): the path
    /// decides, except that a path naming nothing (`Imports/`) forgets nothing, chorus's own facts
    /// ([`Provenance::from_path`]) stay, and a folder naming no service (`Downloads/`) keeps the
    /// service chorus recorded when it downloaded the file itself.
    #[must_use]
    pub fn moved_to(self, found: Self) -> Self {
        if found.provenance == Provenance::Unknown || !self.provenance.from_path() {
            return self;
        }
        let service = if found.provenance == self.provenance { found.service.or(self.service) } else { found.service };
        Self { provenance: found.provenance, service }
    }
}

/// What a file in one of the old trees is assumed to be.
const fn tree_default(tree: Tree, lossless: bool) -> Provenance {
    match tree {
        Tree::Originals => Provenance::Rip,
        Tree::Sync if !lossless => Provenance::Transcode,
        Tree::Discover => Provenance::Download,
        Tree::Sync | Tree::Inbox | Tree::Playlists => Provenance::Unknown,
    }
}

/// The kinds of source a folder name can announce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Download(Option<Service>),
    Purchase(Option<Service>),
    Disc,
    /// Sent by somebody of the library ([`Provenance::Upload`]).
    Upload,
}

impl Source {
    /// What folders are called, as [`Self::of`] reads them.
    const NAMES: [(&str, Self); 21] = [
        ("spotify", Self::Download(Some(Service::Spotify))),
        ("ytmusic", Self::Download(Some(Service::YouTubeMusic))),
        ("youtubemusic", Self::Download(Some(Service::YouTubeMusic))),
        ("youtube", Self::Download(Some(Service::YouTube))),
        ("soundcloud", Self::Download(Some(Service::SoundCloud))),
        ("deezer", Self::Download(Some(Service::Deezer))),
        ("tidal", Self::Download(Some(Service::Tidal))),
        ("download", Self::Download(None)),
        ("listenbrainzrecommendation", Self::Download(None)),
        // chorus's own downloads of Bandcamp's free streams (`download::source_folder`): a stream, never a purchase
        ("bandcampstream", Self::Download(Some(Service::Bandcamp))),
        ("bandcamp", Self::Purchase(Some(Service::Bandcamp))),
        ("qobuz", Self::Purchase(Some(Service::Qobuz))),
        ("itune", Self::Purchase(Some(Service::ITunes))),
        ("purchase", Self::Purchase(None)),
        ("store", Self::Purchase(None)),
        ("bought", Self::Purchase(None)),
        ("cd", Self::Disc),
        ("rip", Self::Disc),
        ("cdrip", Self::Disc),
        ("vinyl", Self::Disc),
        ("upload", Self::Upload),
    ];

    /// By shape: the folder's letters and digits, lower-cased, without a trailing "s".
    fn of(name: &str) -> Option<Self> {
        let word: String = name.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
        let word = word.strip_suffix('s').unwrap_or(&word);
        Self::NAMES.iter().find(|(name, _)| *name == word).map(|(_, source)| *source)
    }

    const fn origin(self, lossless: bool) -> Origin {
        let (provenance, service) = match self {
            Self::Download(s) => (Provenance::Download, s),
            Self::Purchase(s) => (Provenance::Purchase, s),
            Self::Disc if lossless => (Provenance::Rip, None),
            Self::Disc => (Provenance::Transcode, None),
            Self::Upload => (Provenance::Upload, None),
        };
        Origin { provenance, service }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin(path: &str, codec: Codec) -> Origin {
        Origin::infer(&LibPath::existing(path).unwrap(), codec)
    }

    fn p(path: &str, codec: Codec) -> Provenance {
        origin(path, codec).provenance
    }

    /// Trees of older libraries, on a server (`Originals/`, `Sync/`) and on a laptop
    /// (Sync's folders at the top).
    #[test]
    fn provenance_follows_the_path_shape() {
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

    /// The owner's reorganisation of 2026-12-14: `<Source>/<Artist>/<Album (year)>/` with Source
    /// one of CDs, Bought, Downloads, YTMusic and Spotify, plus Imports/ and Playlists/.
    #[test]
    fn the_new_layout_says_what_and_from_where() {
        let o = |provenance, service| Origin { provenance, service };
        let opus = Codec::Opus;
        assert_eq!(origin("CDs/Jethro Tull/Aqualung (1971)/01.flac", Codec::Flac), o(Provenance::Rip, None));
        assert_eq!(origin("CDs/Jethro Tull/Aqualung (1971)/01.opus", opus), o(Provenance::Transcode, None));
        assert_eq!(origin("Bought/Burial/Untrue (2007)/01.flac", Codec::Flac), o(Provenance::Purchase, None));
        assert_eq!(origin("Downloads/A/B (2020)/01.opus", opus), o(Provenance::Download, None));
        let ytm = o(Provenance::Download, Some(Service::YouTubeMusic));
        assert_eq!(origin("YTMusic/A/B (2020)/01.opus", opus), ytm);
        let spotify = o(Provenance::Download, Some(Service::Spotify));
        assert_eq!(origin("Spotify/A/B (2020)/01.ogg", Codec::Vorbis), spotify);
        assert_eq!(origin("Uploads/A/B (2020)/01.mp3", Codec::Mp3), o(Provenance::Upload, None));
        assert_eq!(origin("Imports/A/B/01.flac", Codec::Flac), Origin::UNKNOWN);
        // The outermost source decides: an artist or an album named like one is not a source.
        assert_eq!(origin("Spotify/Tidal/Vinyl (1999)/01.ogg", Codec::Vorbis), spotify);
        assert_eq!(origin("CDs/The Downloads/Store (2001)/01.flac", Codec::Flac), o(Provenance::Rip, None));
        let bandcamp = o(Provenance::Purchase, Some(Service::Bandcamp));
        assert_eq!(origin("Originals/Bandcamp/A/01.flac", Codec::Flac), bandcamp);
        assert_eq!(Provenance::default_for("Bought"), Provenance::Purchase);
        assert_eq!(Provenance::default_for("CDs"), Provenance::Rip);
        assert_eq!(Provenance::default_for("ORIGINALS"), Provenance::Rip);
        assert_eq!(Provenance::default_for("Imports"), Provenance::Unknown);
    }

    /// A moved file follows its new folder, but a folder naming nothing forgets nothing, and what
    /// chorus itself knows (the service it downloaded from, a verified rip) stays.
    #[test]
    fn a_moved_copy_follows_its_folder_without_forgetting() {
        let o = |provenance, service| Origin { provenance, service };
        let spotify = o(Provenance::Download, Some(Service::Spotify));
        assert_eq!(spotify.moved_to(o(Provenance::Rip, None)), o(Provenance::Rip, None), "Spotify/ → CDs/");
        let ytm = o(Provenance::Download, Some(Service::YouTubeMusic));
        assert_eq!(spotify.moved_to(ytm), ytm, "Spotify/ → YTMusic/");
        assert_eq!(spotify.moved_to(Origin::UNKNOWN), spotify, "Spotify/ → Imports/");
        let generic = o(Provenance::Download, None);
        assert_eq!(ytm.moved_to(generic), ytm, "chorus's own download, in Downloads/");
        let verified = o(Provenance::RipVerified, None);
        assert_eq!(verified.moved_to(o(Provenance::Rip, None)), verified);
        assert_eq!(o(Provenance::Unknown, None).moved_to(generic), generic);
        let bought = o(Provenance::Purchase, None);
        assert_eq!(o(Provenance::Upload, None).moved_to(bought), bought, "Uploads/ → Bought/");
    }

    /// Review 2026-12-15 (watcher-origin B1): with the default pattern, a song chorus downloads
    /// from any provider is read as a download from that provider, never a purchase (a free
    /// Bandcamp stream once filed under `Bandcamp/` read as one).
    #[test]
    fn a_chorus_download_in_its_default_folder_reads_as_a_download() {
        let pattern = crate::naming::NamePattern::parse(crate::download::DEFAULT_PATTERN).unwrap();
        for p in ProviderId::ALL {
            let facts = crate::naming::Facts {
                source: crate::download::source_folder(*p),
                title: "Song",
                ..crate::naming::EXAMPLE
            };
            let path = LibPath::existing(pattern.place(&facts).display("mp3")).unwrap();
            let found = Origin::infer(&path, Codec::Mp3);
            assert_eq!(found, Origin { provenance: Provenance::Download, service: Some(Service::from(*p)) }, "{p}");
        }
    }

    #[test]
    fn a_weaker_source_never_overwrites_a_stronger_one() {
        use OriginBy::{Download, Owner, Scan};
        assert!(Scan.yields_to(Scan) && Scan.yields_to(Download) && Scan.yields_to(Owner));
        assert!(!Download.yields_to(Scan) && Download.yields_to(Download) && Download.yields_to(Owner));
        assert!(!Owner.yields_to(Scan) && !Owner.yields_to(Download) && Owner.yields_to(Owner));
    }

    #[test]
    fn a_stream_provider_is_a_service() {
        for p in ProviderId::ALL {
            assert_eq!(Service::from(*p).as_str(), p.as_str(), "the same stored names");
        }
    }
}
