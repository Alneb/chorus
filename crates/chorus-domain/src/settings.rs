//! Settings in the database (design/SETTINGS.md). A user's own settings: typed here, stored one row per key in
//! `user_setting` (a missing row is the default), mirrored to every device of the user.

use crate::catalog::HiddenRows;

crate::wire_enum! {
    /// A setting's key (`user_setting.key`; checked here, not by the schema: audit answer 1).
    pub enum SettingKey {
        /// Show hidden songs, albums and artists (no present copy) in library reads.
        ShowHidden = "show_hidden",
        /// How streams are delivered on Wi-Fi and on mobile data (`StreamQuality`, JSON).
        StreamQuality = "stream_quality",
        /// Which shuffler `r` (and every client's shuffle button) turns on (`Algorithm`, a
        /// string; owner, 2026-12-11: the algorithm is a setting, the key only toggles).
        ShuffleAlgorithm = "shuffle_algorithm",
        /// Bring the playlists ListenBrainz makes for the user (DISCOVERY.md §12).
        LbWeeklies = "lb_weeklies",
        /// Loving a streamed song also fetches its file into the library (DISCOVERY.md §7).
        LikeOwns = "like_owns",
    }
}

/// Every setting of one user, defaults filled in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UserSettings {
    pub show_hidden: bool,
    /// Overridden per device (`device_setting`).
    pub stream_quality: crate::quality::StreamQuality,
    /// The shuffler a client turns on (spread unless the user picked another).
    pub shuffle_algorithm: crate::shuffle::Algorithm,
    pub lb_weeklies: bool,
    /// Only counts for those who may curate: the files are everybody's.
    pub like_owns: bool,
}

impl UserSettings {
    /// Which rows library reads return for this user.
    pub const fn hidden_rows(self) -> HiddenRows {
        if self.show_hidden { HiddenRows::Include } else { HiddenRows::Exclude }
    }
}

/// A change to some settings: `None` leaves a setting as it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SettingsPatch {
    pub show_hidden: Option<bool>,
    pub stream_quality: Option<crate::quality::StreamQuality>,
    pub shuffle_algorithm: Option<crate::shuffle::Algorithm>,
    pub lb_weeklies: Option<bool>,
    pub like_owns: Option<bool>,
}

crate::wire_enum! {
    /// A server setting's key (`server_setting.key`; checked by the program, not the schema).
    pub enum ServerSettingKey {
        /// Seconds between outbox passes (listens due for ListenBrainz/Last.fm).
        OutboxIntervalSecs = "outbox_interval_secs",
        /// Seconds between playlist file syncs; 0 turns the mirror off.
        PlaylistSyncSecs = "playlist_sync_secs",
        /// The folder the playlist file mirror writes to (REFACTOR-library-dirs.md); unset is
        /// `Playlists/` in the first library directory.
        PlaylistDir = "playlist_dir",
        /// Read-only library mode ([`LibraryWrites`], stored as a flag): chorus writes nothing
        /// under a library directory (design/SETTINGS.md §Read-only library).
        LibraryReadOnly = "library_read_only",
        /// Import the playlist files found in each library directory after a scan, as the
        /// oldest enabled admin's (design/SETTINGS.md §Read-only library).
        PlaylistImportAtScan = "playlist_import_at_scan",
        /// GB of songs played from providers kept on the server; 0 keeps none (DISCOVERY.md §7).
        StreamCacheGb = "stream_cache_gb",
    }
}

/// Whether chorus may write under the library directories. The one gate every library writer
/// passes is `chorus_services::library_writes::permit`, which reads this setting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LibraryWrites {
    /// The playlist file mirror (and, later, the organiser's tag writes and moves) may write.
    #[default]
    Allowed,
    /// Nothing is written under a library directory; scans and playlist imports still read.
    ReadOnly,
}

impl LibraryWrites {
    /// From the stored `library_read_only` flag.
    pub const fn from_read_only(read_only: bool) -> Self {
        if read_only { Self::ReadOnly } else { Self::Allowed }
    }

    pub const fn is_read_only(self) -> bool {
        matches!(self, Self::ReadOnly)
    }
}

crate::wire_enum! {
    /// What holds a server setting at one value while it lasts: a `chorusd serve` flag. A locked
    /// setting refuses every change away from that value (the admin API answers 409; `chorusd
    /// settings set` and undo refuse too); only a start without the flag lifts the lock (owner,
    /// session 012: "only a restart without the flag turns it off"). Stored in
    /// `server_setting_lock`, rewritten at every start.
    pub enum SettingLock {
        /// `--read-only-library`: `library_read_only` stays on.
        ReadOnlyLibraryFlag = "read_only_library_flag",
    }
}

