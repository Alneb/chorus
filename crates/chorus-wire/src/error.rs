//! The error body every refusal carries.

use serde::{Deserialize, Serialize};

/// Every error body: what went wrong and, where it can, how to fix it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ErrorBody {
    pub error: String,
}
