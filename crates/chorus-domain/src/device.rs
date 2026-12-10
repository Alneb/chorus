//! Devices: every client of chorus (first-party app, third-party Subsonic app, scrobbler, the
//! Atlas capture plugin) is a registered device of a user, with its own credentials and scopes.

use crate::scope::{Scope, presets};

crate::wire_enum! {
    /// What kind of client a device is. Decides its default scopes.
    pub enum DeviceKind {
        /// chorus's own TUI, desktop, phone or web.
        ChorusApp = "chorus_app",
        /// A third-party OpenSubsonic player (Symfonium, Feishin, Tempus…).
        SubsonicApp = "subsonic_app",
        /// A scrobbler posting listens (Pano Scrobbler, Web Scrobbler, multi-scrobbler).
        Scrobbler = "scrobbler",
        /// The Atlas capture plugin.
        Capture = "capture",
        /// A client of the Jellyfin API subset (M14).
        JellyfinApp = "jellyfin_app",
        /// Another chorus server (a peer that syncs or federates).
        Server = "server",
    }
}

impl DeviceKind {
    /// The scopes a new device of this kind gets. Exhaustive: a new kind must choose.
    pub const fn default_scopes(self) -> &'static [Scope] {
        match self {
            Self::ChorusApp => presets::FIRST_PARTY,
            Self::SubsonicApp => presets::SUBSONIC_APP,
            Self::Scrobbler => presets::SCROBBLER,
            Self::Capture => presets::CAPTURE,
            // A Jellyfin client does what a Subsonic one does.
            Self::JellyfinApp => presets::SUBSONIC_APP,
            // Peer servers get nothing by default: what one may sync is granted explicitly.
            Self::Server => &[],
        }
    }

    /// Whether legacy Subsonic logins (derived app password) are on by default. Only third-party
    /// Subsonic apps need them; everything else uses keys or tokens.
    pub const fn legacy_login_by_default(self) -> bool {
        matches!(self, Self::SubsonicApp)
    }
}
