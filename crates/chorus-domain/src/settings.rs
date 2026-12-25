//! Settings in the database (design/SETTINGS.md). A user's own settings: typed here, stored one row per key in
//! `user_setting` (a missing row is the default), mirrored to every device of the user.

use crate::catalog::HiddenRows;
use crate::download::DownloadFormat;
use crate::naming::{NamePattern, PatternError};
use crate::path_rules::{PathRuleSet, PathRules, RuleError, RuleSetError};
use crate::review::Reviewers;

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
        /// When the last song of the queue starts, more like it follow (CONNECT.md).
        KeepPlaying = "keep_playing",
        /// Whose songs come first among the songs to try ([`WhoseSongs`], a string).
        SongsToTry = "songs_to_try",
        /// The magazines whose praised albums are suggested ([`Reviewers`], a list of names).
        Reviewers = "reviewers",
    }
}

crate::wire_enum! {
    /// Whose songs come first among the songs to try (DISCOVERY.md §11): the control between familiar and new.
    #[derive(Default)]
    pub enum WhoseSongs {
        /// As they were proposed.
        #[default]
        Both = "both",
        /// By artists the user plays, then the others.
        Familiar = "familiar",
        /// By artists they don't know yet, then the others.
        New = "new",
    }
}

/// Every setting of one user, defaults filled in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "independent switches, as the page shows them")]
pub struct UserSettings {
    pub show_hidden: bool,
    /// Overridden per device (`device_setting`).
    pub stream_quality: crate::quality::StreamQuality,
    /// The shuffler a client turns on (spread unless the user picked another).
    pub shuffle_algorithm: crate::shuffle::Algorithm,
    pub lb_weeklies: bool,
    /// Only counts for those who may curate: the files are everybody's.
    pub like_owns: bool,
    /// Similar songs are added when the queue reaches its last one.
    pub keep_playing: bool,
    pub songs_to_try: WhoseSongs,
    /// Nobody is asked for reviews until somebody chooses.
    pub reviewers: Reviewers,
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
    pub keep_playing: Option<bool>,
    pub songs_to_try: Option<WhoseSongs>,
    pub reviewers: Option<Reviewers>,
}

crate::wire_enum! {
    /// A server setting's key (`server_setting.key`; checked by the program, not the schema).
    pub enum ServerSettingKey {
        /// Seconds between outbox passes (listens due for ListenBrainz/Last.fm).
        OutboxIntervalSecs = "outbox_interval_secs",
        /// Write each playlist as a file when it changes, and read edits made to those files back.
        PlaylistFiles = "playlist_files",
        /// Seconds between the passes over every playlist file, which read outside edits back.
        PlaylistSyncSecs = "playlist_sync_secs",
        /// The folder the playlist file mirror writes to; unset is
        /// `Playlists/` in the first folder of each member's own library.
        PlaylistDir = "playlist_dir",
        /// Read-only library mode ([`LibraryWrites`], stored as a flag): chorus writes nothing
        /// under a library directory (design/SETTINGS.md §Read-only library).
        LibraryReadOnly = "library_read_only",
        /// Import the playlist files found in each library directory after a scan, as the
        /// oldest enabled admin's (design/SETTINGS.md §Read-only library).
        PlaylistImportAtScan = "playlist_import_at_scan",
        /// GB of songs played from providers kept on the server; 0 keeps none (DISCOVERY.md §7).
        StreamCacheGb = "stream_cache_gb",
        /// MiB of songs converted for a listener kept on the server.
        TranscodeCacheMib = "transcode_cache_mib",
        /// MiB of covers kept in the sizes they are shown in.
        ArtCacheMib = "art_cache_mib",
        /// Hours after the last scan until the library is scanned by itself; 0 never does.
        ScanEveryHours = "scan_every_hours",
        /// The folder downloads go into, inside a library directory; unset is the first library
        /// directory itself (DISCOVERY.md §7).
        DownloadDir = "download_dir",
        /// Where in it a download goes ([`NamePattern`]); unset is [`crate::download::DEFAULT_PATTERN`].
        DownloadPattern = "download_pattern",
        /// What a download is made as ([`DownloadFormat`]).
        DownloadFormat = "download_format",
        /// Ask LRCLIB for the lyrics of songs whose files have none (LYRICS.md); `--lrclib false`
        /// turns it off whatever this says.
        LyricsLookup = "lyrics_lookup",
        /// Ask the Cover Art Archive for covers nothing here has (COVER-ART.md); `--cover-art-archive false`
        /// turns it off whatever this says.
        CoverLookup = "cover_lookup",
        /// Read who took part in the library's albums out of Discogs' public file, once a month (METADATA.md §9.4).
        PeopleLookup = "people_lookup",
        /// Invidious sites a YouTube song is asked of when YouTube refuses this server, in this order, one per line;
        /// unset is none (DISCOVERY.md §4).
        InvidiousSites = "invidious_sites",
        /// Read what the music magazines praise that somebody chose (DISCOVERY.md §11).
        MagazineLookup = "magazine_lookup",
        /// Where the library's files belong ([`PathRules`]), for the reorganiser a person starts;
        /// unset is [`crate::path_rules::DEFAULT_RULES`].
        PathRules = "path_rules",
        /// Rules kept under a name ([`PathRuleSet`]), to be taken up again.
        PathRuleSets = "path_rule_sets",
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
/// a flag, a number, an optional text (`null` = unset): a path, a name pattern or a choice, or
/// named sets of rules, by key.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(untagged)]
pub enum SettingValue {
    Flag(bool),
    Number(u32),
    Text(Option<String>),
    Sets(Vec<PathRuleSet>),
}

impl std::fmt::Display for SettingValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Flag(b) => write!(f, "{b}"),
            Self::Number(n) => write!(f, "{n}"),
            Self::Text(Some(p)) => f.write_str(p),
            Self::Text(None) => f.write_str("(unset)"),
            Self::Sets(sets) if sets.is_empty() => f.write_str("(none)"),
            Self::Sets(sets) => f.write_str(&sets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", ")),
        }
    }
}

