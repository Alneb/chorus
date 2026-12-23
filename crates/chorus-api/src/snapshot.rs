//! Bulk snapshot routes: a mirror's first copy of every detail page, in keyset pages
//! (docs/design/MIRROR.md §Bootstrap). `GET /api/sync/snapshot/{kind}?after=&limit=` answers
//! `{items: [<the detail route's DTO>], next}`. A page is built by the detail route's own batch
//! function ([`crate::catalog`]: the route passes one id, a page passes them all), so the two can't
//! drift, and a page costs a fixed number of queries whatever its size (no per-item queries; the
//! `snapshot_queries` test pins the count). An entity that vanished between the id walk
//! and its build is skipped (the change log after the snapshot's cursor says so).
//!
//! Keyset by internal id, as `/api/library/*?after`: a deletion mid-copy can't shift a page.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use chorus_domain::entity::{Artist, Recording, Release, ReleaseGroup};
use chorus_domain::id::Id;
use chorus_domain::scope::LibraryScope;
use chorus_services::model::CatalogKind;
use chorus_wire::catalog::{ArtistProfile, CopyList, EditionPage, RecordingPage, ReleaseGroupPage};
use chorus_wire::sync::{DocSum, KeptIn, SnapshotPage, SumKind, sum};
use serde::{Deserialize, Serialize};
use utoipa::IntoParams;

use crate::catalog::{
    Built, View, artist_profile_pages, copy_lists, edition_pages, recording_pages, release_group_pages,
};
use crate::extract::{Json, Path, Query};
use crate::library::store_err;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody, Principal};

/// Detail pages are large: smaller pages than the lists'. A page costs a fixed number of queries
/// whatever its size, so the cap is about response size (a 500-row page of edition pages is
/// about 1 MB of JSON), not query count.
const DEFAULT_LIMIT: u32 = 100;
const MAX_LIMIT: u32 = 500;

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SnapshotQuery {
    /// The previous page's `next` (`0`, or absent, for the first page). An opaque cursor.
    #[serde(default)]
    after: i64,
    /// Default 100, capped at 500.
    limit: Option<u32>,
}

impl SnapshotQuery {
    fn limit(&self) -> u32 {
        self.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT)
    }
}

/// Walk one page of ids of `kind` and build them all with `build` (one batch); gone entities are
/// skipped.
async fn walk<K, T, F>(
    state: &ApiState,
    view: &View,
    kind: CatalogKind,
    q: &SnapshotQuery,
    build: F,
) -> Result<SnapshotPage<T>, ApiError>
where
    F: AsyncFnOnce(Vec<Id<K>>) -> Result<Vec<Built<T>>, ApiError>,
{
    if q.after < 0 {
        return Err(ApiError::BadRequest("`after` is a cursor (0 for the first page)"));
    }
    let limit = q.limit();
    let ids =
        state.svc().catalog().catalog_ids_after(kind, q.after, limit, view.hidden).await.map_err(|e| store_err(&e))?;
    let mut items = Vec::with_capacity(ids.items.len());
    for built in build(ids.items.into_iter().map(Id::from_raw).collect()).await? {
        match built {
            Ok(x) => items.push(x),
            Err(ApiError::NotFound(_)) => {}
            Err(e) => return Err(e),
        }
    }
    // The total only on the first page: one count per walk, not per page.
    let total = if q.after == 0 {
        Some(state.svc().catalog().catalog_count(kind, view.hidden).await.map_err(|e| store_err(&e))?)
    } else {
        None
    };
    Ok(SnapshotPage { items, next: ids.next, total })
}

/// Every album (release group) page, in keyset pages.
#[utoipa::path(get, path = "/api/sync/snapshot/release-groups", tag = "sync", operation_id = "snapshot_release_groups",
    params(SnapshotQuery),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = SnapshotPage<ReleaseGroupPage>), (status = 400, body = ErrorBody), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn release_groups(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<SnapshotQuery>,
) -> Result<Json<SnapshotPage<ReleaseGroupPage>>, ApiError> {
    let view = View::of(&state, &auth.principal).await?;
    let page = walk(&state, &view, CatalogKind::ReleaseGroup, &q, async |ids: Vec<Id<ReleaseGroup>>| {
        release_group_pages(&state, &view, &ids).await
    })
    .await?;
    Ok(Json(page))
}

/// Every edition page, in keyset pages.
#[utoipa::path(get, path = "/api/sync/snapshot/releases", tag = "sync", operation_id = "snapshot_releases",
    params(SnapshotQuery),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = SnapshotPage<EditionPage>), (status = 400, body = ErrorBody), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn releases(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<SnapshotQuery>,
) -> Result<Json<SnapshotPage<EditionPage>>, ApiError> {
    let view = View::of(&state, &auth.principal).await?;
    let page = walk(&state, &view, CatalogKind::Release, &q, async |ids: Vec<Id<Release>>| {
        edition_pages(&state, &view, &ids).await
    })
    .await?;
    Ok(Json(page))
}

