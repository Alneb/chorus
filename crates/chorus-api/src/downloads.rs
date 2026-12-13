//! Owning streamed songs [G-168]: ask for their files, see how far they are. Files land in the shared
//! library, so this takes the right to curate it.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use chorus_domain::entity::Recording;
use chorus_domain::id::RecordingUid;
use chorus_domain::scope::CurateScope;
use chorus_services::model::DownloadState;
use chorus_wire::downloads::{AskDownloads, DownloadDto, DownloadStateDto, DownloadsAsked, DownloadsDto};

use crate::extract::Json;
use crate::found::{self, Found};
use crate::library::{Urls, track_dto};
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

const fn state_dto(s: DownloadState) -> DownloadStateDto {
    match s {
        DownloadState::Waiting => DownloadStateDto::Waiting,
        DownloadState::Filed => DownloadStateDto::Filed,
        DownloadState::Done => DownloadStateDto::Done,
        DownloadState::Failed => DownloadStateDto::Failed,
    }
}

/// The songs asked for, whoever asked, the last first.
#[utoipa::path(get, path = "/api/downloads", tag = "curation", operation_id = "downloads",
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = DownloadsDto), (status = 403, body = ErrorBody)))]
pub async fn downloads(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<DownloadsDto>, ApiError> {
    let svc = state.svc();
    let rows = svc.downloads().list().await.map_err(service_err)?;
    let songs: Vec<_> = rows.iter().map(|r| r.recording).collect();
    let uids = found::uid_map(&state, &songs).await?;
    let mut tracks = svc.playlists().playable_tracks(&songs).await.map_err(service_err)?;
    let urls = Urls::for_principal(&auth.principal);
    let items = rows.into_iter().filter_map(|r| {
        Some(DownloadDto {
            recording: *uids.get(&r.recording)?,
            track: tracks.remove(&r.recording).map(|t| track_dto(&state, &urls, &t)),
            state: state_dto(r.state),
            reason: r.reason,
            asked_at: r.asked,
        })
    });
    let settings = svc.settings().server_settings().await.map_err(service_err)?;
    Ok(Json(DownloadsDto { read_only: settings.library_writes.is_read_only(), items: items.collect() }))
}

/// Fetch these songs into the library as files, in the background.
#[utoipa::path(post, path = "/api/downloads", tag = "curation", operation_id = "ask_downloads",
    request_body = AskDownloads,
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = DownloadsAsked), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody)))]
pub async fn ask_downloads(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<AskDownloads>,
) -> Result<Json<DownloadsAsked>, ApiError> {
    let mut songs = Vec::with_capacity(body.recordings.len());
    for uid in body.recordings {
        songs.push(found::live(&state, uid).await?);
    }
    let user = auth.principal.user().id;
    let waiting = state.svc().downloads().ask_downloads(user, &songs).await.map_err(service_err)?;
    state.discover.downloads_wake().notify_one();
    Ok(Json(DownloadsAsked { waiting }))
}

/// Take a song off the list. A file it already became stays.
#[utoipa::path(delete, path = "/api/downloads/{id}", tag = "curation", operation_id = "forget_download",
    params(("id" = RecordingUid, Path)),
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 204), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn forget_download(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Recording>,
) -> Result<StatusCode, ApiError> {
    state.svc().downloads().forget_download(id).await.map_err(service_err)?;
    Ok(StatusCode::NO_CONTENT)
}