/// What kind of value a key takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ValueKind {
    Flag,
    Number,
    /// An absolute folder on the server.
    Path,
    /// A [`NamePattern`].
    Pattern,
    /// One of a [`crate::wire_enum!`]'s names.
    Choice,
    /// Addresses, one per line.
    Addresses,
    /// [`PathRules`].
    Rules,
    /// [`PathRuleSet`]s.
    Sets,
}

impl ServerSettingKey {
    const fn kind(self) -> ValueKind {
        match self {
            Self::OutboxIntervalSecs
            | Self::PlaylistSyncSecs
            | Self::StreamCacheGb
            | Self::TranscodeCacheMib
            | Self::ArtCacheMib
            | Self::ScanEveryHours => ValueKind::Number,
            Self::PlaylistDir | Self::DownloadDir => ValueKind::Path,
            Self::LibraryReadOnly
            | Self::PlaylistFiles
            | Self::PlaylistImportAtScan
            | Self::LyricsLookup
            | Self::CoverLookup
            | Self::PeopleLookup
            | Self::MagazineLookup => ValueKind::Flag,
            Self::DownloadPattern => ValueKind::Pattern,
            Self::DownloadFormat => ValueKind::Choice,
            Self::InvidiousSites => ValueKind::Addresses,
            Self::PathRules => ValueKind::Rules,
            Self::PathRuleSets => ValueKind::Sets,
        }
    }

    /// The key holds a folder on the server, which has to exist when it is set.
    pub const fn is_folder(self) -> bool {
        matches!(self.kind(), ValueKind::Path)
    }

    /// The refusal of a value of the wrong kind for this key.
    const fn wrong_kind(self) -> BadSetting {
        match self.kind() {
            ValueKind::Flag => BadSetting::NotAFlag(self),
            ValueKind::Number => BadSetting::NotANumber(self),
            ValueKind::Path => BadSetting::NotAPath(self),
            ValueKind::Pattern | ValueKind::Choice | ValueKind::Addresses | ValueKind::Rules => {
                BadSetting::NotText(self)
            }
            ValueKind::Sets => BadSetting::NotSets(self),
        }
    }
}

