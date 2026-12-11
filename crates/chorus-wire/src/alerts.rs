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
    /// Every user [G-161] (owner, 2026-12-11: "YouTube is broken right now" is everyone's
    /// business): the extractor is broken, a new extractor environment failed its canary (the
    /// old one keeps running), was rolled back after its swap, or automatic updates are held.
    ExtractorUpdate { event: ExtractorUpdateEvent, env: Option<String>, detail: String, at: UnixMs },
}

/// What happened to the extractor's updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ExtractorUpdateEvent {
    /// The extractor can't answer now: provider search and streams are off until it recovers
    /// (a restart, an update or a rollback).
    Broken,
    CanaryFailed,
    RolledBack,
    Held,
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
            Self::ExtractorUpdate { event, env, detail, .. } => {
                let env = env.as_deref().unwrap_or("the extractor");
                match event {
                    ExtractorUpdateEvent::Broken => {
                        format!("YouTube Music and YouTube are not working right now ({env}): {detail}")
                    }
                    ExtractorUpdateEvent::CanaryFailed => {
                        format!("extractor update {env} failed its canary (the old one keeps running): {detail}")
                    }
                    ExtractorUpdateEvent::RolledBack => format!("extractor update {env} was rolled back: {detail}"),
                    ExtractorUpdateEvent::Held => format!("extractor updates are held: {detail}"),
                }
            }
        }
    }
}
