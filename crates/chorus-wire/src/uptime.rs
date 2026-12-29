//! `GET /api/services`: which outside services work, now and over the last day.

use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

/// Everything chorus asks elsewhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Services {
    /// By what they are for, then by name. Only those asked in the last week.
    pub services: Vec<ServiceUptime>,
    /// Whether YouTube accepts the uploaded cookies. For administrators; `None`: there are none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub youtube_cookies: Option<bool>,
}

/// One service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ServiceUptime {
    pub name: String,
    pub purpose: ServicePurpose,
    pub state: UptimeState,
    pub last_ok: Option<UnixMs>,
    /// It asked chorus to wait until then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_until: Option<UnixMs>,
    /// The last 24 hours, the oldest first, this hour last.
    pub hours: Vec<UptimeState>,
    /// For administrators.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<UptimeDetail>,
}

/// The numbers behind it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UptimeDetail {
    pub day: Answers,
    pub week: Answers,
    pub failed_at: Option<UnixMs>,
    /// What went wrong the last time, never with an address or a key.
    pub failure: Option<String>,
}

/// How often it was asked, and how often it answered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Answers {
    pub asked: u64,
    pub answered: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ServicePurpose {
    /// Songs come from it.
    Songs,
    /// What is known about songs, albums and artists, and their pictures.
    Facts,
    Lyrics,
    /// It gets the listens, or recommends by them.
    Listens,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum UptimeState {
    Works,
    /// More than one answer in five failed.
    Trouble,
    /// It didn't answer once.
    Down,
    /// It asked chorus to wait.
    Waiting,
    /// Nobody asked.
    Quiet,
}