impl SettingValue {
    /// A value typed on a command line for `key`: a flag (`true`/`false`, `on`/`off`), a
    /// number, or a text (`none` unsets it).
    ///
    /// # Errors
    /// Text that isn't a flag or a number for such a key; sets of rules, which are kept in the web app.
    pub fn parse_for(key: ServerSettingKey, text: &str) -> Result<Self, BadSetting> {
        match key.kind() {
            ValueKind::Flag => match text.to_ascii_lowercase().as_str() {
                "true" | "on" | "yes" | "1" => Ok(Self::Flag(true)),
                "false" | "off" | "no" | "0" => Ok(Self::Flag(false)),
                _ => Err(BadSetting::NotAFlag(key)),
            },
            ValueKind::Sets => Err(BadSetting::NotSets(key)),
            ValueKind::Number => text.parse().map(Self::Number).map_err(|_| BadSetting::NotANumber(key)),
            ValueKind::Path | ValueKind::Pattern | ValueKind::Choice | ValueKind::Addresses | ValueKind::Rules => {
                Ok(Self::Text(Some(text).filter(|t| !t.is_empty() && *t != "none").map(str::to_owned)))
            }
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
    #[error("{0} takes a text or null")]
    NotText(ServerSettingKey),
    #[error("download_pattern: {0}")]
    Pattern(PatternError),
    #[error("path_rules: {0}")]
    Rules(RuleError),
    #[error("{0} takes a list of named rules: change it in the web app, under Tidy up, Files")]
    NotSets(ServerSettingKey),
    #[error("path_rule_sets: {0}")]
    RuleSets(RuleSetError),
    #[error("{key} takes one of {choices}")]
    NotAChoice { key: ServerSettingKey, choices: String },
    #[error("{0}")]
    OutOfRange(&'static str),
}

/// The server's runtime settings (admin-edited, journaled, applied live). The CLI's values seed
/// them on first start; the database wins after that (except `--read-only-library`, which
/// forces read-only on at every start).
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "independent settings, each a switch of its own")]
pub struct ServerSettings {
    pub outbox_interval_secs: u32,
    pub playlist_files: bool,
    pub playlist_sync_secs: u32,
    /// Absolute; `None` = `Playlists/` in the first folder of each member's own library.
    pub playlist_dir: Option<String>,
    pub library_writes: LibraryWrites,
    /// Import the library's playlist files after each scan (on by default, as Navidrome's
    /// `AutoImportPlaylists`).
    pub playlist_import_at_scan: bool,
    /// 0 keeps no streams. Songs people keep are not counted.
    pub stream_cache_gb: u32,
    pub transcode_cache_mib: u32,
    pub art_cache_mib: u32,
    /// 0: only when files change, somebody asks, or the server starts with `--scan`.
    pub scan_every_hours: u32,
    /// Absolute, inside a library directory; `None` = the first library directory.
    pub download_dir: Option<String>,
    /// `None` = [`crate::download::DEFAULT_PATTERN`].
    pub download_pattern: Option<NamePattern>,
    pub download_format: DownloadFormat,
    /// Artist, title, album and length of songs without lyrics go to LRCLIB.
    pub lyrics_lookup: bool,
    /// MusicBrainz ids of albums without a cover go to the Cover Art Archive.
    pub cover_lookup: bool,
    /// Some 11 GB are read each month, and nothing is sent.
    pub people_lookup: bool,
    /// One address per line, in the order to ask them.
    pub invidious_sites: Option<String>,
    /// Nobody is asked while nobody chose a magazine.
    pub magazine_lookup: bool,
    /// `None` = [`PathRules::default`].
    pub path_rules: Option<PathRules>,
    /// Checked ones.
    pub path_rule_sets: Vec<PathRuleSet>,
}

/// 100 TB: more is a slip of the finger.
const MOST_CACHE_MIB: u32 = 100_000_000;

impl Default for ServerSettings {
    fn default() -> Self {
        Self {
            outbox_interval_secs: 30,
            playlist_files: true,
            playlist_sync_secs: 60,
            playlist_dir: None,
            library_writes: LibraryWrites::Allowed,
            playlist_import_at_scan: true,
            stream_cache_gb: 25,
            transcode_cache_mib: 2048,
            art_cache_mib: 512,
            scan_every_hours: 0,
            download_dir: None,
            download_pattern: None,
            download_format: DownloadFormat::Original,
            lyrics_lookup: true,
            cover_lookup: true,
            people_lookup: false,
            invidious_sites: None,
            magazine_lookup: true,
            path_rules: None,
            path_rule_sets: Vec::new(),
        }
    }
}

/// The words of `text`, however they were separated, one per line, each once (`None`: there are none).
fn one_a_line(text: Option<String>) -> Option<String> {
    let mut out: Vec<&str> = Vec::new();
    let text = text?;
    for word in text.split([',', ' ', '\t', '\r', '\n']).filter(|w| !w.is_empty()) {
        if !out.contains(&word) {
            out.push(word);
        }
    }
    Some(out.join("\n")).filter(|t| !t.is_empty())
}

/// A download pattern from its stored text.
fn pattern(text: Option<String>) -> Result<Option<NamePattern>, BadSetting> {
    text.map(|t| NamePattern::parse(&t)).transpose().map_err(BadSetting::Pattern)
}

/// A download format from its stored name (`None`: the default).
fn format(text: Option<&str>) -> Result<DownloadFormat, BadSetting> {
    text.map_or(Ok(DownloadFormat::default()), |t| {
        DownloadFormat::parse(t).ok_or_else(|| BadSetting::NotAChoice {
            key: ServerSettingKey::DownloadFormat,
            choices: DownloadFormat::ALL.iter().map(|f| f.as_str()).collect::<Vec<_>>().join(", "),
        })
    })
}

impl ServerSettings {
    /// Every setting as (key, value), for seeding and journaling.
    pub fn entries(&self) -> [(ServerSettingKey, SettingValue); 20] {
        [
            (ServerSettingKey::OutboxIntervalSecs, SettingValue::Number(self.outbox_interval_secs)),
            (ServerSettingKey::PlaylistFiles, SettingValue::Flag(self.playlist_files)),
            (ServerSettingKey::PlaylistSyncSecs, SettingValue::Number(self.playlist_sync_secs)),
            (ServerSettingKey::PlaylistDir, SettingValue::Text(self.playlist_dir.clone())),
            (ServerSettingKey::LibraryReadOnly, SettingValue::Flag(self.library_writes.is_read_only())),
            (ServerSettingKey::PlaylistImportAtScan, SettingValue::Flag(self.playlist_import_at_scan)),
            (ServerSettingKey::StreamCacheGb, SettingValue::Number(self.stream_cache_gb)),
            (ServerSettingKey::TranscodeCacheMib, SettingValue::Number(self.transcode_cache_mib)),
            (ServerSettingKey::ArtCacheMib, SettingValue::Number(self.art_cache_mib)),
            (ServerSettingKey::ScanEveryHours, SettingValue::Number(self.scan_every_hours)),
            (ServerSettingKey::DownloadDir, SettingValue::Text(self.download_dir.clone())),
            (
                ServerSettingKey::DownloadPattern,
                SettingValue::Text(self.download_pattern.as_ref().map(|p| p.as_str().to_owned())),
            ),
            (ServerSettingKey::DownloadFormat, SettingValue::Text(Some(self.download_format.as_str().to_owned()))),
            (ServerSettingKey::LyricsLookup, SettingValue::Flag(self.lyrics_lookup)),
            (ServerSettingKey::CoverLookup, SettingValue::Flag(self.cover_lookup)),
            (ServerSettingKey::PeopleLookup, SettingValue::Flag(self.people_lookup)),
            (ServerSettingKey::InvidiousSites, SettingValue::Text(self.invidious_sites.clone())),
            (ServerSettingKey::MagazineLookup, SettingValue::Flag(self.magazine_lookup)),
            (ServerSettingKey::PathRules, SettingValue::Text(self.path_rules.as_ref().map(|r| r.as_str().to_owned()))),
            (ServerSettingKey::PathRuleSets, SettingValue::Sets(self.path_rule_sets.clone())),
        ]
    }

