//! Service failures as the caller's answers: the one mapping every route uses
//! (docs/REFACTOR-services.md §Errors).
//!
//! Two policies, kept exactly as the routes had them before the services refactor:
//! * [`service_err`] for routes whose service may refuse: NotFound → 404, Forbidden → 403,
//!   Refused → 400; anything unexpected is logged and a 500.
//! * [`internal`] for reads that can only fail unexpectedly: logged with the route's context and
//!   a 500 whatever the failure.

use chorus_services::ServiceError;
use tracing::warn;

use crate::ApiError;

/// A service failure as the caller's answer (see the module docs).
pub(crate) fn service_err(e: ServiceError) -> ApiError {
    match e {
        ServiceError::NotFound(what) => ApiError::NotFound(what),
        ServiceError::Forbidden(why) => ApiError::NotAllowed(why),
        ServiceError::Refused(why) => ApiError::Invalid(why),
        e @ ServiceError::Store(_) => {
            warn!(error = %e, "store error");
            ApiError::Internal
        }
    }
}

/// Any failure, logged as `context`, as a 500.
pub(crate) fn internal(context: &'static str) -> impl Fn(&dyn std::fmt::Display) -> ApiError {
    move |e| {
        warn!(error = %e, "{context}");
        ApiError::Internal
    }
}
