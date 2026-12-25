//! A user's own settings, `GET/PATCH /api/me/settings` (design/SETTINGS.md). Mirrored to
//! every device of the user, so they all agree.

use chorus_domain::id::EventUid;
use chorus_domain::path_rules::PathRuleSet;
use chorus_domain::review::Reviewers;
use chorus_domain::settings::{ServerSettingKey, SettingValue, WhoseSongs};

use crate::present;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[expect(clippy::struct_excessive_bools, reason = "independent switches, as the page shows them")]
pub struct UserSettingsDto {
    /// Show hidden songs, albums and artists (those a person hid) in library reads.
    pub show_hidden: bool,
    /// How streams are delivered on Wi-Fi and on mobile data, unless a device overrides it or a
    /// request names its own format or bitrate. Subsonic apps get the mobile preset; a native
    /// request that doesn't say its network gets Wi-Fi's.
    #[serde(default)]
    pub stream_quality: chorus_domain::quality::StreamQuality,
    /// The shuffler a client turns on when the user turns shuffle on (spread by default).
    #[serde(default)]
    pub shuffle_algorithm: chorus_domain::shuffle::Algorithm,
    /// Bring the playlists ListenBrainz makes for the user; weekly ones leave the list after 12 weeks.
    #[serde(default)]
    pub lb_weeklies: bool,
    /// Loving a streamed song also fetches its file into the library. Only for those who may curate.
    #[serde(default)]
    pub like_owns: bool,
    /// When the last song of the queue starts, the server adds more like it.
    #[serde(default)]
    pub keep_playing: bool,
    /// Whose songs come first among the songs to try.
    #[serde(default)]
    pub songs_to_try: WhoseSongs,
    /// The magazines whose praised albums are suggested; none until the user chooses.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(value_type = Vec<chorus_domain::review::Reviewer>))]
    pub reviewers: Reviewers,
}

/// A change to some settings: a field left out stays as it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UserSettingsPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_hidden: Option<bool>,
    /// Both networks' presets (the whole value).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_quality: Option<chorus_domain::quality::StreamQuality>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shuffle_algorithm: Option<chorus_domain::shuffle::Algorithm>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lb_weeklies: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub like_owns: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_playing: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub songs_to_try: Option<WhoseSongs>,
    /// All of them (the whole list). A name the server doesn't know is left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<Vec<chorus_domain::review::Reviewer>>))]
    pub reviewers: Option<Reviewers>,
}