    /// The pattern downloads are placed by.
    pub fn download_pattern(&self) -> NamePattern {
        self.download_pattern.clone().unwrap_or_else(|| {
            NamePattern::parse(crate::download::DEFAULT_PATTERN)
                .unwrap_or_else(|e| unreachable!("the default pattern is checked by a test: {e}"))
        })
    }

    /// Where a key's number is kept (`None`: it holds no number).
    const fn number(&mut self, key: ServerSettingKey) -> Option<&mut u32> {
        Some(match key {
            ServerSettingKey::OutboxIntervalSecs => &mut self.outbox_interval_secs,
            ServerSettingKey::PlaylistSyncSecs => &mut self.playlist_sync_secs,
            ServerSettingKey::StreamCacheGb => &mut self.stream_cache_gb,
            ServerSettingKey::TranscodeCacheMib => &mut self.transcode_cache_mib,
            ServerSettingKey::ArtCacheMib => &mut self.art_cache_mib,
            ServerSettingKey::ScanEveryHours => &mut self.scan_every_hours,
            _ => return None,
        })
    }

    /// Where a key's flag is kept (`None`: it holds none, or not as a flag).
    const fn flag(&mut self, key: ServerSettingKey) -> Option<&mut bool> {
        Some(match key {
            ServerSettingKey::PlaylistFiles => &mut self.playlist_files,
            ServerSettingKey::PlaylistImportAtScan => &mut self.playlist_import_at_scan,
            ServerSettingKey::LyricsLookup => &mut self.lyrics_lookup,
            ServerSettingKey::CoverLookup => &mut self.cover_lookup,
            ServerSettingKey::PeopleLookup => &mut self.people_lookup,
            ServerSettingKey::MagazineLookup => &mut self.magazine_lookup,
            _ => return None,
        })
    }