impl SettingLock {
    /// The setting it holds.
    pub const fn key(self) -> ServerSettingKey {
        match self {
            Self::ReadOnlyLibraryFlag => ServerSettingKey::LibraryReadOnly,
        }
    }

    /// The command-line flag that holds it, as an admin types it.
    pub const fn flag(self) -> &'static str {
        match self {
            Self::ReadOnlyLibraryFlag => "--read-only-library",
        }
    }

    /// Whether `settings` keep the value this lock holds.
    pub const fn holds(self, settings: &ServerSettings) -> bool {
        match self {
            Self::ReadOnlyLibraryFlag => settings.library_writes.is_read_only(),
        }
    }

    /// Why a change is refused, naming the setting and the flag.
    pub fn refusal(self) -> String {
        format!(
            "{} is locked by the server flag {}: restart chorusd without the flag to change it",
            self.key(),
            self.flag()
        )
    }
}

/// One server setting's value, as stored (`server_setting.value`, JSON) and journaled:
/// a flag, a number, or an optional path (`null` = unset).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(untagged)]
pub enum SettingValue {
    Flag(bool),
    Number(u32),
    Path(Option<String>),
}

impl std::fmt::Display for SettingValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Flag(b) => write!(f, "{b}"),
            Self::Number(n) => write!(f, "{n}"),
            Self::Path(Some(p)) => f.write_str(p),
            Self::Path(None) => f.write_str("(unset)"),
        }
    }
}

/// What kind of value a key takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ValueKind {
    Flag,
    Number,
    Path,
}

impl ServerSettingKey {
    const fn kind(self) -> ValueKind {
        match self {
            Self::OutboxIntervalSecs | Self::PlaylistSyncSecs | Self::StreamCacheGb => ValueKind::Number,
            Self::PlaylistDir => ValueKind::Path,
            Self::LibraryReadOnly | Self::PlaylistImportAtScan => ValueKind::Flag,
        }
    }

    /// The refusal of a value of the wrong kind for this key.
    const fn wrong_kind(self) -> BadSetting {
        match self.kind() {
            ValueKind::Flag => BadSetting::NotAFlag(self),
            ValueKind::Number => BadSetting::NotANumber(self),
            ValueKind::Path => BadSetting::NotAPath(self),
        }
    }
}

impl SettingValue {
    /// A value typed on a command line for `key`: a flag (`true`/`false`, `on`/`off`), a
    /// number, or a path (`none` unsets it).
    ///
    /// # Errors
    /// Text that isn't a flag or a number for such a key.
    pub fn parse_for(key: ServerSettingKey, text: &str) -> Result<Self, BadSetting> {
        match key.kind() {
            ValueKind::Flag => match text.to_ascii_lowercase().as_str() {
                "true" | "on" | "yes" | "1" => Ok(Self::Flag(true)),
                "false" | "off" | "no" | "0" => Ok(Self::Flag(false)),
                _ => Err(BadSetting::NotAFlag(key)),
            },
            ValueKind::Number => text.parse().map(Self::Number).map_err(|_| BadSetting::NotANumber(key)),
            ValueKind::Path => Ok(Self::Path(Some(text).filter(|t| !t.is_empty() && *t != "none").map(str::to_owned))),
        }
    }
}

/// Why a server setting can't take a value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BadSetting {
    #[error("{0} takes true or false")]
    NotAFlag(ServerSettingKey),
    #[error("{0} takes a number")]
    NotANumber(ServerSettingKey),
    #[error("{0} takes a path or null")]
    NotAPath(ServerSettingKey),
    #[error("{0}")]
    OutOfRange(&'static str),
}

/// The server's runtime settings (admin-edited, journaled, applied live). The CLI's values seed
/// them on first start; the database wins after that (except `--read-only-library`, which
/// forces read-only on at every start).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerSettings {
    pub outbox_interval_secs: u32,
    pub playlist_sync_secs: u32,
    /// Absolute; `None` = `Playlists/` in the first library directory.
    pub playlist_dir: Option<String>,
    pub library_writes: LibraryWrites,
    /// Import the library's playlist files after each scan (on by default, as Navidrome's
    /// `AutoImportPlaylists`).
    pub playlist_import_at_scan: bool,
    /// 0 keeps no streams. Songs people keep are not counted.
    pub stream_cache_gb: u32,
}

