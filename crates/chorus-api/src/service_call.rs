//! Service failures as the caller's answers: the one mapping every route uses
//! (docs/REFACTOR-services.md §Errors).
//!
//! Two policies, kept exactly as the routes had them before the services refactor (plus
//! [`sync_err`] for the playlist-file operations, which fail with their own error type):
//! * [`service_err`] for routes whose service may refuse: NotFound → 404, Forbidden → 403,
//!   Refused → 400, Conflict → 409; anything unexpected is logged and a 500.
//! * [`internal`] for reads that can only fail unexpectedly: logged with the route's context and
//!   a 500 whatever the failure.

use chorus_services::ServiceError;
use chorus_services::playlist_files::sync::SyncError;
use tracing::warn;

use crate::ApiError;

/// A service failure as the caller's answer (see the module docs).
pub(crate) fn service_err(e: ServiceError) -> ApiError {
    match e {
        ServiceError::NotFound(what) => ApiError::NotFound(what),
        ServiceError::Forbidden(why) => ApiError::NotAllowed(why),
        ServiceError::Refused(why) => ApiError::Invalid(why),
        ServiceError::Conflict(why) => ApiError::Conflict(why),
        e @ ServiceError::Store(_) => {
            warn!(error = %e, "store error");
            ApiError::Internal
        }
    }
}

/// A playlist-file failure (import, mirror sync) as the caller's answer. The library refusing
/// the write is the admin's to fix, not a server bug: read-only mode (the setting
/// `library_read_only`), playlist files turned off and a file the system would not let chorus write are 409; anything else
/// is logged and a 500.
pub(crate) fn sync_err(e: SyncError) -> ApiError {
    match e {
        SyncError::ReadOnlyLibrary => ApiError::Conflict(
            "the library is read-only (server setting library_read_only): playlist files are not written; \
             turn it off in the server settings to sync"
                .to_owned(),
        ),
        SyncError::Off => ApiError::Conflict(
            "playlist files are off (server setting playlist_files); turn them on in the server settings to sync"
                .to_owned(),
        ),
        SyncError::Io { path, source } => ApiError::Conflict(format!("{}: {source}", path.display())),
        e @ (SyncError::Store(_) | SyncError::Scrobble(_) | SyncError::Path(_)) => {
            warn!(error = %e, "playlist files failed");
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