/// The server's runtime settings (`/api/admin/settings`): admin-edited, journaled, applied live.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[expect(clippy::struct_excessive_bools, reason = "independent switches, as the page shows them")]
pub struct ServerSettingsDto {
    /// Seconds between outbox passes (1–3600); a new listen also starts a pass at once.
    pub outbox_interval_secs: u32,
    /// Write each playlist as a file when it changes, and read edits made to those files back
    /// (on by default).
    #[serde(default)]
    pub playlist_files: bool,
    /// Seconds between the passes over every playlist file (1–86400), which read outside edits back.
    pub playlist_sync_secs: u32,
    /// The folder playlist files are written to (absolute, on the server); `null` is
    /// `Playlists/` in the first folder of each member's own library.
    pub playlist_dir: Option<String>,
    /// Read-only library mode: chorus writes nothing under a library directory (the playlist
    /// file mirror pauses; scans and playlist imports still read). `chorusd serve
    /// --read-only-library` turns it on and locks it (see `locked`).
    pub library_read_only: bool,
    /// Import the playlist files found in the library directories after each scan, as the
    /// oldest enabled admin's playlists (on by default).
    pub playlist_import_at_scan: bool,
    /// GB of songs played from providers kept on the server (0–100000; 0 keeps none). Songs somebody
    /// loves or has in a playlist are kept besides.
    #[serde(default)]
    pub stream_cache_gb: u32,
    /// MiB of converted songs kept on the server.
    #[serde(default)]
    pub transcode_cache_mib: u32,
    /// MiB of covers kept in the sizes they are shown in.
    #[serde(default)]
    pub art_cache_mib: u32,
    /// Hours after the last scan until the server scans the library by itself (0–8760; 0 never does).
    #[serde(default)]
    pub scan_every_hours: u32,
    /// The folder songs are downloaded into (absolute, inside a library directory); `null` is the
    /// first library directory.
    #[serde(default)]
    pub download_dir: Option<String>,
    /// Where in it each download goes: a name pattern (TAGS-AND-RENAMER.md §Name patterns);
    /// `null` is `download_pattern_default`.
    #[serde(default)]
    pub download_pattern: Option<String>,
    /// The pattern in force while `download_pattern` is `null`.
    #[serde(default)]
    pub download_pattern_default: String,
    /// What a downloaded song is made as; `original` keeps the stream as it is.
    #[serde(default)]
    pub download_format: chorus_domain::download::DownloadFormat,
    /// Look up the lyrics of songs whose files have none at LRCLIB (their artist, title, album
    /// and length are sent).
    #[serde(default = "crate::catalog::yes")]
    pub lyrics_lookup: bool,
    /// Fetch covers nothing here has: from the Cover Art Archive (the albums' MusicBrainz ids are sent), and for suggestions
    /// from Deezer and Apple too (artist and title are sent).
    #[serde(default = "crate::catalog::yes")]
    pub cover_lookup: bool,
    /// Read who played on, produced and recorded the library's albums out of Discogs' public file, once a month (some
    /// 11 GB are read and not kept; nothing is sent).
    #[serde(default)]
    pub people_lookup: bool,
    /// Invidious sites that a YouTube song is asked of while YouTube refuses this server: one address per line, in the
    /// order to ask them; `null` is none. They see which songs are played or downloaded through them.
    #[serde(default)]
    pub invidious_sites: Option<String>,
    /// Read the review lists of the music magazines somebody chose, once a day (nothing is sent). Off: nobody can choose
    /// one, and nothing they praise is shown.
    #[serde(default = "crate::catalog::yes")]
    pub magazine_lookup: bool,
    /// Where the library's files belong, for the reorganiser (TAGS-AND-RENAMER.md §Path templates);
    /// `null` is the rules chorus comes with (`GET /api/moves/rules`).
    #[serde(default)]
    pub path_rules: Option<String>,
    /// Rules kept under a name; also in `GET /api/moves/rules`.
    #[serde(default)]
    pub path_rule_sets: Vec<PathRuleSet>,
    /// Settings a start flag holds: a change away from their value answers 409 until the
    /// server restarts without the flag. Show them disabled, naming the flag.
    #[serde(default)]
    pub locked: Vec<LockedSettingDto>,
}

/// A setting held by a `chorusd serve` flag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LockedSettingDto {
    pub key: ServerSettingKey,
    pub by: chorus_domain::settings::SettingLock,
    /// The flag as typed on the command line (`--read-only-library`), for display.
    pub flag: String,
}

impl From<chorus_domain::settings::SettingLock> for LockedSettingDto {
    fn from(lock: chorus_domain::settings::SettingLock) -> Self {
        Self { key: lock.key(), by: lock, flag: lock.flag().to_owned() }
    }
}

/// A change to some server settings: a field left out stays as it is; `playlist_dir: null`
/// unsets the playlist folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ServerSettingsPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outbox_interval_secs: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist_files: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist_sync_secs: Option<u32>,
    /// Must be an existing directory on the server.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub playlist_dir: Option<Option<String>>,
    /// Refused (409) while `--read-only-library` locks it on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library_read_only: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist_import_at_scan: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_cache_gb: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcode_cache_mib: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_cache_mib: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scan_every_hours: Option<u32>,
    /// An existing folder inside a library directory; `null` unsets it.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub download_dir: Option<Option<String>>,
    /// Checked (400 with the reason); `null` goes back to the default.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub download_pattern: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download_format: Option<chorus_domain::download::DownloadFormat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lyrics_lookup: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_lookup: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub people_lookup: Option<bool>,
    /// Checked (400 with the address and the reason); `null` is none.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub invidious_sites: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub magazine_lookup: Option<bool>,
    /// Checked (400 with the line and the reason); `null` goes back to the ones chorus comes with.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub path_rules: Option<Option<String>>,
    /// All of them: one left out is forgotten. At most 20; each is checked (400 with the reason).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_rule_sets: Option<Vec<PathRuleSet>>,
}