impl Default for ServerSettings {
    fn default() -> Self {
        Self {
            outbox_interval_secs: 30,
            playlist_sync_secs: 60,
            playlist_dir: None,
            library_writes: LibraryWrites::Allowed,
            playlist_import_at_scan: true,
            stream_cache_gb: 25,
        }
    }
}

impl ServerSettings {
    /// Every setting as (key, value), for seeding and journaling.
    pub fn entries(&self) -> [(ServerSettingKey, SettingValue); 6] {
        [
            (ServerSettingKey::OutboxIntervalSecs, SettingValue::Number(self.outbox_interval_secs)),
            (ServerSettingKey::PlaylistSyncSecs, SettingValue::Number(self.playlist_sync_secs)),
            (ServerSettingKey::PlaylistDir, SettingValue::Path(self.playlist_dir.clone())),
            (ServerSettingKey::LibraryReadOnly, SettingValue::Flag(self.library_writes.is_read_only())),
            (ServerSettingKey::PlaylistImportAtScan, SettingValue::Flag(self.playlist_import_at_scan)),
            (ServerSettingKey::StreamCacheGb, SettingValue::Number(self.stream_cache_gb)),
        ]
    }

    /// Set one value by key.
    ///
    /// # Errors
    /// A value of the wrong kind for `key`.
    pub fn set(&mut self, key: ServerSettingKey, value: SettingValue) -> Result<(), BadSetting> {
        match (key, value) {
            (ServerSettingKey::OutboxIntervalSecs, SettingValue::Number(n)) => self.outbox_interval_secs = n,
            (ServerSettingKey::PlaylistSyncSecs, SettingValue::Number(n)) => self.playlist_sync_secs = n,
            (ServerSettingKey::PlaylistDir, SettingValue::Path(p)) => self.playlist_dir = p,
            (ServerSettingKey::LibraryReadOnly, SettingValue::Flag(b)) => {
                self.library_writes = LibraryWrites::from_read_only(b);
            }
            (ServerSettingKey::PlaylistImportAtScan, SettingValue::Flag(b)) => self.playlist_import_at_scan = b,
            (ServerSettingKey::StreamCacheGb, SettingValue::Number(n)) => self.stream_cache_gb = n,
            (k, _) => return Err(k.wrong_kind()),
        }
        Ok(())
    }

    /// A value out of range (`None`: fine). Whether `playlist_dir` exists is the caller's to check.
    pub fn invalid(&self) -> Option<&'static str> {
        if !(1..=3600).contains(&self.outbox_interval_secs) {
            return Some("outbox_interval_secs is 1..=3600");
        }
        if self.playlist_sync_secs > 86_400 {
            return Some("playlist_sync_secs is 0..=86400 (0 = off)");
        }
        if self.stream_cache_gb > 100_000 {
            return Some("stream_cache_gb is 0..=100000 (0 = keep none)");
        }
        if let Some(d) = &self.playlist_dir
            && (!d.starts_with('/') || d.len() < 2)
        {
            return Some("playlist_dir is an absolute path, or null");
        }
        None
    }
}

/// A change to some server settings: `None` leaves a setting as it is; `playlist_dir:
/// Some(None)` unsets it. Every key has a field, so the admin page can set any of them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerSettingsPatch {
    pub outbox_interval_secs: Option<u32>,
    pub playlist_sync_secs: Option<u32>,
    pub playlist_dir: Option<Option<String>>,
    pub library_writes: Option<LibraryWrites>,
    pub playlist_import_at_scan: Option<bool>,
    pub stream_cache_gb: Option<u32>,
}

impl ServerSettingsPatch {
    /// A patch of one setting.
    ///
    /// # Errors
    /// A value of the wrong kind for `key`.
    pub fn one(key: ServerSettingKey, value: SettingValue) -> Result<Self, BadSetting> {
        let mut p = Self::default();
        match (key, value) {
            (ServerSettingKey::OutboxIntervalSecs, SettingValue::Number(n)) => p.outbox_interval_secs = Some(n),
            (ServerSettingKey::PlaylistSyncSecs, SettingValue::Number(n)) => p.playlist_sync_secs = Some(n),
            (ServerSettingKey::PlaylistDir, SettingValue::Path(d)) => p.playlist_dir = Some(d),
            (ServerSettingKey::LibraryReadOnly, SettingValue::Flag(b)) => {
                p.library_writes = Some(LibraryWrites::from_read_only(b));
            }
            (ServerSettingKey::PlaylistImportAtScan, SettingValue::Flag(b)) => p.playlist_import_at_scan = Some(b),
            (ServerSettingKey::StreamCacheGb, SettingValue::Number(n)) => p.stream_cache_gb = Some(n),
            (k, _) => return Err(k.wrong_kind()),
        }
        Ok(p)
    }

