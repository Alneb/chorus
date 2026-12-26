//! Writing tags into the library's files (docs/design/TAGS-AND-RENAMER.md): never by itself, always a
//! preview first, always with a way back. Scope `curate`. The work is chorus-services'
//! `library_files::ops`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chorus_domain::library_op::{ItemChange, ItemState, OpKind};
use chorus_domain::scope::CurateScope;
use chorus_services::library_files::ops::{Fill, OpError, USUAL};
use chorus_services::library_files::table::Held;
use chorus_services::model::{FileScope, OpItem, OpRow};
use chorus_wire::tag_writes::{
    FileTagsDto, FileTagsIn, FilesOf, SongFolderDto, TagWriteApply, TagWriteDto, TagWriteFileDto, TagWriteIn,
    TagWritePage, TagWriteUndoFiles,
};
use serde::Deserialize;
use tracing::warn;

use crate::extract::Json;
use crate::found::named;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// Writes listed.
const RECENT: u32 = 50;
/// Songs or albums named in one preview.
const MOST_REFS: usize = 2_000;
/// Files per page.
const PAGE: u32 = 200;

pub(crate) fn op_err(e: OpError) -> ApiError {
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

/// The files a person means.
pub(crate) async fn scope(state: &ApiState, of: FilesOf) -> Result<FileScope, ApiError> {
    Ok(match of {
        FilesOf::ReleaseGroup(g) => FileScope::Group(named(state, g, "album").await?),
        FilesOf::Release(r) => FileScope::Release(named(state, r, "edition").await?),
        FilesOf::Recording(r) => FileScope::Recording(named(state, r, "song").await?),
        FilesOf::Artist(a) => FileScope::Artist(named(state, a, "artist").await?),
        FilesOf::Folder(path) if path.trim_matches('/').is_empty() => {
            return Err(ApiError::Invalid("a folder has a name".into()));
        }
        FilesOf::Folder(path) => FileScope::Folder(path.trim_matches('/').to_owned()),
        FilesOf::Everything => FileScope::Everything,
    })
}

/// The files of `of` and of all of `also`.
async fn scopes(state: &ApiState, of: FilesOf, also: Vec<FilesOf>) -> Result<Vec<FileScope>, ApiError> {
    if also.len() >= MOST_REFS {
        return Err(ApiError::Invalid(format!("at most {MOST_REFS} songs or albums at once")));
    }
    let mut scopes = Vec::with_capacity(also.len() + 1);
    for of in std::iter::once(of).chain(also) {
        scopes.push(scope(state, of).await?);
    }
    Ok(scopes)
}

/// Where the values come from: one of the three, the usual fields without any.
fn fill(body: &mut TagWriteIn) -> Result<Fill, ApiError> {
    let invalid = |why: &str| Err(ApiError::Invalid(why.into()));
    match (body.set.take(), body.fields.take(), body.each.take()) {
        (Some(set), None, None) if set.is_empty() => invalid("`set` names no tag"),
        (Some(set), None, None) => Ok(Fill::Typed(set)),
        (None, Some(fields), None) if fields.is_empty() => invalid("`fields` names no tag"),
        (None, Some(fields), None) => Ok(Fill::Library(fields)),
        (None, None, Some(each)) if each.is_empty() => invalid("`each` names no file"),
        (None, None, Some(each)) => {
            let named = each.len();
            let each: HashMap<_, _> = each.into_iter().map(|e| (e.file, e.set)).collect();
            if each.len() == named { Ok(Fill::Each(each)) } else { invalid("`each` names a file twice") }
        }
        (None, None, None) => Ok(Fill::Library(USUAL.to_vec())),
        _ => invalid("only one of `set`, `fields` and `each`"),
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

fn file(i: OpItem, back: &HashSet<i64>) -> TagWriteFileDto {
    let taken_back = back.contains(&i.item.file);
    let changes = match i.item.change {
        ItemChange::Tags { changes } => changes,
        ItemChange::Move { .. } => Vec::new(),
    };
    TagWriteFileDto {
        seq: i.seq,
        taken_back,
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
    let ops = state.svc().tag_writes().library_ops(OpKind::TagWrite, RECENT).await.map_err(service_err)?;
    Ok(Json(ops.into_iter().map(dto).collect()))
}

/// Which folder to look into.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct Under {
    /// Its path; none: the top of the library.
    #[serde(default)]
    under: String,
}

/// The folders right below one that have songs of the library in them, to pick files by.
#[utoipa::path(get, path = "/api/song-folders", tag = "curation", operation_id = "song_folders", params(Under),
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = [SongFolderDto]), (status = 403, body = ErrorBody)))]
pub async fn folders(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<Under>,
) -> Result<Json<Vec<SongFolderDto>>, ApiError> {
    let found = state.svc().tag_writes().song_folders(q.under.trim_matches('/')).await.map_err(service_err)?;
    Ok(Json(found.into_iter().map(|f| SongFolderDto { name: f.name, files: f.files }).collect()))
}

