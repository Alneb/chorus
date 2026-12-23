//! Public ids in paths (docs/REFACTOR-public-ids.md): [`Found<T>`] turns `{id}` into the row that
//! holds it today. A merged-away uuid answers `308 Permanent Redirect` to the same URL with the
//! survivor's uuid, so links and client caches keep working; an unknown one is a 404, and so is, to a
//! guest, one of a song they never reached (design/GUESTS.md).

use std::collections::HashMap;
use std::sync::Arc;

use crate::service_call::{internal, service_err};
use axum::extract::{FromRequestParts, Path};
use axum::http::Uri;
use axum::http::request::Parts;
use chorus_domain::id::{Id, Uid};
use chorus_services::model::{HasUid, Resolved};

use crate::{ApiError, ApiState, caller, guests};

/// The live row a path's `{id}` names (the route's only path parameter).
pub struct Found<T> {
    pub id: Id<T>,
    pub uid: Uid<T>,
}

impl<T> std::fmt::Debug for Found<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Found({:?}, {:?})", self.id, self.uid)
    }
}

impl<T: HasUid + 'static> FromRequestParts<Arc<ApiState>> for Found<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &Arc<ApiState>) -> Result<Self, Self::Rejection> {
        let Path(uid) = Path::<Uid<T>>::from_request_parts(parts, state)
            .await
            .map_err(|_| ApiError::BadRequest("the id in the path is not a uuid"))?;
        match resolve(state, uid).await? {
            Resolved::Live(id) => Ok(Self { id, uid }),
            Resolved::Moved { to, id } => {
                if !guests::may_follow(state, &caller(parts, state).await?, id).await? {
                    return Err(ApiError::NotFound(T::NAME));
                }
                Err(moved(&parts.uri, uid, to))
            }
            Resolved::Unknown => Err(ApiError::NotFound(T::NAME)),
        }
    }
}

/// [`Found`] for a path with more than one parameter (`/api/ratings/{kind}/{id}`): `raw` is the
/// uuid segment of `uri`, parsed as a `T`. For routes closed to guests: a 308 tells anybody of a merge.
pub async fn follow<T: HasUid>(state: &ApiState, uri: &Uri, raw: &str) -> Result<Id<T>, ApiError> {
    let uid = Uid::<T>::parse(raw).map_err(|_| ApiError::BadRequest("the id in the path is not a uuid"))?;
    match resolve(state, uid).await? {
        Resolved::Live(id) => Ok(id),
        Resolved::Moved { to, .. } => Err(moved(uri, uid, to)),
        Resolved::Unknown => Err(ApiError::NotFound(T::NAME)),
    }
}

/// Where `uid` leads (store errors logged, answered 500).
pub async fn resolve<T: HasUid>(state: &ApiState, uid: Uid<T>) -> Result<Resolved<T>, ApiError> {
    state.svc().ids().resolve(uid).await.map_err(|e| internal("resolving a public id")(&e))
}

/// The row `uid` leads to, following a merge silently (bodies and signed URLs, where a redirect
/// can't be answered).
pub async fn live<T: HasUid>(state: &ApiState, uid: Uid<T>) -> Result<Id<T>, ApiError> {
    resolve(state, uid).await?.id().ok_or(ApiError::NotFound(T::NAME))
}

/// The row a uuid in a body names, following a merge silently; unknown is a 404 naming `what`.
pub async fn named<T: HasUid>(state: &ApiState, uid: Uid<T>, what: &'static str) -> Result<Id<T>, ApiError> {
    state.svc().ids().live(uid).await.map_err(service_err)?.ok_or(ApiError::NotFound(what))
}

/// The public ids of these rows, for building wire rows from store rows (one query).
pub async fn uid_map<T: HasUid>(state: &ApiState, ids: &[Id<T>]) -> Result<HashMap<Id<T>, Uid<T>>, ApiError> {
    state.svc().ids().uids_of(ids).await.map_err(|e| internal("reading public ids")(&e))
}

/// One row's public id (a row the caller just read; gone meanwhile is a 404).
pub async fn uid_one<T: HasUid>(state: &ApiState, id: Id<T>) -> Result<Uid<T>, ApiError> {
    uid_map(state, &[id]).await?.remove(&id).ok_or(ApiError::NotFound(T::NAME))
}

/// The 308 for a merged-away `old`: the same URL (query kept) naming `new`.
fn moved<T>(uri: &Uri, old: Uid<T>, new: Uid<T>) -> ApiError {
    let path = uri.path().replace(&old.to_string(), &new.to_string());
    let location = match uri.query() {
        Some(q) => format!("{path}?{q}"),
        None => path,
    };
    ApiError::Moved { location, to: new.to_string() }
}
