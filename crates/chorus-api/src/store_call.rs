//! Calling the store from a route: one mapping of store failures to answers, and one write
//! transaction per call (shared by every module that writes).

use chorus_store::{StoreError, WriteTx};
use tracing::warn;

use crate::{ApiError, ApiState};

/// A store failure as the caller's answer: NotFound → 404, Forbidden → 403, Refused → 400;
/// anything unexpected is logged and a 500.
pub(crate) fn store_err(e: StoreError) -> ApiError {
    match e {
        StoreError::NotFound(what) => ApiError::NotFound(what),
        StoreError::Forbidden(why) => ApiError::NotAllowed(why),
        StoreError::Refused(why) => ApiError::Invalid(why),
        e => {
            warn!(error = %e, "store error");
            ApiError::Internal
        }
    }
}

/// Run `f` in one write transaction, committed only when it succeeds.
pub(crate) async fn write<T>(
    state: &ApiState,
    f: impl AsyncFnOnce(&mut WriteTx) -> Result<T, StoreError>,
) -> Result<T, ApiError> {
    let mut tx = state.store.write().await.map_err(store_err)?;
    let out = f(&mut tx).await.map_err(store_err)?;
    tx.commit().await.map_err(store_err)?;
    Ok(out)
}
