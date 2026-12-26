//! Playlists: who may do what, entry order, and what an entry remembers.
//!
//! * An entry points at a **recording**, never a file, and always keeps its [`EntryHints`] (what
//!   the playlist said: title, artist, MBID, ISRC, the path or URL). An entry chorus can't match
//!   is kept as `unresolved` and matched again when the library changes; nothing is dropped.
//! * Order is a [`SortKey`] (a fractional index): moving an entry rewrites only that entry.
//! * Sharing is by invitation: a member is a [`Role::Viewer`] or a [`Role::Editor`]; only the
//!   owner renames, deletes or manages members ([`Access`]).

use fractional_index::FractionalIndex;
use serde::{Deserialize, Serialize};

use crate::id::{LibraryDirId, RecordingId};
use crate::time::UnixMs;

crate::wire_enum! {
    /// `playlist.kind`.
    pub enum PlaylistKind {
        /// Edited by hand.
        Static = "static",
        /// Filled by its rules (`crate::smart`): read-only, as `Generated`.
        Smart = "smart",
        /// Mirrors a playlist made elsewhere (a ListenBrainz "created for" list), refreshed.
        External = "external",
        /// Made and refreshed by chorus (`Generator`): read-only, "save a copy" makes a static
        /// one (owner, session 009).
        Generated = "generated",
    }
}

/// When ListenBrainz made the playlist it called `name`: the week it is for, or the end of the year. Its older
/// exports say it nowhere else.
pub fn made_by_its_name(name: &str) -> Option<UnixMs> {
    if let Some((_, week)) = name.rsplit_once(", week of ") {
        return UnixMs::of_date(week);
    }
    let (what, _) = name.strip_prefix("Top ")?.split_once(" for ")?;
    let (_, year) = what.rsplit_once(' ').filter(|(_, y)| y.len() == 4)?;
    UnixMs::of_date(&format!("{year}-12-31"))
}

impl PlaylistKind {
    /// Whether a person changes its songs: `Generated` and `Smart` ones are filled for them.
    pub const fn by_hand(self) -> bool {
        matches!(self, Self::Static | Self::External)
    }
}

crate::wire_enum! {
    /// Which chorus feature makes a `Generated` playlist (`playlist.generator`).
    pub enum Generator {
        /// Songs captured from streams by the Atlas plugin (M7).
        Captured = "captured",
        /// New releases of followed artists (M10).
        ReleaseRadar = "release_radar",
        /// Daily mixes (M9).
        DailyMix = "daily_mix",
        /// Discovery mixes from outside the library (phase E).
        Discover = "discover",
    }
}

crate::wire_enum! {
    /// A member's role (`playlist_member.role`).
    pub enum Role {
        /// Plays and copies it.
        Viewer = "viewer",
        /// Also adds, removes and reorders entries.
        Editor = "editor",
    }
}

crate::wire_enum! {
    /// What deleting a playlist folder does with what is inside it.
    pub enum FolderContents {
        /// Its playlists and subfolders move up to its parent; nothing is lost.
        Keep = "keep",
        /// They are deleted with it, as Spotify does.
        Delete = "delete",
    }
}

crate::wire_enum! {
    /// Whether an entry is matched to a recording (`playlist_entry.resolution`).
    pub enum Resolution {
        Resolved = "resolved",
        /// Nothing in the library matches its hints (yet).
        Unresolved = "unresolved",
        /// Several recordings match equally well; a person picks.
        Ambiguous = "ambiguous",
    }
}

crate::wire_enum! {
    /// A playlist file format (`playlist_file.format`).
    pub enum FileFormat {
        M3u8 = "m3u8",
        Xspf = "xspf",
        Jspf = "jspf",
        /// Navidrome's smart playlists: rules, no songs. Only read.
        Nsp = "nsp",
        /// A Spotify playlist as Exportify writes it. Only read.
        Csv = "csv",
    }
}

