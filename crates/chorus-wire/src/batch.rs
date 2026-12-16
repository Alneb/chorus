//! Many reads in one request (API.md §"Many reads at once").

use serde::{Deserialize, Serialize};

/// `POST /api/batch`: the paths to read, as each would be asked by itself, query string included.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Batch {
    /// `/api/…` paths, at most 64.
    #[cfg_attr(feature = "openapi", schema(example = json!(["/api/stars", "/api/library/albums?limit=20"])))]
    pub get: Vec<String>,
}
