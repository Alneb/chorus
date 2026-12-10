//! A user's own settings (design/SETTINGS.md): typed here, stored one row per key in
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
