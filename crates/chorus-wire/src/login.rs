//! Who is calling (`/api/me`), the server's login methods, and password logins.

use chorus_domain::device::DeviceKind;
use chorus_domain::id::DeviceUid;
use chorus_domain::login::{AuthMode, LoginMethod};
use chorus_domain::scope::Scope;
use chorus_domain::user::Standing;
use serde::{Deserialize, Serialize};

#[expect(clippy::struct_excessive_bools, reason = "independent rights of an account")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Me {
    pub user: String,
    pub admin: bool,
    /// This credential may curate (library-wide changes): the user is an admin or was granted
    /// `curate`, and the credential carries the scope. Clients show the review inbox only then.
    pub curate: bool,
    /// This credential may add songs to the library as files: who curates, and who has a library of their own.
    #[serde(default)]
    pub adds: bool,
    /// This credential may manage the server: the user is an admin and the credential carries
    /// `admin` (a browser always does; a device only when granted). Clients show Server then.
    #[serde(default)]
    pub manage: bool,
    /// To a guest the library, and everything made from it, answers 403 (docs/design/GUESTS.md).
    #[serde(default = "member")]
    pub standing: Standing,
    pub via: Via,
    /// The device's name, for a device key.
    pub device: Option<String>,
    /// The device's id, for a device key: an app signing in with a pasted key stores it.
    pub device_id: Option<DeviceUid>,
    /// The server's release: an app is published with it, and sees that it is older.
    #[serde(default)]
    pub version: Option<String>,
}

/// An older server knows only members.
const fn member() -> Standing {
    Standing::Member
}

/// How the caller authenticated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Via {
    Session,
    Device,
    /// The trusted reverse proxy (Authelia) vouched for the user.
    Proxy,
}

/// What this server offers for signing in, so a client can pick without guessing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AuthMethods {
    pub mode: AuthMode,
    /// The human logins, in order of preference.
    pub methods: Vec<LoginMethod>,
    /// A browser without a session should go straight to `GET /auth/oidc/login` (no chorus login
    /// page in this mode).
    pub redirect_to_idp: bool,
    /// Device logins (pairing, the IdP device flow): see `crate::pairing`.
    pub device_login: crate::pairing::DeviceLoginMethods,
}

/// A username and password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PasswordLogin {
    pub username: String,
    pub password: String,
}

/// Register a new device with a username and password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TokenRequest {
    pub username: String,
    pub password: String,
    /// A name you'll recognise in the device list ("TUI on the laptop"); unique per user.
    pub device_name: String,
    /// Decides the device's scopes and whether it gets a Subsonic app password.
    pub kind: DeviceKind,
    /// Ask to manage the server too (the `admin` scope). Granted only to an admin user; revocable
    /// under Settings → Apps and devices.
    #[serde(default)]
    pub admin: bool,
}

/// A new device's credentials. **Shown once**: only the key's hash is stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NewDeviceKey {
    pub device_id: DeviceUid,
    pub device_name: String,
    pub kind: DeviceKind,
    pub scopes: Vec<Scope>,
    /// `Authorization: Bearer <api_key>`, or OpenSubsonic `apiKey`.
    pub api_key: String,
    /// The derived Subsonic app password, for kinds with legacy login (`subsonic_app`).
    pub app_password: Option<String>,
}
