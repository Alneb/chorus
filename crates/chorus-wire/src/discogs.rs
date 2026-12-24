//! Pages of Discogs, read live (docs/design/METADATA.md §9.4). Nothing here is stored.

use serde::{Deserialize, Serialize};

/// An album (`master`), an edition of one (`release`), an artist or a label, as Discogs has it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DiscogsPage {
    /// Its address here: `master/7`, `release/42`, `artist/1`, `label/3`.
    pub at: String,
    pub title: String,
    /// Whose it is; empty for an artist or a label.
    pub by: Vec<DiscogsRef>,
    /// Its page at discogs.com: what is shown must link to it.
    pub url: String,
    /// What is known, each kind once, in the order to show it.
    pub facts: Vec<DiscogsFact>,
    /// Notes or a profile, as plain text.
    pub text: Option<String>,
    pub tracks: Vec<DiscogsTrack>,
    /// Who did what, by role.
    pub credits: Vec<DiscogsFact>,
    /// What the list under it holds (`GET /api/discogs/{kind}/{id}/list`), if it has one: "Editions", "Records".
    pub list: Option<String>,
}

/// "Label": Quay, QUAY 01.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DiscogsFact {
    pub what: String,
    pub values: Vec<DiscogsRef>,
}

/// A value, with the page it leads to when it has one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DiscogsRef {
    pub name: String,
    /// `artist/1`.
    pub at: Option<String>,
    /// A catalogue number, or the songs a credit is for.
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DiscogsTrack {
    /// As printed: "A1", "2-7". Empty for a heading.
    pub position: String,
    pub title: String,
    /// As printed: "4:05".
    pub length: Option<String>,
    /// Its own artists and credits.
    pub credits: Vec<DiscogsFact>,
    pub heading: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DiscogsList {
    pub items: Vec<DiscogsRow>,
    /// The next page's number, if there is more.
    pub next: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DiscogsRow {
    pub at: String,
    pub title: String,
    /// "1994 · UK · CD, Album · Quay QUAY 01".
    pub note: String,
}
