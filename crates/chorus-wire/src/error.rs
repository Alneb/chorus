//! The error body every refusal carries.

use serde::{Deserialize, Serialize};

/// Every error body: what went wrong and, where it can, how to fix it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ErrorBody {
    pub error: String,
    /// On a `308` for a merged-away id: the survivor's public id, so a client can update what it
    /// stored without parsing `Location`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub into: Option<String>,
}

/// How a 403 begins when the credential itself is not enough, and not the person's role on the thing:
/// a client then keeps what it wanted to send until there is a better one.
pub const LACKS: &str = "this credential lacks";

impl ErrorBody {
    /// A plain refusal.
    pub fn new(error: impl Into<String>) -> Self {
        Self { error: error.into(), into: None }
    }
}