    /// Apply to `settings`.
    ///
    /// # Errors
    /// Never today (every field has its kind); kept fallible like [`ServerSettings::set`].
    pub fn apply(self, settings: &mut ServerSettings) -> Result<(), BadSetting> {
        for (key, value) in self.entries() {
            if let Some(v) = value {
                settings.set(key, v)?;
            }
        }
        Ok(())
    }

    pub fn entries(self) -> [(ServerSettingKey, Option<SettingValue>); 6] {
        [
            (ServerSettingKey::OutboxIntervalSecs, self.outbox_interval_secs.map(SettingValue::Number)),
            (ServerSettingKey::PlaylistSyncSecs, self.playlist_sync_secs.map(SettingValue::Number)),
            (ServerSettingKey::PlaylistDir, self.playlist_dir.map(SettingValue::Path)),
            (ServerSettingKey::LibraryReadOnly, self.library_writes.map(|w| SettingValue::Flag(w.is_read_only()))),
            (ServerSettingKey::PlaylistImportAtScan, self.playlist_import_at_scan.map(SettingValue::Flag)),
            (ServerSettingKey::StreamCacheGb, self.stream_cache_gb.map(SettingValue::Number)),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_read_only_flag_lock_holds_read_only_and_names_the_flag() {
        let lock = SettingLock::ReadOnlyLibraryFlag;
        assert_eq!(lock.key(), ServerSettingKey::LibraryReadOnly);
        let mut s = ServerSettings::default();
        assert!(!lock.holds(&s), "writable breaks the lock");
        s.library_writes = LibraryWrites::ReadOnly;
        assert!(lock.holds(&s));
        assert!(lock.refusal().contains("--read-only-library") && lock.refusal().contains("library_read_only"));
        assert_eq!(SettingLock::parse("read_only_library_flag"), Some(lock));
    }

    #[test]
    fn a_flag_round_trips_through_json_and_the_command_line() {
        for (text, b) in [("true", true), ("off", false), ("YES", true), ("0", false)] {
            assert_eq!(SettingValue::parse_for(ServerSettingKey::LibraryReadOnly, text), Ok(SettingValue::Flag(b)));
        }
        assert_eq!(
            SettingValue::parse_for(ServerSettingKey::LibraryReadOnly, "maybe"),
            Err(BadSetting::NotAFlag(ServerSettingKey::LibraryReadOnly))
        );
        // Untagged: a stored `true` reads back as a flag, `null` still as an unset path.
        let back: SettingValue = serde_json::from_str("true").unwrap();
        assert_eq!(back, SettingValue::Flag(true));
        let unset: SettingValue = serde_json::from_str("null").unwrap();
        assert_eq!(unset, SettingValue::Path(None));
        let n: SettingValue = serde_json::from_str("60").unwrap();
        assert_eq!(n, SettingValue::Number(60));
    }

    #[test]
    fn read_only_is_a_typed_setting_and_off_by_default() {
        let mut s = ServerSettings::default();
        assert_eq!(s.library_writes, LibraryWrites::Allowed);
        assert!(s.playlist_import_at_scan);
        s.set(ServerSettingKey::LibraryReadOnly, SettingValue::Flag(true)).unwrap();
        assert!(s.library_writes.is_read_only());
        assert_eq!(
            s.set(ServerSettingKey::LibraryReadOnly, SettingValue::Number(1)),
            Err(BadSetting::NotAFlag(ServerSettingKey::LibraryReadOnly))
        );
        assert_eq!(
            s.set(ServerSettingKey::PlaylistSyncSecs, SettingValue::Flag(true)),
            Err(BadSetting::NotANumber(ServerSettingKey::PlaylistSyncSecs))
        );
        // The patch carries both flags, so the admin page sets them like any other key.
        let mut patched = ServerSettings::default();
        for (key, value) in [
            (ServerSettingKey::LibraryReadOnly, SettingValue::Flag(true)),
            (ServerSettingKey::PlaylistImportAtScan, SettingValue::Flag(false)),
        ] {
            ServerSettingsPatch::one(key, value).unwrap().apply(&mut patched).unwrap();
        }
        assert!(patched.library_writes.is_read_only() && !patched.playlist_import_at_scan, "{patched:?}");
        assert_eq!(
            ServerSettingsPatch::one(ServerSettingKey::PlaylistImportAtScan, SettingValue::Number(1)),
            Err(BadSetting::NotAFlag(ServerSettingKey::PlaylistImportAtScan))
        );
    }
}
