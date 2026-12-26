//! Playlists from another service's export, for anybody with an account, guests too: the file is looked at, its playlists
//! are listed, and those chosen become the caller's.

use std::collections::HashSet;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use chorus_domain::playlist::Access;
use chorus_domain::scope::PlaylistsScope;
use chorus_services::playlist_files::exports::{ExportError, Found, found};
use chorus_wire::imports::{BringPlaylist, ExportFound, ExportedPlaylist, ImportUpload};
use chorus_wire::playlists::PlaylistDto;

use crate::extract::{Json, Path};
use crate::imports::{form, spool, spool_failed};
use crate::playlists::playlist_dto;
use crate::service_call::{service_err, sync_err};
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// Look for playlists in the files of an export: Exportify's, Spotify's "Account data", Google Takeout's, a converter's
/// CSV, or playlist files. Nothing is brought in yet.
#[utoipa::path(post, operation_id = "look_at_export", path = "/api/playlists/exports", tag = "playlists",
    request_body(content = ImportUpload, content_type = "multipart/form-data"),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = ExportFound), (status = 400, body = ErrorBody, description = "no file, or one that can't be read"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody), (status = 413, description = "over 1 GiB")))]
pub async fn look(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<ExportFound>, ApiError> {
    let user = auth.principal.user().id;
    std::fs::create_dir_all(&state.ports.spool).map_err(|e| spool_failed(&e))?;
    let upload =
        tempfile::Builder::new().prefix("export-").tempdir_in(&state.ports.spool).map_err(|e| spool_failed(&e))?;
    let names = spool(form(&headers, body)?, upload.path()).await?;
    let read = tokio::task::spawn_blocking(move || {
        let mut all = Vec::<Found>::new();
        for (i, name) in names.iter().enumerate() {
            all.extend(found(name, &upload.path().join(i.to_string()))?);
        }
        Ok::<_, ExportError>(all)
    });
    let all = read.await.map_err(|e| spool_failed(&e))?.map_err(|e| ApiError::Invalid(e.to_string()))?;
    let rows = state.svc().playlists().playlists(user).await.map_err(service_err)?;
    let own: HashSet<String> = rows.into_iter().filter(|p| p.access == Access::Owner).map(|p| p.name).collect();
    let playlists = all
        .iter()
        .map(|f| ExportedPlaylist {
            name: f.name.clone(),
            songs: u32::try_from(f.doc.entries.len()).unwrap_or(u32::MAX),
            there: own.contains(&f.name),
        })
        .collect();
    Ok(Json(ExportFound { id: state.ports.keep_export(user, all), playlists }))
}

/// Make one of the playlists found the caller's. Songs the library lacks are looked for in the background and stream.
#[utoipa::path(post, operation_id = "bring_playlist", path = "/api/playlists/exports/{id}", tag = "playlists",
    params(("id" = String, Path, description = "of the export looked at")), request_body = BringPlaylist,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 201, body = PlaylistDto), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "the export is no longer kept: look at it again")))]
pub async fn bring(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
    Json(body): Json<BringPlaylist>,
) -> Result<(StatusCode, Json<PlaylistDto>), ApiError> {
    let user = auth.principal.user().id;
    let kept = state.ports.export(user, &id).ok_or(ApiError::NotFound("export"))?;
    let at = usize::try_from(body.playlist).unwrap_or(usize::MAX);
    if at >= kept.len() {
        return Err(ApiError::NotFound("playlist in that export"));
    }
    // It goes on without the client: a long one takes a while, and half a playlist helps nobody.
    let work = {
        let state = state.clone();
        async move { state.svc().playlists().bring(user, &kept[at]).await }
    };
    let made = tokio::spawn(work).await.map_err(|_| ApiError::Internal)?.map_err(sync_err)?;
    Ok((StatusCode::CREATED, Json(playlist_dto(&state, &auth.principal, made).await?)))
}
