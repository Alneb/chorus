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
    /// The service takes no loves from this server, because the owner of its API key has no Last.fm
    /// Pro [G-234]: loves stay in chorus. Scrobbles are not affected.
    LovesNeedPro {
        account: ScrobbleAccountUid,
        protocol: Sink,
        /// The account's name at the service.
        account_name: String,
        /// When it last refused one.
        since: Option<UnixMs>,
    },
    /// Administrators [G-055]: the service refuses this server's own API account (a wrong or
    /// suspended key), so nobody's listens reach it until a new one is entered. No user's account
    /// is at fault.
    ApiAccountRefused {
        protocol: Sink,
        /// What the service said.
        detail: String,
        since: UnixMs,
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
    /// One line a client can show as is (the web's words, `web/src/lib/alerts.ts`).
    pub fn line(&self) -> String {
        match self {
            Self::SinkNeedsCredentials { protocol, account_name, .. } => format!(
                "{} no longer accepts your account {account_name}. Your listens wait here until you connect it again.",
                name(*protocol)
            ),
            Self::LovesNeedPro { protocol, .. } => format!(
                "{} doesn\u{2019}t take your hearts from here: that needs Last.fm Pro. Your listens are sent as always.",
                name(*protocol)
            ),
            Self::ApiAccountRefused { protocol, detail, .. } => format!(
                "{} refuses this server\u{2019}s own key ({detail}). Nobody\u{2019}s listens reach it until a new one is entered.",
                name(*protocol)
            ),
            Self::ExtractorUpdate { event, .. } => match event {
                ExtractorUpdateEvent::Broken => {
                    "Songs from YouTube can\u{2019}t play right now. The server tries again by itself."
                }
                ExtractorUpdateEvent::CanaryFailed => {
                    "An update of what reads the streaming services failed its test: the old one stays."
                }
                ExtractorUpdateEvent::RolledBack => "An update of what reads the streaming services was taken back.",
                ExtractorUpdateEvent::Held => {
                    "What reads the streaming services isn\u{2019}t updated: an admin holds it."
                }
            }
            .to_owned(),
        }
    }

    /// The same for as long as it lasts, another when it comes back: what a client remembers of one
    /// that was put away.
    pub fn key(&self) -> String {
        let at = |t: &Option<UnixMs>| t.map_or(0, |t| t.0);
        match self {
            Self::SinkNeedsCredentials { account, since, .. } => format!("credentials {account} {}", at(since)),
            Self::LovesNeedPro { account, .. } => format!("pro {account}"),
            Self::ApiAccountRefused { protocol, since, .. } => format!("key {} {}", protocol.as_str(), since.0),
            Self::ExtractorUpdate { event, at, .. } => format!("extractor {event:?} {}", at.0),
        }
    }
}

const fn name(service: Sink) -> &'static str {
    match service {
        Sink::ListenBrainz => "ListenBrainz",
        Sink::LastFm => "Last.fm",
    }
}
