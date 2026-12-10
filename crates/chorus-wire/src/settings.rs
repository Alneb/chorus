//! A user's own settings, `GET/PATCH /api/me/settings` (design/SETTINGS.md). Mirrored to
//! every device of the user, so they all agree.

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
