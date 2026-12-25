//! Accounts: one's own password, devices and logouts (`/api/me/*`, `/api/devices`), and the
//! admin's users and everyone's devices (`/api/admin/users`, `/api/admin/devices`;
//! design/API-ADMIN.md). Users and devices are named by their public uuids (`UserUid`, `DeviceUid`).
//! No body here ever carries a password hash, and a device's API key appears only in
//! [`NewDeviceKey`](crate::login::NewDeviceKey), once.

use chorus_domain::device::DeviceKind;
use chorus_domain::id::{DeviceUid, UserUid};
use chorus_domain::scope::Scope;
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

/// A device as its owner (or an admin) sees it. Never its key or app password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DeviceDto {
    pub id: DeviceUid,
    /// The owner.
    pub user_id: UserUid,
    /// The owner's user name.
    pub user: String,
    pub name: String,
    pub kind: DeviceKind,
    pub scopes: Vec<Scope>,
    /// Whether it has a Subsonic app password (`GET /api/devices/{id}/password` shows it).
    pub legacy_login: bool,
    pub created_at: UnixMs,
    /// When it last authenticated (to within a minute); `null` if never.
    pub last_seen_at: Option<UnixMs>,
    pub revoked: bool,
}

/// Whether one of one's devices may manage the server (`POST /api/devices/{id}/admin`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DeviceAdmin {
    pub admin: bool,
}

/// A device's own stream quality (`/api/devices/{id}/stream-quality`): `null` follows the
/// person's setting (`/api/me/settings`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DeviceStreamQuality {
    #[serde(default)]
    pub quality: Option<chorus_domain::quality::StreamQuality>,
}

/// Register a device for oneself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NewDevice {
    /// A name you'll recognise in the list ("Symfonium on the phone"); unique per user.
    pub name: String,
    /// Decides the scopes and whether it gets a Subsonic app password.
    pub kind: DeviceKind,
}

/// A device's derived Subsonic app password (shown on request; it is derived, not stored).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AppPassword {
    /// The user name to type in the app.
    pub username: String,
    pub app_password: String,
}

/// Change one's own password (mode `local`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ChangePassword {
    /// The password now; required when one is set.
    pub current: Option<String>,
    pub new: String,
}

/// Set a user's password (admin).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SetPassword {
    pub password: String,
}

/// What a "log out everywhere" ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LoggedOut {
    /// Browser sessions ended (devices keep working: revoke those one by one).
    pub sessions: u64,
}

/// A user as the admin sees them.
#[allow(clippy::struct_excessive_bools, reason = "four independent facts of an account, as the API names them")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UserDto {
    pub id: UserUid,
    pub name: String,
    pub admin: bool,
    /// Granted by an admin: may make library-wide changes (an admin may anyway).
    #[serde(default)]
    pub curator: bool,
    /// A normal account whose library is empty: it streams, and saves no files on the server.
    #[serde(default)]
    pub guest: bool,
    /// A local password is set (it only signs in with auth mode `local`).
    pub has_password: bool,
    /// Devices not revoked.
    pub devices: u32,
    pub created_at: UnixMs,
    /// An admin disabled the account: no sign-in works; the data is kept.
    #[serde(default)]
    pub disabled: bool,
    /// An admin deleted the account (it is `disabled`, too): from this moment on all of it is erased. Until
    /// then it can be brought back.
    #[serde(default)]
    pub erase_at: Option<UnixMs>,
    /// Their groups at the identity provider decided `admin` at the last sign-in, and do so again at the next:
    /// what is set here lasts until then. `null`: no group decides it.
    #[serde(default)]
    pub admin_by_group: Option<bool>,
    /// The same for `guest`.
    #[serde(default)]
    pub guest_by_group: Option<bool>,
    /// They haven't signed in at the identity provider for longer than this server allows: their apps are
    /// refused until they do.
    #[serde(default)]
    pub signs_in_again: bool,
}

/// `PUT /api/admin/users/{user}/disabled`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SetDisabled {
    /// Disable (`true`: sessions end, devices are revoked, data kept) or enable again.
    pub disabled: bool,
}

/// What disabling a user ended (zeros when enabling).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DisabledDto {
    pub disabled: bool,
    pub sessions_ended: u64,
    pub devices_revoked: u64,
}

/// A deleted account: when it is erased, and what ended at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LeavingDto {
    pub erase_at: UnixMs,
    pub sessions_ended: u64,
    pub devices_revoked: u64,
}

/// Create a user (admin).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NewUser {
    pub name: String,
    #[serde(default)]
    pub admin: bool,
    /// A guest from the start (their library is empty); not together with `admin`.
    #[serde(default)]
    pub guest: bool,
    /// Optional first password (mode `local`); without one the user signs in another way.
    #[serde(default)]
    pub password: Option<String>,
}

/// Grant or withdraw admin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SetAdmin {
    pub admin: bool,
}

/// `PUT /api/admin/users/{user}/guest`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SetGuest {
    pub guest: bool,
}