    /// Set one value by key.
    ///
    /// # Errors
    /// A value of the wrong kind for `key`.
    pub fn set(&mut self, key: ServerSettingKey, value: SettingValue) -> Result<(), BadSetting> {
        match (key, value) {
            (k, SettingValue::Number(n)) => *self.number(k).ok_or(k.wrong_kind())? = n,
            (ServerSettingKey::PlaylistDir, SettingValue::Text(p)) => self.playlist_dir = p,
            (ServerSettingKey::LibraryReadOnly, SettingValue::Flag(b)) => {
                self.library_writes = LibraryWrites::from_read_only(b);
            }
            (k, SettingValue::Flag(b)) => *self.flag(k).ok_or(k.wrong_kind())? = b,
            (ServerSettingKey::DownloadDir, SettingValue::Text(p)) => self.download_dir = p,
            (ServerSettingKey::DownloadPattern, SettingValue::Text(t)) => self.download_pattern = pattern(t)?,
            (ServerSettingKey::DownloadFormat, SettingValue::Text(t)) => self.download_format = format(t.as_deref())?,
            (ServerSettingKey::InvidiousSites, SettingValue::Text(t)) => self.invidious_sites = one_a_line(t),
            (ServerSettingKey::PathRules, SettingValue::Text(t)) => {
                self.path_rules = t.map(|t| PathRules::parse(&t)).transpose().map_err(BadSetting::Rules)?;
            }
            (ServerSettingKey::PathRuleSets, SettingValue::Sets(s)) => {
                self.path_rule_sets = PathRuleSet::checked(s).map_err(BadSetting::RuleSets)?;
            }
            (k, _) => return Err(k.wrong_kind()),
        }
        Ok(())
    }

    /// A value out of range (`None`: fine). Whether `playlist_dir` exists is the caller's to check.
    pub fn invalid(&self) -> Option<&'static str> {
        if !(1..=3600).contains(&self.outbox_interval_secs) {
            return Some("outbox_interval_secs is 1..=3600");
        }
        if !(1..=86_400).contains(&self.playlist_sync_secs) {
            return Some("playlist_sync_secs is 1..=86400 (playlist_files turns the files off)");
        }
        if self.stream_cache_gb > 100_000 {
            return Some("stream_cache_gb is 0..=100000 (0 = keep none)");
        }
        if self.transcode_cache_mib.max(self.art_cache_mib) > MOST_CACHE_MIB {
            return Some("transcode_cache_mib and art_cache_mib are 0..=100000000");
        }
        if self.scan_every_hours > 8760 {
            return Some("scan_every_hours is 0..=8760 (0 = never by itself)");
        }
        if let Some(d) = &self.playlist_dir
            && (!d.starts_with('/') || d.len() < 2)
        {
            return Some("playlist_dir is an absolute path, or null");
        }
        if let Some(d) = &self.download_dir
            && (!d.starts_with('/') || d.len() < 2)
        {
            return Some("download_dir is an absolute path, or null");
        }
        None
    }
}

