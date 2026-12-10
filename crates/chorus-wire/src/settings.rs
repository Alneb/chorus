//! A user's own settings, `GET/PATCH /api/me/settings` (design/SETTINGS.md). Mirrored to
//! every device of the user, so they all agree.

use chorus_domain::settings::ServerSettingKey;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UserSettingsDto {
    /// Show hidden songs, albums and artists (those with no copy present) in library reads.
    pub show_hidden: bool,
}

/// A change to some settings: a field left out stays as it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UserSettingsPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_hidden: Option<bool>,
}

/// The server's runtime settings (`/api/admin/settings`): admin-edited, journaled, applied live.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ServerSettingsDto {
    /// Seconds between outbox passes (1–3600); a new listen also starts a pass at once.
    pub outbox_interval_secs: u32,
    /// Seconds between playlist file syncs (0–86400; 0 = the mirror is off).
    pub playlist_sync_secs: u32,
}

/// A change to some server settings: a field left out stays as it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ServerSettingsPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outbox_interval_secs: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist_sync_secs: Option<u32>,
}

/// One change to the server settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SettingEventDto {
    /// The journal event (undo it at `POST /api/admin/settings/history/{id}/undo`).
    pub id: String,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SettingChangeDto {
    pub key: ServerSettingKey,
    pub before: u32,
    pub after: u32,
}

/// `GET /api/admin/settings`: the settings in force and their latest changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ServerSettingsPage {
    pub settings: ServerSettingsDto,
    /// Newest first, at most 50.
    pub history: Vec<SettingEventDto>,
}
