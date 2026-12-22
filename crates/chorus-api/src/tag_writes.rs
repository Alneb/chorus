//! Writing tags into the library's files (docs/design/TAGS-AND-RENAMER.md): never by itself, always a
//! preview first, always with a way back. Scope `curate`. The work is chorus-services'
//! `library_files::ops`.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chorus_domain::library_op::ItemChange;
use chorus_domain::scope::CurateScope;
use chorus_services::library_files::ops::{OpError, USUAL};
use chorus_services::model::{FileScope, OpItem, OpRow};
use chorus_wire::curation::LibraryRef;
use chorus_wire::tag_writes::{TagWriteApply, TagWriteDto, TagWriteFileDto, TagWriteIn, TagWritePage};
use serde::Deserialize;
use tracing::warn;

use crate::extract::Json;
use crate::found::named;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// Writes listed.
const RECENT: u32 = 50;
/// Files per page.
const PAGE: u32 = 200;

fn op_err(e: OpError) -> ApiError {
    match e {
        OpError::NotFound => ApiError::NotFound("tag write"),
        OpError::ReadOnly => ApiError::Conflict(
            "the library is read-only (server setting library_read_only): turn it off to write tags".into(),
        ),
        OpError::Refused(why) => ApiError::Conflict(why),
        OpError::Store(e) => {
            warn!(error = %e, "tag write");
            service_err(e.into())
        }
    }
}

fn dto(op: OpRow) -> TagWriteDto {
    let n = op.counts;
    TagWriteDto {
        id: op.uuid,
        state: op.state,
        plan_hash: op.plan_hash,
        created_at: op.created_at,
        finished_at: op.finished_at,
        undoes: op.undoes,
        undone_by: op.undone_by,
        first: op.first,
        planned: n.planned,
        unchanged: n.unchanged,
        refused: n.refused,
        done: n.done,
        failed: n.failed,
    }
}

fn file(i: OpItem) -> TagWriteFileDto {
    let ItemChange::Tags { changes } = i.item.change;
    TagWriteFileDto {
        path: i.item.path.as_path().to_string_lossy().into_owned(),
        state: i.item.state,
        note: i.item.note,
        changes,
    }
}

/// The newest tag writes, previews left out.
#[utoipa::path(get, path = "/api/tag-writes", tag = "curation", operation_id = "tag_writes",
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = [TagWriteDto]), (status = 403, body = ErrorBody)))]
pub async fn list(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<TagWriteDto>>, ApiError> {
    let ops = state.svc().tag_writes().library_ops(RECENT).await.map_err(service_err)?;
    Ok(Json(ops.into_iter().map(dto).collect()))
}

/// See what writing what the library says into these files would change. Nothing is written; a preview
/// not applied is forgotten after a day.
#[utoipa::path(post, path = "/api/tag-writes", tag = "curation", operation_id = "preview_tag_write",
    request_body = TagWriteIn, security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 201, body = TagWriteDto), (status = 400, body = ErrorBody, description = "an artist, or no fields"),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "no files here, or too many at once")))]
pub async fn preview(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<TagWriteIn>,
) -> Result<(StatusCode, Json<TagWriteDto>), ApiError> {
    let scope = match body.of {
        LibraryRef::ReleaseGroup(g) => FileScope::Group(named(&state, g, "album").await?),
        LibraryRef::Release(r) => FileScope::Release(named(&state, r, "edition").await?),
        LibraryRef::Recording(r) => FileScope::Recording(named(&state, r, "song").await?),
        LibraryRef::Artist(_) => return Err(ApiError::Invalid("pick an album or a song".into())),
    };
    let fields = body.fields.unwrap_or_else(|| USUAL.to_vec());
    if fields.is_empty() {
        return Err(ApiError::Invalid("`fields` names no tag".into()));
    }
    let op = state.svc().tag_writes().plan(auth.principal.user().id, scope, &fields).await.map_err(op_err)?;
    Ok((StatusCode::CREATED, Json(dto(op))))
}

/// Where a page of files starts.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct After {
    /// The last page's `next`.
    after: Option<u32>,
}

/// One tag write (or preview): how far it is, and its files with what changes in each.
#[utoipa::path(get, path = "/api/tag-writes/{id}", tag = "curation", operation_id = "tag_write",
    params(("id" = String, Path), After), security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = TagWritePage), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn get(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
    Query(q): Query<After>,
) -> Result<Json<TagWritePage>, ApiError> {
    let op =
        state.svc().tag_writes().library_op(&id).await.map_err(service_err)?.ok_or(ApiError::NotFound("tag write"))?;
    let items = state.svc().tag_writes().library_op_items(op.id, None, q.after, PAGE).await.map_err(service_err)?;
    let full = u32::try_from(items.len()).is_ok_and(|n| n == PAGE);
    let next = items.last().filter(|_| full).map(|i| i.seq);
    Ok(Json(TagWritePage { write: dto(op), files: items.into_iter().map(file).collect(), next }))
}

/// Write a preview into the files, in the background. Each file is changed in a copy, checked, and only
/// then replaced; one that another program changed since the preview is left alone.
#[utoipa::path(post, path = "/api/tag-writes/{id}/apply", tag = "curation", operation_id = "apply_tag_write",
    params(("id" = String, Path)), request_body = TagWriteApply,
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 202, body = TagWriteDto), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "a read-only library, or not the preview that was seen")))]
pub async fn apply(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
    Json(body): Json<TagWriteApply>,
) -> Result<(StatusCode, Json<TagWriteDto>), ApiError> {
    let op = state.scans.write_tags(&id, &body.plan_hash).await.map_err(op_err)?;
    Ok((StatusCode::ACCEPTED, Json(dto(op))))
}

/// Take a tag write back, in the background: all its files, or none when one was changed since.
#[utoipa::path(post, path = "/api/tag-writes/{id}/undo", tag = "curation", operation_id = "undo_tag_write",
    params(("id" = String, Path)), security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 202, body = TagWriteDto, description = "the write that takes it back"),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "changed since, taken back already, or a read-only library")))]
pub async fn undo(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
) -> Result<(StatusCode, Json<TagWriteDto>), ApiError> {
    let op = state.scans.take_back_tags(auth.principal.user().id, &id).await.map_err(op_err)?;
    Ok((StatusCode::ACCEPTED, Json(dto(op))))
}
