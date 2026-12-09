//! One's ListenBrainz and Last.fm accounts (`/api/sinks`) and the admin's view of every
//! account's outbox (`/api/admin/sinks`; design/API-ADMIN.md). A credential goes in (a
//! ListenBrainz token, a Last.fm approval) and never comes back out.

use chorus_domain::outbox::{AccountState, DeliveryState, FailureClass, Sink};
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

/// The last failure talking to the service (never a credential).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SinkFailure {
    pub class: FailureClass,
    pub text: String,
    pub at: UnixMs,
}

/// How many deliveries are in one state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct StateCount {
    pub state: DeliveryState,
    pub count: u64,
}

/// One account at a service and its deliveries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SinkDto {
    pub sink: Sink,
    /// The owner's user name (the caller's, on `/api/sinks`).
    pub user: String,
    /// The account's name at the service.
    pub account_name: String,
    /// The user's switch: off holds new forwarding (queued listens wait).
    pub enabled: bool,
    /// `needs_auth`: the service refused the credential; set a new one or re-enable after fixing it.
    pub state: AccountState,
    pub last_error: Option<SinkFailure>,
    pub last_ok_at: Option<UnixMs>,
    /// Listens to forward, per state.
    pub listens: Vec<StateCount>,
    /// Likes and deletes to mirror, per state.
    pub jobs: Vec<StateCount>,
}

/// The caller's accounts, and what this server can connect.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SinkList {
    pub accounts: Vec<SinkDto>,
    /// Whether this server has a Last.fm API account (without one, Last.fm can't be linked).
    pub lastfm_available: bool,
}

/// A ListenBrainz user token (listenbrainz.org/settings). Checked with the service before it is
/// saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LbToken {
    pub token: String,
}

/// Last.fm's web-auth, started: open `url`, approve chorus, then finish with `token`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LastFmStarted {
    pub url: String,
    /// Last.fm's request token (valid 60 minutes, for this user only).
    pub token: String,
}

/// Finish a Last.fm web-auth started by `POST /api/sinks/lastfm/start`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LastFmFinish {
    pub token: String,
}

/// What "retry now" touched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Retried {
    /// Deliveries made due now (a running server sends them on its next pass).
    pub due: u64,
}
