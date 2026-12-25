//! The server's libraries, admin: list, make, change, take away, and give one to somebody [G-041].

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use chorus_domain::entity::Library;
use chorus_domain::id::UserUid;
use chorus_domain::scope::AdminScope;
use chorus_services::libraries::Change;
use chorus_services::model::LibraryOverview;
use chorus_wire::settings::{LibrariesDto, LibraryDto, LibraryPatch, NewLibrary, SetLibrary};
use tracing::{debug, info};

use crate::accounts::named;
use crate::extract::Json;
use crate::found::{self, Found};
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

fn dto(l: LibraryOverview) -> LibraryDto {
    LibraryDto {
        id: l.uid,
        name: l.name,
        folders: l.folders,
        files: l.files,
        bytes: l.bytes,
        people: l.people,
        download_dir: l.download_dir,
        download_pattern: l.download_pattern,
        space_limit: l.space_limit,
    }
}

async fn all(state: &ApiState) -> Result<Json<LibrariesDto>, ApiError> {
    let svc = state.svc().libraries();
    let libraries = svc.library_overviews().await.map_err(service_err)?.into_iter().map(dto).collect();
    let beside = svc.home().await.map_err(service_err)?.map(|at| at.to_string_lossy().into_owned());
    Ok(Json(LibrariesDto { libraries, beside, problem: svc.why_waiting().await.map_err(service_err)? }))
}

/// Every library, with its folders, what they hold and who uses it.
#[utoipa::path(get, path = "/api/admin/libraries", tag = "admin", operation_id = "admin_libraries",
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = LibrariesDto), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn list(_: Authed<AdminScope>, State(state): State<Arc<ApiState>>) -> Result<Json<LibrariesDto>, ApiError> {
    all(&state).await
}

/// Make a library, and give it to somebody; answers them all. From the second one on everybody sees only their own.
#[utoipa::path(post, path = "/api/admin/libraries", tag = "admin", operation_id = "admin_add_library",
    request_body = NewLibrary,
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = LibrariesDto), (status = 400, body = ErrorBody, description = "no name, or a folder that can't be one, or lies in another library's"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn add(
    auth: Authed<AdminScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<NewLibrary>,
) -> Result<Json<LibrariesDto>, ApiError> {
    let person = match body.person {
        Some(uid) => Some(named(&state, uid).await?),
        None => None,
    };
    state.svc().libraries().make(&body.name, &body.path, person.as_ref().map(|p| p.id)).await.map_err(service_err)?;
    // A guest who gets a library brings the albums they saved.
    state.discover.saves_wake().notify_one();
    info!(admin = %auth.principal.user().name, library = %body.name, path = %body.path, "library made");
    // Open sockets look again at what they may tell.
    state.logouts.send_modify(|n| *n += 1);
    if let Err(e) = state.scans.start() {
        debug!("the new library's folder waits for the next scan: {e}");
    }
    all(&state).await
}

/// Change a library's name, where its downloads go and how they are named, or the space it may take; answers them all.
#[utoipa::path(patch, path = "/api/admin/libraries/{id}", tag = "admin", operation_id = "admin_set_library",
    params(("id" = chorus_domain::id::LibraryUid, Path)), request_body = LibraryPatch,
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = LibrariesDto), (status = 400, body = ErrorBody, description = "a folder outside the library, or a pattern that isn't one"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn set(
    auth: Authed<AdminScope>,
    Found { id, uid }: Found<Library>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<LibraryPatch>,
) -> Result<Json<LibrariesDto>, ApiError> {
    let LibraryPatch { name, download_dir, download_pattern, space_limit } = body;
    let change = Change { name, download_dir, download_pattern, space_limit };
    state.svc().libraries().change(id, change).await.map_err(service_err)?;
    info!(admin = %auth.principal.user().name, library = %uid, "library changed");
    all(&state).await
}

/// Forget a library nobody uses; its files stay where they are. Answers the rest.
#[utoipa::path(delete, path = "/api/admin/libraries/{id}", tag = "admin", operation_id = "admin_remove_library",
    params(("id" = chorus_domain::id::LibraryUid, Path)),
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = LibrariesDto), (status = 400, body = ErrorBody, description = "the first one, or somebody uses it"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn remove(
    auth: Authed<AdminScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, uid }: Found<Library>,
) -> Result<Json<LibrariesDto>, ApiError> {
    state.svc().libraries().remove_library(id).await.map_err(service_err)?;
    info!(admin = %auth.principal.user().name, library = %uid, "library taken away");
    all(&state).await
}

/// Give somebody another library to use. A guest is one no more.
#[utoipa::path(put, path = "/api/admin/users/{user}/library", tag = "admin", operation_id = "admin_use_library",
    params(("user" = UserUid, Path, description = "the user")), request_body = SetLibrary,
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 204), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn give(
    auth: Authed<AdminScope>,
    State(state): State<Arc<ApiState>>,
    Path(user): Path<UserUid>,
    Json(body): Json<SetLibrary>,
) -> Result<StatusCode, ApiError> {
    let user = named(&state, user).await?;
    let library = found::named(&state, body.library, "library").await?;
    if !state.svc().libraries().use_library(user.id, library).await.map_err(service_err)? {
        return Err(ApiError::NotFound("user"));
    }
    state.discover.saves_wake().notify_one();
    state.logouts.send_modify(|n| *n += 1);
    info!(admin = %auth.principal.user().name, user = %user.name, library = %body.library, "library given");
    Ok(StatusCode::NO_CONTENT)
}
