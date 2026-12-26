//! One's scrobble accounts (`/api/sinks`) and the admin's view of every account's outbox
//! (`/api/admin/sinks`; design/API-ADMIN.md). An account is a protocol at an address, any number
//! per person. A credential goes in (a ListenBrainz token, a
//! Last.fm approval) and never comes back out.

use chorus_domain::id::ScrobbleAccountUid;
use chorus_domain::outbox::{AccountState, BaseUrl, DeliveryState, FailureClass, Sink};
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

/// One scrobble account and its deliveries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SinkDto {
    pub id: ScrobbleAccountUid,
    /// The protocol the server speaks.
    pub protocol: Sink,
    /// The server's API address (listenbrainz.org's, a self-hosted one, Libre.fm…).
    pub base_url: BaseUrl,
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

/// Which account, in short (where a deleted listen is deleted, or kept).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AccountAt {
    pub id: ScrobbleAccountUid,
    pub protocol: Sink,
    pub base_url: BaseUrl,
}

/// The caller's accounts, and what this server can connect.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SinkList {
    pub accounts: Vec<SinkDto>,
    /// Whether this server has a Last.fm API account (without one, Last.fm can't be linked).
    pub lastfm_available: bool,
}

/// This server's Last.fm API account (last.fm/api/account/create). Never sent back.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LastFmAppIn {
    pub api_key: String,
    pub shared_secret: String,
}

impl std::fmt::Debug for LastFmAppIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LastFmAppIn(***)")
    }
}

/// Where a new account lives and what it starts with. Connecting the same protocol at the same
/// address again replaces that account's credential.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AccountTarget {
    /// The server's API address; absent: the protocol's usual one (listenbrainz.org, Last.fm).
    #[serde(default)]
    pub url: Option<BaseUrl>,
    /// Also send the caller's listens from this time on; absent: only new ones.
    #[serde(default)]
    pub backfill_since: Option<UnixMs>,
}

/// A ListenBrainz-protocol user token (listenbrainz.org/settings, or the server's own page).
/// Checked with the server before it is saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LbToken {
    pub token: String,
    #[serde(flatten)]
    pub target: AccountTarget,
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

/// The past listens an account wasn't sent, to say before they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PastWaiting {
    /// Those that would go.
    pub listens: u64,
    /// More, that were imported from this very service. Only when the account has no listens; 0 otherwise.
    pub from_there: u64,
}

/// Which past listens to send.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::IntoParams))]
#[cfg_attr(feature = "openapi", into_params(parameter_in = Query))]
pub struct PastWanted {
    /// Also those imported from this very service, for an account that has none.
    #[serde(default)]
    pub from_there: bool,
}

/// The past, on its way to an account that was connected before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PastSent {
    /// Listens that wait to be sent now and didn't before. 0: all of them wait or are there.
    pub queued: u64,
    /// About as many minutes until the last of them is sent.
    pub minutes: u64,
}

/// What "retry now" touched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Retried {
    /// Deliveries made due now (a running server sends them on its next pass).
    pub due: u64,
}
