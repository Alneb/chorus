//! Playlists from another service's export, for anybody with an account, guests too: the file is looked at, its playlists
//! are listed, and those chosen become the caller's.

use std::collections::HashSet;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use chorus_domain::id::UserId;
use chorus_domain::listen::ImportFormat;
use chorus_domain::playlist::Access;
use chorus_domain::scope::{PlaylistsScope, Scope, ScrobbleScope};
use chorus_domain::stream::playlist_at;
use chorus_services::discover::StreamError;
use chorus_services::own_data::OwnData;
use chorus_services::playlist_files::exports::{ExportError, Found, found, from_page, history_in};
use chorus_wire::imports::{BringPlaylist, ExportFound, ExportedPlaylist, ImportUpload, PlaylistLink};
use chorus_wire::playlists::PlaylistDto;

use crate::extract::{Json, Path};
use crate::imports::{form, spool, spool_failed};
use crate::library::store_err;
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
        let (mut all, mut history) = (Vec::<Found>::new(), None);
        for (i, name) in names.iter().enumerate() {
            let file = upload.path().join(i.to_string());
            history = history.or_else(|| history_in(name, &file));
            all.extend(found(name, &file)?);
        }
        Ok::<_, ExportError>((all, history))
    });
    let (all, history) = read.await.map_err(|e| spool_failed(&e))?.map_err(|e| ApiError::Invalid(e.to_string()))?;
    listed(&state, user, all, history).await
}

/// The caller's own data as one ZIP, made while it is sent: every listen in ListenBrainz's export format, every playlist
/// of theirs as XSPF and CSV, and what they love. A key needs both scopes. Another chorus takes it at
/// `/api/playlists/exports` and `/api/imports?format=listenbrainz`.
#[utoipa::path(get, operation_id = "own_data", path = "/api/data", tag = "imports",
    security(("device_key" = ["scrobble", "playlists"]), ("session" = [])),
    responses((status = 200, description = "the archive", content_type = "application/zip"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn own_data(auth: Authed<ScrobbleScope>, State(state): State<Arc<ApiState>>) -> Result<Response, ApiError> {
    if !auth.principal.allows(Scope::Playlists) {
        return Err(ApiError::Forbidden(Scope::Playlists));
    }
    let user = auth.principal.user().id;
    Ok(OwnData::of(&state.store, user).await.map_err(|e| store_err(&e))?.answer())
}

/// The same for one playlist at YouTube or YouTube Music, by its address: a public or an unlisted one.
#[utoipa::path(post, operation_id = "look_at_playlist_link", path = "/api/playlists/exports/link", tag = "playlists",
    request_body = PlaylistLink, security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = ExportFound), (status = 400, body = ErrorBody, description = "no address of such a playlist"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "YouTube shows no such playlist"),
        (status = 502, body = ErrorBody, description = "YouTube doesn't answer now")))]
pub async fn look_at_link(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<PlaylistLink>,
) -> Result<Json<ExportFound>, ApiError> {
    let user = auth.principal.user().id;
    let at = playlist_at(&body.link)
        .ok_or(ApiError::BadRequest("that is not the address of a playlist at YouTube that others can open"))?;
    let page = state.discover.album(&at).await.map_err(|e| match e {
        StreamError::NotFound => ApiError::NotFound("playlist at YouTube that others can open"),
        e => ApiError::Upstream(e.to_string()),
    })?;
    listed(&state, user, vec![from_page(&page)], None).await
}

/// Keep what was found for `user` to choose from, and tell it.
async fn listed(
    state: &ApiState,
    user: UserId,
    all: Vec<Found>,
    history: Option<ImportFormat>,
) -> Result<Json<ExportFound>, ApiError> {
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
    Ok(Json(ExportFound { id: state.ports.keep_export(user, all), playlists, history }))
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
