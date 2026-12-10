//! Bulk snapshot routes: a mirror's first copy of every detail page, in keyset pages
//! (docs/design/MIRROR.md §Bootstrap). `GET /api/sync/snapshot/{kind}?after=&limit=` answers
//! `{items: [<the detail route's DTO>], next}`. Each item is built by the detail route's own
//! function ([`crate::catalog`]), so the two can't drift; an entity that vanished between the id
//! walk and its build is skipped (the change log after the snapshot's cursor says so).
//!
//! Keyset by internal id, as `/api/library/*?after`: a deletion mid-copy can't shift a page.

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::entity::{Artist, Recording, Release, ReleaseGroup};
use chorus_domain::id::Id;
use chorus_domain::scope::LibraryScope;
use chorus_services::model::CatalogKind;
use chorus_wire::catalog::{ArtistProfile, CopyList, EditionPage, RecordingPage, ReleaseGroupPage};
use chorus_wire::library::Page;
use serde::Deserialize;
use utoipa::IntoParams;

use crate::catalog::{View, artist_profile_page, copy_list, edition_page, recording_page, release_group_page};
use crate::extract::{Json, Query};
use crate::library::store_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// Detail pages are large: smaller pages than the lists'.
const DEFAULT_LIMIT: u32 = 100;
const MAX_LIMIT: u32 = 200;

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SnapshotQuery {
    /// The previous page's `next` (`0`, or absent, for the first page). An opaque cursor.
    #[serde(default)]
    after: i64,
    /// Default 100, capped at 200.
    limit: Option<u32>,
}

impl SnapshotQuery {
    fn limit(&self) -> u32 {
        self.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT)
    }
}

/// Walk one page of ids of `kind`, building each with `build`; gone entities are skipped.
async fn walk<T, F, Fut>(
    state: &ApiState,
    view: &View,
    kind: CatalogKind,
    q: &SnapshotQuery,
    build: F,
) -> Result<Page<T>, ApiError>
where
    F: Fn(i64) -> Fut,
    Fut: Future<Output = Result<T, ApiError>>,
{
    if q.after < 0 {
        return Err(ApiError::BadRequest("`after` is a cursor (0 for the first page)"));
    }
    let limit = q.limit();
    let ids =
        state.svc().catalog().catalog_ids_after(kind, q.after, limit, view.hidden).await.map_err(|e| store_err(&e))?;
    let mut items = Vec::with_capacity(ids.items.len());
    for id in ids.items {
        match build(id).await {
            Ok(x) => items.push(x),
            Err(ApiError::NotFound(_)) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(Page { items, offset: 0, limit, next: ids.next })
}

/// Every album (release group) page, in keyset pages.
#[utoipa::path(get, path = "/api/sync/snapshot/release-groups", tag = "sync", operation_id = "snapshot_release_groups",
    params(SnapshotQuery),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Page<ReleaseGroupPage>), (status = 400, body = ErrorBody), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn release_groups(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<SnapshotQuery>,
) -> Result<Json<Page<ReleaseGroupPage>>, ApiError> {
    let view = View::of(&state, &auth.principal).await?;
    let page = walk(&state, &view, CatalogKind::ReleaseGroup, &q, |id| {
        release_group_page(&state, &view, Id::<ReleaseGroup>::from_raw(id))
    })
    .await?;
    Ok(Json(page))
}

/// Every edition page, in keyset pages.
#[utoipa::path(get, path = "/api/sync/snapshot/releases", tag = "sync", operation_id = "snapshot_releases",
    params(SnapshotQuery),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Page<EditionPage>), (status = 400, body = ErrorBody), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn releases(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<SnapshotQuery>,
) -> Result<Json<Page<EditionPage>>, ApiError> {
    let view = View::of(&state, &auth.principal).await?;
    let page =
        walk(&state, &view, CatalogKind::Release, &q, |id| edition_page(&state, &view, Id::<Release>::from_raw(id)))
            .await?;
    Ok(Json(page))
}

/// Every recording page, in keyset pages.
#[utoipa::path(get, path = "/api/sync/snapshot/recordings", tag = "sync", operation_id = "snapshot_recordings",
    params(SnapshotQuery),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Page<RecordingPage>), (status = 400, body = ErrorBody), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn recordings(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<SnapshotQuery>,
) -> Result<Json<Page<RecordingPage>>, ApiError> {
    let view = View::of(&state, &auth.principal).await?;
    let page = walk(&state, &view, CatalogKind::Recording, &q, |id| {
        recording_page(&state, &view, Id::<Recording>::from_raw(id))
    })
    .await?;
    Ok(Json(page))
}

/// Every recording's copy list, in keyset pages (the same walk as `recordings`).
#[utoipa::path(get, path = "/api/sync/snapshot/recording-copies", tag = "sync", operation_id = "snapshot_recording_copies",
    params(SnapshotQuery),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Page<CopyList>), (status = 400, body = ErrorBody), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn recording_copies(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<SnapshotQuery>,
) -> Result<Json<Page<CopyList>>, ApiError> {
    let view = View::of(&state, &auth.principal).await?;
    let page =
        walk(&state, &view, CatalogKind::Recording, &q, |id| copy_list(&state, &view, Id::<Recording>::from_raw(id)))
            .await?;
    Ok(Json(page))
}

/// Every artist profile, in keyset pages.
#[utoipa::path(get, path = "/api/sync/snapshot/artists", tag = "sync", operation_id = "snapshot_artists",
    params(SnapshotQuery),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Page<ArtistProfile>), (status = 400, body = ErrorBody), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn artists(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<SnapshotQuery>,
) -> Result<Json<Page<ArtistProfile>>, ApiError> {
    let view = View::of(&state, &auth.principal).await?;
    let page = walk(&state, &view, CatalogKind::Artist, &q, |id| {
        artist_profile_page(&state, &view, Id::<Artist>::from_raw(id))
    })
    .await?;
    Ok(Json(page))
}
