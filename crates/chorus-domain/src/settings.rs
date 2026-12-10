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
    }
}

/// Every setting of one user, defaults filled in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UserSettings {
    pub show_hidden: bool,
    /// Overridden per device (`device_setting`).
    pub stream_quality: crate::quality::StreamQuality,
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
}

crate::wire_enum! {
    /// A server setting's key (`server_setting.key`; the schema's CHECK lists the same names).
    pub enum ServerSettingKey {
        /// Seconds between outbox passes (listens due for ListenBrainz/Last.fm).
        OutboxIntervalSecs = "outbox_interval_secs",
        /// Seconds between playlist file syncs; 0 turns the mirror off.
        PlaylistSyncSecs = "playlist_sync_secs",
        /// The folder the playlist file mirror writes to (REFACTOR-library-dirs.md); unset is
        /// `Playlists/` in the first library directory.
        PlaylistDir = "playlist_dir",
    }
}

/// One server setting's value, as stored (`server_setting.value`, JSON) and journaled:
/// a number, or an optional path (`null` = unset).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(untagged)]
pub enum SettingValue {
    Number(u32),
    Path(Option<String>),
}

impl std::fmt::Display for SettingValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Number(n) => write!(f, "{n}"),
            Self::Path(Some(p)) => f.write_str(p),
            Self::Path(None) => f.write_str("(unset)"),
        }
    }
}

impl SettingValue {
    /// A value typed on a command line for `key`: a number, or a path (`none` unsets it).
    ///
    /// # Errors
    /// Text that isn't a number for a numeric key.
    pub fn parse_for(key: ServerSettingKey, text: &str) -> Result<Self, BadSetting> {
        match key {
            ServerSettingKey::OutboxIntervalSecs | ServerSettingKey::PlaylistSyncSecs => {
                text.parse().map(Self::Number).map_err(|_| BadSetting::NotANumber(key))
            }
            ServerSettingKey::PlaylistDir => {
                Ok(Self::Path(Some(text).filter(|t| !t.is_empty() && *t != "none").map(str::to_owned)))
            }
        }
    }
}

/// Why a server setting can't take a value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BadSetting {
    #[error("{0} takes a number")]
    NotANumber(ServerSettingKey),
    #[error("{0} takes a path or null")]
    NotAPath(ServerSettingKey),
    #[error("{0}")]
    OutOfRange(&'static str),
}

/// The server's runtime settings (admin-edited, journaled, applied live). The CLI's values seed
/// them on first start; the database wins after that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerSettings {
    pub outbox_interval_secs: u32,
    pub playlist_sync_secs: u32,
    /// Absolute; `None` = `Playlists/` in the first library directory.
    pub playlist_dir: Option<String>,
}

impl Default for ServerSettings {
    fn default() -> Self {
        Self { outbox_interval_secs: 30, playlist_sync_secs: 60, playlist_dir: None }
    }
}

impl ServerSettings {
    /// Every setting as (key, value), for seeding and journaling.
    pub fn entries(&self) -> [(ServerSettingKey, SettingValue); 3] {
        [
            (ServerSettingKey::OutboxIntervalSecs, SettingValue::Number(self.outbox_interval_secs)),
            (ServerSettingKey::PlaylistSyncSecs, SettingValue::Number(self.playlist_sync_secs)),
            (ServerSettingKey::PlaylistDir, SettingValue::Path(self.playlist_dir.clone())),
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
            (
                k @ (ServerSettingKey::OutboxIntervalSecs | ServerSettingKey::PlaylistSyncSecs),
                SettingValue::Path(_),
            ) => {
                return Err(BadSetting::NotANumber(k));
            }
            (k @ ServerSettingKey::PlaylistDir, SettingValue::Number(_)) => return Err(BadSetting::NotAPath(k)),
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
        if let Some(d) = &self.playlist_dir
            && (!d.starts_with('/') || d.len() < 2)
        {
            return Some("playlist_dir is an absolute path, or null");
        }
        None
    }
}

/// A change to some server settings: `None` leaves a setting as it is; `playlist_dir:
/// Some(None)` unsets it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerSettingsPatch {
    pub outbox_interval_secs: Option<u32>,
    pub playlist_sync_secs: Option<u32>,
    pub playlist_dir: Option<Option<String>>,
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
            (
                k @ (ServerSettingKey::OutboxIntervalSecs | ServerSettingKey::PlaylistSyncSecs),
                SettingValue::Path(_),
            ) => {
                return Err(BadSetting::NotANumber(k));
            }
            (k @ ServerSettingKey::PlaylistDir, SettingValue::Number(_)) => return Err(BadSetting::NotAPath(k)),
        }
        Ok(p)
    }

    pub fn entries(self) -> [(ServerSettingKey, Option<SettingValue>); 3] {
        [
            (ServerSettingKey::OutboxIntervalSecs, self.outbox_interval_secs.map(SettingValue::Number)),
            (ServerSettingKey::PlaylistSyncSecs, self.playlist_sync_secs.map(SettingValue::Number)),
            (ServerSettingKey::PlaylistDir, self.playlist_dir.map(SettingValue::Path)),
        ]
    }
}