/// What the files of these songs or albums hold in their own tags now, to be corrected one by one. At most
/// 300 files.
#[utoipa::path(post, path = "/api/file-tags", tag = "curation", operation_id = "file_tags",
    request_body = FileTagsIn, security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = [FileTagsDto]), (status = 400, body = ErrorBody, description = "a folder without a name"),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "no files here, or too many at once")))]
pub async fn held(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<FileTagsIn>,
) -> Result<Json<Vec<FileTagsDto>>, ApiError> {
    let scopes = scopes(&state, body.of, body.also).await?;
    let rows = state.svc().tag_writes().held(&scopes, &body.fields).await.map_err(op_err)?;
    let row = |h: Held| FileTagsDto {
        file: h.file,
        path: h.path.as_path().to_string_lossy().into_owned(),
        tags: h.tags,
        note: h.note,
    };
    Ok(Json(rows.into_iter().map(row).collect()))
}

/// See what writing what the library says, values typed for all of them (`set`), or values typed for each
/// (`each`) into these files would change. Nothing is written; a preview not applied is forgotten after a day.
#[utoipa::path(post, path = "/api/tag-writes", tag = "curation", operation_id = "preview_tag_write",
    request_body = TagWriteIn, security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 201, body = TagWriteDto), (status = 400, body = ErrorBody, description = "no fields, or a folder without a name"),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "no files here, or too many at once")))]
pub async fn preview(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Json(mut body): Json<TagWriteIn>,
) -> Result<(StatusCode, Json<TagWriteDto>), ApiError> {
    let mut fill = fill(&mut body)?;
    if body.replace_cover {
        let why = "`replace_cover` goes with `cover` among `fields`";
        fill = fill.replacing().ok_or_else(|| ApiError::Invalid(why.into()))?;
    }
    let scopes = scopes(&state, body.of, body.also).await?;
    let op =
        state.svc().tag_writes().plan(&state.art, auth.principal.user().id, &scopes, &fill).await.map_err(op_err)?;
    Ok((StatusCode::CREATED, Json(dto(op))))
}

/// Which files of a tag write or a move, and where the page starts.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct Which {
    /// Only the files in this state.
    pub(crate) state: Option<ItemState>,
    /// The last page's `next`.
    pub(crate) after: Option<u32>,
}

/// One tag write (or preview): how far it is, and its files with what changes in each.
#[utoipa::path(get, path = "/api/tag-writes/{id}", tag = "curation", operation_id = "tag_write",
    params(("id" = String, Path), Which), security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = TagWritePage), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn get(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
    Query(q): Query<Which>,
) -> Result<Json<TagWritePage>, ApiError> {
    let op = state.svc().tag_writes().library_op(&id).await.map_err(service_err)?;
    let op = op.filter(|o| o.kind == OpKind::TagWrite).ok_or(ApiError::NotFound("tag write"))?;
    let items = state.svc().tag_writes().library_op_items(op.id, q.state, q.after, PAGE).await.map_err(service_err)?;
    let back = state.svc().tag_writes().library_op_given_back(op.id).await.map_err(service_err)?;
    let full = u32::try_from(items.len()).is_ok_and(|n| n == PAGE);
    let next = items.last().filter(|_| full).map(|i| i.seq);
    Ok(Json(TagWritePage { write: dto(op), files: items.into_iter().map(|i| file(i, &back)).collect(), next }))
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
    let op = state.scans.write_tags(&state.art, &id, &body.plan_hash).await.map_err(op_err)?;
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
    let op = state.scans.take_back_tags(&state.art, auth.principal.user().id, &id, None).await.map_err(op_err)?;
    Ok((StatusCode::ACCEPTED, Json(dto(op))))
}

/// Take a tag write back in some of its files, in the background: in all of these, or none when one was changed since.
/// The others keep what was written, and can be taken back later.
#[utoipa::path(post, path = "/api/tag-writes/{id}/undo-files", tag = "curation", operation_id = "undo_tag_write_files",
    params(("id" = String, Path)), request_body = TagWriteUndoFiles,
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 202, body = TagWriteDto, description = "the write that takes them back"),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "changed since, taken back already, or a read-only library")))]
pub async fn undo_files(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
    Json(body): Json<TagWriteUndoFiles>,
) -> Result<(StatusCode, Json<TagWriteDto>), ApiError> {
    let op = state
        .scans
        .take_back_tags(&state.art, auth.principal.user().id, &id, Some(&body.files))
        .await
        .map_err(op_err)?;
    Ok((StatusCode::ACCEPTED, Json(dto(op))))
}
