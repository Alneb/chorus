//! What went wrong, for whoever runs the server: an app tells it by itself, or a person writes it ("Report a problem").
//! It goes to their own server and nowhere else.

use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ReportKind {
    /// The app noticed it itself.
    Auto,
    /// Somebody wrote it.
    Person,
}

/// `POST /api/reports`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NewReport {
    pub kind: ReportKind,
    /// What went wrong, in a sentence or a few.
    pub what: String,
    /// What the app did just before, line by line.
    #[serde(default)]
    pub detail: String,
    /// Which app and version, on what: "Android 1.0.4, Pixel 8a".
    pub app: String,
}

/// One of `GET /api/admin/reports`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ReportDto {
    pub id: i64,
    pub kind: ReportKind,
    /// Whose app; `None`: the server itself.
    pub user: Option<String>,
    pub app: String,
    pub what: String,
    pub detail: String,
    /// The server's own warnings of the minutes before.
    pub server: String,
    /// How often the same thing happened.
    pub times: u32,
    pub first_at: UnixMs,
    pub last_at: UnixMs,
    /// When somebody dealt with it.
    pub done_at: Option<UnixMs>,
}