/// Every recording page, in keyset pages.
#[utoipa::path(get, path = "/api/sync/snapshot/recordings", tag = "sync", operation_id = "snapshot_recordings",
    params(SnapshotQuery),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = SnapshotPage<RecordingPage>), (status = 400, body = ErrorBody), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn recordings(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<SnapshotQuery>,
) -> Result<Json<SnapshotPage<RecordingPage>>, ApiError> {
    let view = View::of(&state, &auth.principal).await?;
    let page = walk(&state, &view, CatalogKind::Recording, &q, async |ids: Vec<Id<Recording>>| {
        recording_pages(&state, &view, &ids).await
    })
    .await?;
    Ok(Json(page))
}

/// Every recording's copy list, in keyset pages (the same walk as `recordings`).
#[utoipa::path(get, path = "/api/sync/snapshot/recording-copies", tag = "sync", operation_id = "snapshot_recording_copies",
    params(SnapshotQuery),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = SnapshotPage<CopyList>), (status = 400, body = ErrorBody), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn recording_copies(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<SnapshotQuery>,
) -> Result<Json<SnapshotPage<CopyList>>, ApiError> {
    let view = View::of(&state, &auth.principal).await?;
    let page = walk(&state, &view, CatalogKind::Recording, &q, async |ids: Vec<Id<Recording>>| {
        copy_lists(&state, &view, &ids).await
    })
    .await?;
    Ok(Json(page))
}

/// Every artist profile, in keyset pages.
#[utoipa::path(get, path = "/api/sync/snapshot/artists", tag = "sync", operation_id = "snapshot_artists",
    params(SnapshotQuery),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = SnapshotPage<ArtistProfile>), (status = 400, body = ErrorBody), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn artists(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<SnapshotQuery>,
) -> Result<Json<SnapshotPage<ArtistProfile>>, ApiError> {
    let view = View::of(&state, &auth.principal).await?;
    let page = walk(&state, &view, CatalogKind::Artist, &q, async |ids: Vec<Id<Artist>>| {
        artist_profile_pages(&state, &view, &ids).await
    })
    .await?;
    Ok(Json(page))
}

/// An app says what it keeps for listening without the server, so that the server keeps those songs too. A
/// browser keeps none.
#[utoipa::path(put, path = "/api/sync/kept", tag = "sync", operation_id = "tell_kept", request_body = KeptIn,
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 204), (status = 400, body = ErrorBody), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn tell_kept(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Json(kept): Json<KeptIn>,
) -> Result<StatusCode, ApiError> {
    if let Principal::Device(d) = &auth.principal {
        state.svc().accounts().set_device_keeps(d.id, &kept).await.map_err(service_err)?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Every document of one kind by the sum of its content, in the pages of that kind's bulk snapshot: a client
/// that kept them compares, and fetches again only what it holds otherwise.
#[utoipa::path(get, path = "/api/sync/sums/{kind}", tag = "sync", operation_id = "sync_sums",
    params(("kind" = SumKind, Path), SnapshotQuery),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = SnapshotPage<DocSum>), (status = 400, body = ErrorBody), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn sums(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Path(kind): Path<SumKind>,
    Query(q): Query<SnapshotQuery>,
) -> Result<Json<SnapshotPage<DocSum>>, ApiError> {
    let view = View::of(&state, &auth.principal).await?;
    let (state, view) = (&state, &view);
    let page = match kind {
        SumKind::ReleaseGroups => summed(
            &walk(state, view, CatalogKind::ReleaseGroup, &q, async |ids: Vec<Id<ReleaseGroup>>| {
                release_group_pages(state, view, &ids).await
            })
            .await?,
            |p| p.group.id.to_string(),
        ),
        SumKind::Releases => summed(
            &walk(state, view, CatalogKind::Release, &q, async |ids: Vec<Id<Release>>| {
                edition_pages(state, view, &ids).await
            })
            .await?,
            |p| p.edition.id.to_string(),
        ),
        SumKind::Artists => summed(
            &walk(state, view, CatalogKind::Artist, &q, async |ids: Vec<Id<Artist>>| {
                artist_profile_pages(state, view, &ids).await
            })
            .await?,
            |p| p.id.to_string(),
        ),
        SumKind::Recordings => summed(
            &walk(state, view, CatalogKind::Recording, &q, async |ids: Vec<Id<Recording>>| {
                recording_pages(state, view, &ids).await
            })
            .await?,
            |p| p.id.to_string(),
        ),
        SumKind::RecordingCopies => summed(
            &walk(state, view, CatalogKind::Recording, &q, async |ids: Vec<Id<Recording>>| {
                copy_lists(state, view, &ids).await
            })
            .await?,
            |c| c.recording.to_string(),
        ),
    };
    page.map(Json).map_err(|e| {
        tracing::error!(error = %e, "a document can't be summed");
        ApiError::Internal
    })
}

/// The documents of `page` by their sums.
fn summed<T: Serialize>(
    page: &SnapshotPage<T>,
    id: impl Fn(&T) -> String,
) -> Result<SnapshotPage<DocSum>, serde_json::Error> {
    let items = page
        .items
        .iter()
        .map(|doc| Ok(DocSum { id: id(doc), sum: sum(&serde_json::to_value(doc)?) }))
        .collect::<Result<_, serde_json::Error>>()?;
    Ok(SnapshotPage { items, next: page.next, total: page.total })
}