/// A change to some server settings: `None` leaves a setting as it is; `playlist_dir:
/// Some(None)` unsets it (and so for the other optional texts). Every key has a field, so the
/// admin page can set any of them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerSettingsPatch {
    pub outbox_interval_secs: Option<u32>,
    pub playlist_files: Option<bool>,
    pub playlist_sync_secs: Option<u32>,
    pub playlist_dir: Option<Option<String>>,
    pub library_writes: Option<LibraryWrites>,
    pub playlist_import_at_scan: Option<bool>,
    pub stream_cache_gb: Option<u32>,
    pub transcode_cache_mib: Option<u32>,
    pub art_cache_mib: Option<u32>,
    pub scan_every_hours: Option<u32>,
    pub download_dir: Option<Option<String>>,
    /// As typed; checked when it is applied.
    pub download_pattern: Option<Option<String>>,
    pub download_format: Option<DownloadFormat>,
    pub lyrics_lookup: Option<bool>,
    pub cover_lookup: Option<bool>,
    pub people_lookup: Option<bool>,
    pub invidious_sites: Option<Option<String>>,
    pub magazine_lookup: Option<bool>,
    /// As typed; checked when it is applied.
    pub path_rules: Option<Option<String>>,
    /// All of them; checked when it is applied.
    pub path_rule_sets: Option<Vec<PathRuleSet>>,
}

impl ServerSettingsPatch {
    /// Apply to `settings`.
    ///
    /// # Errors
    /// A download pattern that isn't one.
    pub fn apply(self, settings: &mut ServerSettings) -> Result<(), BadSetting> {
        for (key, value) in self.entries() {
            if let Some(v) = value {
                settings.set(key, v)?;
            }
        }
        Ok(())
    }

