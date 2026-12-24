//! Device logins: native pairing (`/api/auth/device/*`, RFC 8628's shapes) and the IdP device
//! flow's exchange.

use chorus_domain::device::DeviceKind;
use serde::{Deserialize, Serialize};

/// Which device logins this server offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DeviceLoginMethods {
    /// Native pairing (`/api/auth/device/*`): always on.
    pub pairing: bool,
    /// The IdP device flow, when an IdP is configured.
    pub idp_device: Option<IdpDeviceInfo>,
}

/// Where and as whom to run the device grant at the IdP.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct IdpDeviceInfo {
    /// Discover the IdP at `<issuer>/.well-known/openid-configuration`.
    pub issuer: String,
    /// The public client to run the device grant as.
    pub client_id: String,
    pub scopes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DeviceStart {
    /// A name the person approving will recognise ("chorus TUI on laptop").
    pub device_name: String,
    pub kind: DeviceKind,
    /// Ask to manage the server too (the `admin` scope). Granted only to an admin user; revocable
    /// under Settings → Apps and devices.
    #[serde(default)]
    pub admin: bool,
}

/// RFC 8628 §3.2's device authorization response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DeviceStarted {
    /// The secret to poll with. Keep it; never show it.
    pub device_code: String,
    /// What the person types on the approval page, `XXXX-XXXX`.
    pub user_code: String,
    pub verification_uri: String,
    /// The approval page with the code filled in (for a QR code or a click).
    pub verification_uri_complete: String,
    /// Seconds until the request expires.
    pub expires_in: u64,
    /// Seconds to wait between polls.
    pub interval: u64,
}

/// An app asks through the browser for the headers that let it past the login page in front of this server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AppPassAsk {
    /// The app's own key for this one answer: 32 bytes in hex.
    pub key: String,
}

/// The headers, one `Name: value` to a line, sealed under the app's key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AppPass {
    pub sealed: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UserCodeBody {
    pub user_code: String,
}

/// A pairing waiting for a decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PendingPairing {
    pub user_code: String,
    pub device_name: String,
    pub kind: DeviceKind,
    /// The address the device asked from (the proxy's, behind a reverse proxy). Check it is yours.
    pub requested_from: Option<String>,
    /// Seconds since the device asked.
    pub age: u64,
    pub expires_in: u64,
    /// The device asks to manage the server too; approving grants it when you are an admin.
    pub admin: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DeviceTokenRequest {
    pub device_code: String,
}

/// RFC 8628 §3.5 error codes (plus RFC 6749's `invalid_grant` for an unknown device code).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum DeviceGrantError {
    AuthorizationPending,
    SlowDown,
    AccessDenied,
    ExpiredToken,
    InvalidGrant,
}

/// 400 from the token endpoint, in RFC 8628's shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DeviceTokenRefusal {
    pub error: DeviceGrantError,
    pub error_description: String,
    /// With `slow_down`: the interval (seconds) to keep from now on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interval: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DeviceExchange {
    /// The ID token the IdP issued to the device client.
    pub id_token: String,
    /// The access token that came with it: chorus asks the IdP's userinfo endpoint for the groups an
    /// ID token may leave out, and keeps nothing of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_token: Option<String>,
    pub device_name: String,
    pub kind: DeviceKind,
    /// Ask to manage the server too (the `admin` scope). Granted only to an admin user; revocable
    /// under Settings → Apps and devices.
    #[serde(default)]
    pub admin: bool,
}
