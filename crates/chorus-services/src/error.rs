//! What a service call can fail with, as adapters see it (docs/REFACTOR-services.md §Errors).
//!
//! The three caller-facing refusals the store already distinguishes, plus everything else as
//! [`ServiceError::Store`] (a database failure, a corrupt value): adapters log that one and answer
//! "internal error". Each adapter has one mapping from this type to its own errors.

use chorus_store::StoreError;

#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    /// No such thing, or the caller may not see it (the two look the same).
    #[error("not found: {0}")]
    NotFound(&'static str),
    /// The caller may see it but not do this (a viewer editing a shared playlist).
    #[error("not allowed: {0}")]
    Forbidden(&'static str),
    /// A request the current state refuses; the reason names no secret.
    #[error("refused: {0}")]
    Refused(String),
    /// How the server was started forbids it (a setting a start flag locks); the reason names
    /// the flag.
    #[error("conflict: {0}")]
    Conflict(String),
    /// Anything unexpected: logged by the adapter, never shown to the caller.
    #[error(transparent)]
    Store(StoreError),
}

impl From<StoreError> for ServiceError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::NotFound(what) => Self::NotFound(what),
            StoreError::Forbidden(why) => Self::Forbidden(why),
            StoreError::Refused(why) => Self::Refused(why),
            StoreError::Conflict(why) => Self::Conflict(why),
            e => Self::Store(e),
        }
    }
}

impl ServiceError {
    /// A UNIQUE constraint refused the write (a duplicate name): the caller's fault, not ours.
    pub fn is_unique_violation(&self) -> bool {
        matches!(self, Self::Store(e) if e.is_unique_violation())
    }
}

pub type Result<T, E = ServiceError> = std::result::Result<T, E>;