    pub fn entries(self) -> [(ServerSettingKey, Option<SettingValue>); 20] {
        let format = |f: DownloadFormat| SettingValue::Text(Some(f.as_str().to_owned()));
        [
            (ServerSettingKey::OutboxIntervalSecs, self.outbox_interval_secs.map(SettingValue::Number)),
            (ServerSettingKey::PlaylistFiles, self.playlist_files.map(SettingValue::Flag)),
            (ServerSettingKey::PlaylistSyncSecs, self.playlist_sync_secs.map(SettingValue::Number)),
            (ServerSettingKey::PlaylistDir, self.playlist_dir.map(SettingValue::Text)),
            (ServerSettingKey::LibraryReadOnly, self.library_writes.map(|w| SettingValue::Flag(w.is_read_only()))),
            (ServerSettingKey::PlaylistImportAtScan, self.playlist_import_at_scan.map(SettingValue::Flag)),
            (ServerSettingKey::StreamCacheGb, self.stream_cache_gb.map(SettingValue::Number)),
            (ServerSettingKey::TranscodeCacheMib, self.transcode_cache_mib.map(SettingValue::Number)),
            (ServerSettingKey::ArtCacheMib, self.art_cache_mib.map(SettingValue::Number)),
            (ServerSettingKey::ScanEveryHours, self.scan_every_hours.map(SettingValue::Number)),
            (ServerSettingKey::DownloadDir, self.download_dir.map(SettingValue::Text)),
            (ServerSettingKey::DownloadPattern, self.download_pattern.map(SettingValue::Text)),
            (ServerSettingKey::DownloadFormat, self.download_format.map(format)),
            (ServerSettingKey::LyricsLookup, self.lyrics_lookup.map(SettingValue::Flag)),
            (ServerSettingKey::CoverLookup, self.cover_lookup.map(SettingValue::Flag)),
            (ServerSettingKey::PeopleLookup, self.people_lookup.map(SettingValue::Flag)),
            (ServerSettingKey::InvidiousSites, self.invidious_sites.map(SettingValue::Text)),
            (ServerSettingKey::MagazineLookup, self.magazine_lookup.map(SettingValue::Flag)),
            (ServerSettingKey::PathRules, self.path_rules.map(SettingValue::Text)),
            (ServerSettingKey::PathRuleSets, self.path_rule_sets.map(SettingValue::Sets)),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_kept_one_a_line_in_their_order_and_once() {
        let lines = |t: &str| one_a_line(Some(t.to_owned()));
        assert_eq!(
            lines(" https://b.org, https://a.org\r\nhttps://b.org").as_deref(),
            Some("https://b.org\nhttps://a.org")
        );
        assert_eq!((lines(" ,\n"), one_a_line(None)), (None, None));
    }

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
        assert_eq!(unset, SettingValue::Text(None));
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
        let patch = ServerSettingsPatch {
            library_writes: Some(LibraryWrites::ReadOnly),
            playlist_import_at_scan: Some(false),
            ..ServerSettingsPatch::default()
        };
        patch.apply(&mut patched).unwrap();
        assert!(patched.library_writes.is_read_only() && !patched.playlist_import_at_scan, "{patched:?}");
    }

    #[test]
    fn the_download_settings_check_their_pattern_and_format() {
        let mut s = ServerSettings::default();
        assert_eq!(s.download_pattern().as_str(), crate::download::DEFAULT_PATTERN);
        let mine = "Downloads/{artist}/{title}";
        s.set(ServerSettingKey::DownloadPattern, SettingValue::Text(Some(mine.into()))).unwrap();
        assert_eq!(s.download_pattern().as_str(), mine);
        let bad = s.set(ServerSettingKey::DownloadPattern, SettingValue::Text(Some("{artist}/../{title}".into())));
        assert!(matches!(bad, Err(BadSetting::Pattern(PatternError::DotFolder))), "{bad:?}");
        s.set(ServerSettingKey::DownloadPattern, SettingValue::Text(None)).unwrap();
        assert_eq!(s.download_pattern().as_str(), crate::download::DEFAULT_PATTERN, "unset is the default again");
        s.set(ServerSettingKey::DownloadFormat, SettingValue::Text(Some("opus".into()))).unwrap();
        assert_eq!(s.download_format, DownloadFormat::Opus);
        let wrong = s.set(ServerSettingKey::DownloadFormat, SettingValue::Text(Some("flac".into())));
        assert!(wrong.unwrap_err().to_string().contains("original, opus, m4a, mp3"));
        let set = PathRuleSet { name: "Rips".into(), rules: crate::path_rules::DEFAULT_RULES.into() };
        s.set(ServerSettingKey::PathRuleSets, SettingValue::Sets(vec![set.clone()])).unwrap();
        let stored = serde_json::to_string(&SettingValue::Sets(vec![set.clone()])).unwrap();
        assert_eq!(serde_json::from_str::<SettingValue>(&stored).unwrap(), SettingValue::Sets(vec![set.clone()]));
        assert_eq!(serde_json::from_str::<SettingValue>("[]").unwrap(), SettingValue::Sets(vec![]));
        let twice = s.set(ServerSettingKey::PathRuleSets, SettingValue::Sets(vec![set.clone(), set]));
        assert!(matches!(twice, Err(BadSetting::RuleSets(RuleSetError::Twice(_)))), "{twice:?}");
        assert!(SettingValue::parse_for(ServerSettingKey::PathRuleSets, "Rips").is_err());
        // every key round-trips through its stored value
        let mut back = ServerSettings::default();
        for (key, value) in s.entries() {
            back.set(key, value).unwrap();
        }
        assert_eq!(back, s);
        assert!(ServerSettingKey::DownloadDir.is_folder() && !ServerSettingKey::DownloadPattern.is_folder());
        s.download_dir = Some("music".into());
        assert_eq!(s.invalid(), Some("download_dir is an absolute path, or null"));
    }
}