impl FileFormat {
    /// The format a file name says (`.m3u` is read as M3U8: UTF-8 is the safe guess today).
    pub fn of_path(path: &std::path::Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "m3u8" | "m3u" => Some(Self::M3u8),
            "xspf" => Some(Self::Xspf),
            "jspf" => Some(Self::Jspf),
            "nsp" => Some(Self::Nsp),
            "csv" => Some(Self::Csv),
            _ => None,
        }
    }

    /// The formats chorus writes for a playlist of its own (a JSPF is only kept where imported).
    pub const MIRRORED: [Self; 2] = [Self::M3u8, Self::Xspf];
}

crate::wire_enum! {
    /// What a playlist file's stored path is relative to (`playlist_file.place`).
    pub enum FilePlace {
        /// The playlist folder: the `playlist_dir` setting, or `Playlists/` in the oldest
        /// library folder when unset. chorus' own files live here.
        PlaylistDir = "playlist_dir",
        /// A library folder, named by id: an imported source inside the music.
        LibraryDir = "library_dir",
        /// Anywhere else (an imported source outside every folder).
        Absolute = "absolute",
    }
}

/// Where a playlist file is, independent of which library folder happens to be first (the
/// schema audit: a path relative to "the first folder" changed meaning when folders did).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FileLocation {
    /// Relative to the playlist folder (`owner/Moods/Late.m3u8`).
    PlaylistDir(String),
    /// Relative to a library folder.
    LibraryDir(LibraryDirId, String),
    /// An absolute path.
    Absolute(String),
}

impl FileLocation {
    /// From the stored columns; `None` when they don't agree (the table's CHECKs say the same).
    pub fn from_parts(place: FilePlace, dir: Option<LibraryDirId>, path: String) -> Option<Self> {
        let absolute = path.starts_with('/');
        match (place, dir) {
            (FilePlace::PlaylistDir, None) if !absolute && !path.is_empty() => Some(Self::PlaylistDir(path)),
            (FilePlace::LibraryDir, Some(d)) if !absolute && !path.is_empty() => Some(Self::LibraryDir(d, path)),
            (FilePlace::Absolute, None) if absolute => Some(Self::Absolute(path)),
            _ => None,
        }
    }

    pub const fn place(&self) -> FilePlace {
        match self {
            Self::PlaylistDir(_) => FilePlace::PlaylistDir,
            Self::LibraryDir(..) => FilePlace::LibraryDir,
            Self::Absolute(_) => FilePlace::Absolute,
        }
    }

    pub const fn dir(&self) -> Option<LibraryDirId> {
        match self {
            Self::LibraryDir(d, _) => Some(*d),
            Self::PlaylistDir(_) | Self::Absolute(_) => None,
        }
    }

    pub fn path(&self) -> &str {
        match self {
            Self::PlaylistDir(p) | Self::LibraryDir(_, p) | Self::Absolute(p) => p,
        }
    }

    /// Whether chorus wrote it (its own files are in the playlist folder; sources are elsewhere).
    pub const fn is_mirror(&self) -> bool {
        matches!(self, Self::PlaylistDir(_))
    }
}

/// One text per location, for logs (it holds a row id: never sent to clients; the portable form
/// with the directory uuid is the services' `Places::portable`).
impl std::fmt::Display for FileLocation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PlaylistDir(p) => write!(f, "playlist_dir:{p}"),
            Self::LibraryDir(d, p) => write!(f, "library_dir:{}:{p}", d.raw()),
            Self::Absolute(p) => write!(f, "absolute:{p}"),
        }
    }
}

/// What matching an entry found. The recording exists exactly when it is resolved, which the
/// table's CHECK repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryMatch {
    Resolved(RecordingId),
    Unresolved,
    Ambiguous,
}

impl EntryMatch {
    pub const fn resolution(self) -> Resolution {
        match self {
            Self::Resolved(_) => Resolution::Resolved,
            Self::Unresolved => Resolution::Unresolved,
            Self::Ambiguous => Resolution::Ambiguous,
        }
    }

    pub const fn recording(self) -> Option<RecordingId> {
        match self {
            Self::Resolved(r) => Some(r),
            Self::Unresolved | Self::Ambiguous => None,
        }
    }
}

crate::wire_enum! {
    /// What a user may do with one playlist. Derived from ownership and membership, never
    /// stored; ordered from least to most.
    #[derive(PartialOrd, Ord)]
    pub enum Access {
        Viewer = "viewer",
        Editor = "editor",
        Owner = "owner",
    }
}

