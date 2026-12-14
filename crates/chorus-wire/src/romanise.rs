//! `POST /api/romanise`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RomaniseIn {
    /// Names, titles or lines of lyrics: at most 1,000, and 100 kB in all.
    pub texts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RomaniseOut {
    /// One per text, in order; `null`: it is in Latin letters already.
    pub romanised: Vec<Option<String>>,
}
