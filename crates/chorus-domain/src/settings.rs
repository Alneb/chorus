//! Settings in the database (design/SETTINGS.md). A user's own settings: typed here, stored one row per key in
//! `user_setting` (a missing row is the default), mirrored to every device of the user.

use crate::catalog::HiddenRows;

crate::wire_enum! {
    /// A setting's key (`user_setting.key`; the schema's CHECK lists the same names).
    pub enum SettingKey {
        /// Show hidden songs, albums and artists (no present copy) in library reads.
        ShowHidden = "show_hidden",
    }
}

/// Every setting of one user, defaults filled in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UserSettings {
    pub show_hidden: bool,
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
}

crate::wire_enum! {
    /// A server setting's key (`server_setting.key`; the schema's CHECK lists the same names).
    pub enum ServerSettingKey {
        /// Seconds between outbox passes (listens due for ListenBrainz/Last.fm).
        OutboxIntervalSecs = "outbox_interval_secs",
        /// Seconds between playlist file syncs; 0 turns the mirror off.
        PlaylistSyncSecs = "playlist_sync_secs",
    }
}

/// The server's runtime settings (admin-edited, journaled, applied live). The CLI's values seed
/// them on first start; the database wins after that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerSettings {
    pub outbox_interval_secs: u32,
    pub playlist_sync_secs: u32,
}

impl Default for ServerSettings {
    fn default() -> Self {
        Self { outbox_interval_secs: 30, playlist_sync_secs: 60 }
    }
}

impl ServerSettings {
    /// Every setting as (key, JSON value), for seeding and journaling.
    pub fn entries(self) -> [(ServerSettingKey, u32); 2] {
        [
            (ServerSettingKey::OutboxIntervalSecs, self.outbox_interval_secs),
            (ServerSettingKey::PlaylistSyncSecs, self.playlist_sync_secs),
        ]
    }

    /// Set one value by key.
    pub fn set(&mut self, key: ServerSettingKey, value: u32) {
        match key {
            ServerSettingKey::OutboxIntervalSecs => self.outbox_interval_secs = value,
            ServerSettingKey::PlaylistSyncSecs => self.playlist_sync_secs = value,
        }
    }

    /// A value out of range, as a message (`None`: fine).
    pub fn invalid(self) -> Option<&'static str> {
        if !(1..=3600).contains(&self.outbox_interval_secs) {
            return Some("outbox_interval_secs is 1..=3600");
        }
        if self.playlist_sync_secs > 86_400 {
            return Some("playlist_sync_secs is 0..=86400 (0 = off)");
        }
        None
    }
}

/// A change to some server settings: `None` leaves a setting as it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ServerSettingsPatch {
    pub outbox_interval_secs: Option<u32>,
    pub playlist_sync_secs: Option<u32>,
}

impl ServerSettingsPatch {
    pub fn entries(self) -> [(ServerSettingKey, Option<u32>); 2] {
        [
            (ServerSettingKey::OutboxIntervalSecs, self.outbox_interval_secs),
            (ServerSettingKey::PlaylistSyncSecs, self.playlist_sync_secs),
        ]
    }
}