impl Access {
    pub const fn of_role(role: Role) -> Self {
        match role {
            Role::Viewer => Self::Viewer,
            Role::Editor => Self::Editor,
        }
    }

    /// Add, remove and reorder entries.
    pub const fn edits_entries(self) -> bool {
        matches!(self, Self::Editor | Self::Owner)
    }

    /// Rename, move to a folder, delete, and manage members.
    pub const fn manages(self) -> bool {
        matches!(self, Self::Owner)
    }
}

/// What an entry said about its song, kept forever so it can be matched again (and exported
/// even while unresolved). Every field is optional: an M3U line may give only a path.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EntryHints {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording_mbid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isrc: Option<String>,
    /// The path or URL as the file wrote it (relative paths against the playlist's folder).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
}

impl EntryHints {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The words and the length a file's entry gives (a length of 0 is one it doesn't know).
    pub fn describe(
        &mut self,
        title: Option<String>,
        artist: Option<String>,
        album: Option<String>,
        duration_ms: Option<u64>,
    ) {
        self.title = title;
        self.artist = artist;
        self.album = album;
        self.duration_ms = duration_ms.filter(|d| *d > 0);
    }

    /// What says two entries are the same song, strongest first: the MBID, the location, then
    /// artist and title (case and spacing ignored). Used to pair a file's entries with the
    /// playlist's when the file carries no entry ids (an imported or hand-written file).
    pub fn identity(&self) -> Option<String> {
        let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        if let Some(m) = &self.recording_mbid {
            return Some(format!("mbid:{}", m.to_ascii_lowercase()));
        }
        if let Some(l) = &self.location {
            return Some(format!("loc:{l}"));
        }
        match (&self.artist, &self.title) {
            (Some(a), Some(t)) => Some(format!("text:{}\u{1f}{}", norm(a), norm(t))),
            (None, Some(t)) => Some(format!("text:\u{1f}{}", norm(t))),
            _ => None,
        }
    }
}

/// An entry's place in its playlist: text that sorts like the order (hex of a fractional index,
/// so SQLite's plain BINARY collation orders entries). A move writes one row.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SortKey(String);

impl SortKey {
    fn of(f: &FractionalIndex) -> Self {
        Self(f.to_string())
    }

    fn index(&self) -> FractionalIndex {
        // Only built from a FractionalIndex or checked by `parse`.
        FractionalIndex::from_string(&self.0).unwrap_or_default()
    }