/// One change to the server settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SettingEventDto {
    /// The journal event (undo it at `POST /api/admin/settings/history/{id}/undo`).
    pub id: EventUid,
    /// Unix ms.
    pub at: i64,
    /// `user:<id>`, or `scan`/`auto` (never for settings so far).
    pub actor: String,
    /// Each setting it changed; empty for an undo, which names the change it took back.
    pub changes: Vec<SettingChangeDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undoes: Option<String>,
    pub undone: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SettingChangeDto {
    pub key: ServerSettingKey,
    /// A flag, a number, a path or `null`, or named rules, by key.
    pub before: SettingValue,
    pub after: SettingValue,
}

/// `GET /api/admin/settings`: the settings in force and their latest changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ServerSettingsPage {
    pub settings: ServerSettingsDto,
    /// Newest first, at most 50.
    pub history: Vec<SettingEventDto>,
}

/// A library directory: a folder on the server chorus scans.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LibraryDirDto {
    pub id: chorus_domain::id::LibraryDirUid,
    /// Absolute, on the server.
    pub path: String,
    pub label: String,
    /// Scanned (a disabled directory keeps its files but isn't rescanned).
    pub enabled: bool,
    /// Its files that are present.
    pub files: u64,
}

/// One library: whose music some folders hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LibraryDto {
    pub id: chorus_domain::id::LibraryUid,
    pub name: String,
    /// Its folders, absolute, on the server.
    pub folders: Vec<String>,
    /// Its songs' files that are there.
    pub files: u64,
    /// What they take. A file that is in another library too may share its room on the disk with that one.
    pub bytes: u64,
    /// Who uses it, by their `UserDto.id`.
    pub people: Vec<chorus_domain::id::UserUid>,
    /// The folder its downloads go to; `null`: its first one. The first library's is in the server's settings.
    pub download_dir: Option<String>,
    /// How its downloads are named; `null`: as the server's settings say.
    pub download_pattern: Option<String>,
    /// The bytes its songs may take before nothing more comes in; `null`: as many as fit on the disk.
    pub space_limit: Option<u64>,
}

/// `GET /api/admin/libraries`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LibrariesDto {
    /// The server's first one, then those of others.
    pub libraries: Vec<LibraryDto>,
    /// The folder on the server where each new member's library is made.
    pub beside: Option<String>,
    /// Why somebody's own library couldn't be made; until it is, they stream and save no files.
    #[serde(default)]
    pub problem: Option<String>,
}

/// `POST /api/admin/libraries`: make a library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NewLibrary {
    pub name: String,
    /// Its folder, absolute, on the server. Made if it isn't there; the one it is in must be.
    pub path: String,
    /// Give it to this person; a guest is one no more.
    #[serde(default)]
    pub person: Option<chorus_domain::id::UserUid>,
}

/// `PATCH /api/admin/libraries/{id}`: change what is given. An empty text goes back to what a library has by itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LibraryPatch {
    pub name: Option<String>,
    pub download_dir: Option<String>,
    pub download_pattern: Option<String>,
    /// In bytes; 0: no limit.
    pub space_limit: Option<u64>,
}

/// `PUT /api/admin/users/{user}/library`: the library somebody uses from now on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SetLibrary {
    pub library: chorus_domain::id::LibraryUid,
}

/// `POST /api/admin/library-dirs`: add a directory (it must exist on the server).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NewLibraryDir {
    pub path: String,
    /// Defaults to the folder's name.
    pub label: Option<String>,
}

/// `PATCH /api/admin/library-dirs/{id}`: change what is given.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LibraryDirPatch {
    pub label: Option<String>,
    pub enabled: Option<bool>,
}
