//! Alerts the server raises for a user [G-033]. Owner decision (2026-12-11): when something
//! needs the user (today: a scrobble account whose service refused its credential), the SERVER
//! says so, and each client shows it its own way (a notice line, a banner, a system
//! notification). A `Change::Alerts` in the sync stream tells clients to fetch the list again.

use chorus_domain::id::ScrobbleAccountUid;
use chorus_domain::outbox::{BaseUrl, Sink};
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

/// One alert. Tagged by `kind`; a client that doesn't know a kind shows a generic line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AlertDto {
    /// The service refused the account's credential: nothing is forwarded to it until the user
    /// sets a new one (or re-enables it after fixing it at the service).
    SinkNeedsCredentials {
        account: ScrobbleAccountUid,
        protocol: Sink,
        base_url: BaseUrl,
        /// The account's name at the service.
        account_name: String,
        /// When the service refused it, if known.
        since: Option<UnixMs>,
    },
}

/// `GET /api/alerts`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Alerts {
    pub alerts: Vec<AlertDto>,
}

impl AlertDto {
    /// One line a client can show as is ("Last.fm (alice) needs new credentials: …").
    pub fn line(&self) -> String {
        match self {
            Self::SinkNeedsCredentials { protocol, account_name, .. } => format!(
                "{} ({account_name}) refused its credential: nothing is sent until you set a new one (web UI → Settings → Scrobbling)",
                protocol.as_str()
            ),
        }
    }
}