    /// A stored key; `None` if it isn't one.
    pub fn parse(s: &str) -> Option<Self> {
        FractionalIndex::from_string(s).ok().map(|f| Self::of(&f))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// A key between two neighbours (either end open). `None` when `lower` isn't before `upper`.
    pub fn between(lower: Option<&Self>, upper: Option<&Self>) -> Option<Self> {
        let (l, u) = (lower.map(Self::index), upper.map(Self::index));
        FractionalIndex::new(l.as_ref(), u.as_ref()).map(|f| Self::of(&f))
    }

    /// `n` keys in order, all after `lower` (an append of several entries).
    pub fn run_after(lower: Option<&Self>, n: usize) -> Vec<Self> {
        let mut out: Vec<Self> = Vec::with_capacity(n);
        let mut last = lower.cloned();
        for _ in 0..n {
            let next = match &last {
                Some(k) => Self::of(&FractionalIndex::new_after(&k.index())),
                None => Self::of(&FractionalIndex::default()),
            };
            last = Some(next.clone());
            out.push(next);
        }
        out
    }

    /// `n` keys in order, all strictly between `lower` and `upper` (an insert of several entries).
    pub fn run_between(lower: Option<&Self>, upper: Option<&Self>, n: usize) -> Option<Vec<Self>> {
        let Some(upper) = upper else { return Some(Self::run_after(lower, n)) };
        let mut out: Vec<Self> = Vec::with_capacity(n);
        let mut low = lower.cloned();
        for _ in 0..n {
            let k = Self::between(low.as_ref(), Some(upper))?;
            low = Some(k.clone());
            out.push(k);
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn file_locations_round_trip_through_their_columns_and_refuse_mixed_ones() {
        let d = crate::id::Id::from_raw(3);
        for l in [
            FileLocation::PlaylistDir("owner/Late.m3u8".into()),
            FileLocation::LibraryDir(d, "Sync/LB/w26.jspf".into()),
            FileLocation::Absolute("/elsewhere/x.m3u8".into()),
        ] {
            assert_eq!(FileLocation::from_parts(l.place(), l.dir(), l.path().to_owned()), Some(l.clone()));
        }
        assert_eq!(FileLocation::from_parts(FilePlace::LibraryDir, None, "a".into()), None, "no folder");
        assert_eq!(FileLocation::from_parts(FilePlace::PlaylistDir, Some(d), "a".into()), None, "a folder too many");
        assert_eq!(FileLocation::from_parts(FilePlace::Absolute, None, "rel".into()), None, "not absolute");
        assert_eq!(FileLocation::from_parts(FilePlace::PlaylistDir, None, "/abs".into()), None, "absolute");
        assert_eq!(FileLocation::LibraryDir(d, "a.m3u8".into()).to_string(), "library_dir:3:a.m3u8");
    }

    #[test]
    fn access_follows_roles() {
        assert!(Access::of_role(Role::Editor).edits_entries());
        assert!(!Access::of_role(Role::Viewer).edits_entries());
        assert!(!Access::of_role(Role::Editor).manages());
        assert!(Access::Owner.manages() && Access::Owner.edits_entries());
    }

    #[test]
    fn keys_sort_as_text_like_their_order() {
        let run = SortKey::run_after(None, 300);
        let mut sorted = run.clone();
        sorted.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        assert_eq!(sorted, run, "byte order of the text is the order");
        let mid = SortKey::between(Some(&run[10]), Some(&run[11])).unwrap();
        assert!(run[10].as_str() < mid.as_str() && mid.as_str() < run[11].as_str());
        assert_eq!(SortKey::between(Some(&run[11]), Some(&run[10])), None, "out of order");
        assert_eq!(SortKey::parse(run[5].as_str()), Some(run[5].clone()));
        assert_eq!(SortKey::parse("zz"), None);
    }

    proptest! {
        /// Inserting anywhere, any number of times, keeps the text order equal to the list order.
        #[test]
        fn inserts_keep_the_text_order(positions in proptest::collection::vec(0usize..1000, 1..200)) {
            let mut list: Vec<SortKey> = Vec::new();
            for p in positions {
                let at = p % (list.len() + 1);
                let k = SortKey::between(at.checked_sub(1).map(|i| &list[i]), list.get(at)).unwrap();
                list.insert(at, k);
            }
            for w in list.windows(2) {
                prop_assert!(w[0].as_str() < w[1].as_str());
            }
        }
    }

    #[test]
    fn a_run_fits_between_two_neighbours() {
        let ends = SortKey::run_after(None, 2);
        let run = SortKey::run_between(Some(&ends[0]), Some(&ends[1]), 50).unwrap();
        assert!(ends[0].as_str() < run[0].as_str());
        assert!(run[49].as_str() < ends[1].as_str());
        assert!(run.windows(2).all(|w| w[0].as_str() < w[1].as_str()));
    }

    #[test]
    fn a_made_playlists_name_says_when() {
        let of = |name| made_by_its_name(name).map(UnixMs::date);
        assert_eq!(of("Weekly Jams for somebody, week of 2026-06-22 Mon").as_deref(), Some("2026-06-22"));
        assert_eq!(of("Top Discoveries of 2019 for somebody").as_deref(), Some("2019-12-31"));
        assert_eq!(of("Top New Releases in 2021 for somebody").as_deref(), Some("2021-12-31"));
        for not in ["Night bus", "Top 2019", "Top songs for running", "Weekly Jams for somebody, week of rest"] {
            assert_eq!(of(not), None, "{not}");
        }
    }

    #[test]
    fn hints_skip_empty_fields() {
        let h = EntryHints { title: Some("Archangel".into()), ..EntryHints::default() };
        assert_eq!(serde_json::to_string(&h).unwrap(), r#"{"title":"Archangel"}"#);
        assert!(EntryHints::default().is_empty());
    }
}
