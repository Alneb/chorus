//! Library directories, admin (REFACTOR-library-dirs.md): list, add, change, remove. A new
//! directory is scanned by the next scan; removing one with files needs `forget=true`.

use std::sync::Arc;

use axum::extract::{Query, State};
use chorus_domain::entity::LibraryDir;
use chorus_domain::scope::AdminScope;
use chorus_services::model::{LibraryDirRow, Removed};
use chorus_wire::settings::{LibraryDirDto, LibraryDirPatch, NewLibraryDir};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::extract::Json;
use crate::found::Found;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

fn dto(r: LibraryDirRow) -> LibraryDirDto {
    LibraryDirDto { id: r.uid, path: r.path, label: r.label, enabled: r.enabled, files: r.files }
}

async fn all(state: &ApiState) -> Result<Vec<LibraryDirDto>, ApiError> {
    Ok(state.svc().settings().library_dirs().await.map_err(service_err)?.into_iter().map(dto).collect())
}

/// Every library directory, with its file count.
#[utoipa::path(get, path = "/api/admin/library-dirs", tag = "admin", operation_id = "admin_library_dirs",
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = [LibraryDirDto]), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn list(
    _: Authed<AdminScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<LibraryDirDto>>, ApiError> {
    Ok(Json(all(&state).await?))
}

/// Add a directory; answers them all. The next scan reads it.
#[utoipa::path(post, path = "/api/admin/library-dirs", tag = "admin", operation_id = "admin_add_library_dir",
    request_body = NewLibraryDir,
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = [LibraryDirDto]), (status = 400, body = ErrorBody, description = "not an existing absolute directory, or one already"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn add(
    _: Authed<AdminScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<NewLibraryDir>,
) -> Result<Json<Vec<LibraryDirDto>>, ApiError> {
    let path = body.path.trim_end_matches('/').to_owned();
    if !std::path::Path::new(&path).is_absolute() || !std::path::Path::new(&path).is_dir() {
        return Err(ApiError::Invalid(format!("`{}` is not an existing absolute directory", body.path)));
    }
    let label = body.label.unwrap_or_else(|| path.rsplit('/').next().unwrap_or(&path).to_owned());
    state.svc().settings().add_library_dir(&path, &label).await.map_err(service_err)?;
    Ok(Json(all(&state).await?))
}

/// Change a directory's label, or whether it is scanned; answers them all.
#[utoipa::path(patch, path = "/api/admin/library-dirs/{id}", tag = "admin", operation_id = "admin_set_library_dir",
    params(("id" = chorus_domain::id::LibraryDirUid, Path)), request_body = LibraryDirPatch,
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = [LibraryDirDto]), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn set(
    _: Authed<AdminScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<LibraryDir>,
    Json(body): Json<LibraryDirPatch>,
) -> Result<Json<Vec<LibraryDirDto>>, ApiError> {
    let label = body.label;
    state.svc().settings().set_library_dir(id, label.as_deref(), body.enabled).await.map_err(service_err)?;
    Ok(Json(all(&state).await?))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct Forget {
    /// Remove a directory that still has files: they are forgotten (user-touched recordings
    /// stay, hidden). Default false.
    #[serde(default)]
    forget: bool,
}

/// Remove a directory; answers the rest.
#[utoipa::path(delete, path = "/api/admin/library-dirs/{id}", tag = "admin", operation_id = "admin_remove_library_dir",
    params(("id" = chorus_domain::id::LibraryDirUid, Path), Forget),
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = [LibraryDirDto]), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "it has files; pass forget=true")))]
pub async fn remove(
    _: Authed<AdminScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<LibraryDir>,
    Query(q): Query<Forget>,
) -> Result<Json<Vec<LibraryDirDto>>, ApiError> {
    match state.svc().settings().remove_library_dir(id, q.forget).await.map_err(service_err)? {
        Removed::Gone { .. } => Ok(Json(all(&state).await?)),
        Removed::HasFiles(n) => Err(ApiError::Conflict(format!("it has {n} files; pass forget=true to forget them"))),
    }
}
