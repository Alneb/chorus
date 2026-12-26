//! Owning streamed songs [G-168]: ask for their files, see how far they are, stop them, clear the
//! history. Files land in the shared library, so this takes the right to curate it; the preview
//! of a download pattern belongs to the server's settings, so it takes an admin.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use chorus_domain::download::DownloadFormat;
use chorus_domain::entity::Recording;
use chorus_domain::id::{RecordingId, RecordingUid, UserId};
use chorus_domain::naming::{EXAMPLE, NamePattern};
use chorus_domain::scope::{AdminScope, Scope};
use chorus_services::budget::{self, What, Who};
use chorus_services::downloads::{self, Progress, Step};
use chorus_services::invidious;
use chorus_services::model::DownloadState;
use chorus_wire::downloads::{
    AskDownloads, ClearDownloads, DownloadDto, DownloadNowDto, DownloadPauseDto, DownloadStateDto, DownloadStepDto,
    DownloadTroubleDto, DownloadsAsked, DownloadsDto, PatternPreview, PreviewPattern,
};

use crate::extract::Json;
use crate::found::{self, Found};
use crate::library::track_dto;
use crate::media::Urls;
use crate::service_call::service_err;
use crate::{Adder, ApiError, ApiState, Authed, ErrorBody};

const fn state_dto(s: DownloadState) -> DownloadStateDto {
    match s {
        DownloadState::Waiting => DownloadStateDto::Waiting,
        DownloadState::Filed => DownloadStateDto::Filed,
        DownloadState::Done => DownloadStateDto::Done,
        DownloadState::Failed => DownloadStateDto::Failed,
    }
}

const fn step_dto(s: Step) -> DownloadStepDto {
    match s {
        Step::Resolving => DownloadStepDto::Resolving,
        Step::Fetching => DownloadStepDto::Fetching,
        Step::Converting => DownloadStepDto::Converting,
        Step::Filing => DownloadStepDto::Filing,
    }
}

/// `path` relative to the library directory it is in (absolute when it is in none).
fn shown_path(dirs: &[chorus_services::model::LibraryDirRow], path: String) -> String {
    if let Some(inside) = dirs.iter().find_map(|d| path.strip_prefix(d.path.as_str())?.strip_prefix('/')) {
        return inside.to_owned();
    }
    path
}

/// The song being fetched now.
pub(crate) async fn now(state: &ApiState) -> Result<Option<DownloadNowDto>, ApiError> {
    let progress: Option<Progress> = state.discover.downloads_board().progress(state.discover.stream_cache());
    let Some(p) = progress else { return Ok(None) };
    // Another library's is nobody's business here.
    if !state.svc().downloads().is_downloading(p.song).await.map_err(service_err)? {
        return Ok(None);
    }
    // Gone with a merge or a delete meanwhile: nothing to name.
    let recording = found::uid_map(state, &[p.song]).await?.remove(&p.song);
    Ok(recording.map(|recording| DownloadNowDto {
        recording,
        step: step_dto(p.step),
        bytes: p.bytes,
        total: p.total,
        started_at: p.started,
        elapsed_ms: p.elapsed_ms,
    }))
}

/// Whether YouTube isn't asked for downloads now, why and until when.
fn pause() -> Option<DownloadPauseDto> {
    let youtube = budget::shared()?;
    let until = youtube.shut(Who::Later, What::Play)?;
    let refused = youtube.spent().paused_until.is_some();
    // Then the Invidious sites are asked, if there are any.
    let until = match invidious::shared().filter(|_| refused) {
        Some(sites) => until.min(sites.shut(Who::Later)?),
        None => until,
    };
    let says = if refused {
        "YouTube refuses this server for now, so downloads from it wait. Songs you play go first."
    } else {
        "YouTube was asked enough for this hour, so downloads from it wait a little."
    };
    Some(DownloadPauseDto { until, says: says.into() })
}

/// The queue with the song being fetched now, then the history and the failures.
#[utoipa::path(get, path = "/api/downloads", tag = "curation", operation_id = "downloads",
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = DownloadsDto), (status = 403, body = ErrorBody)))]
pub async fn downloads(Adder(who): Adder, State(state): State<Arc<ApiState>>) -> Result<Json<DownloadsDto>, ApiError> {
    let svc = state.svc();
    let rows = svc.downloads().list().await.map_err(service_err)?;
    let now = now(&state).await?;
    let songs: Vec<_> = rows.iter().map(|r| r.recording).collect();
    let uids = found::uid_map(&state, &songs).await?;
    let mut tracks = svc.playlists().playable_tracks(&songs).await.map_err(service_err)?;
    let dirs = svc.settings().library_dirs().await.map_err(service_err)?;
    let urls = Urls::for_principal(&who);
    let mut facts = svc.downloads().facts().await.map_err(service_err)?;
    let several = svc.accounts().users().await.map_err(service_err)?.len() > 1;
    let items = rows.into_iter().filter_map(|r| {
        let facts = facts.remove(&r.recording).unwrap_or_default();
        let trouble = r.reason.as_deref().map(downloads::plainly);
        Some(DownloadDto {
            recording: *uids.get(&r.recording)?,
            track: tracks.remove(&r.recording).map(|t| track_dto(&state, &urls, &t)),
            state: state_dto(r.state),
            reason: r.reason,
            asked_at: r.asked,
            finished_at: r.finished,
            path: r.path.map(|p| shown_path(&dirs, p)),
            format: r.format,
            attempts: r.attempts,
            next_at: r.next,
            from: facts.from,
            by: facts.by.filter(|_| several),
            size: facts.size,
            trouble: trouble.map(|(says, help)| DownloadTroubleDto { says: says.into(), help: help.into() }),
        })
    });
    let items = items.collect();
    let settings = svc.settings().library_settings().await.map_err(service_err)?;
    let on_disk = match downloads::folder(&dirs, settings.download_dir.as_deref()) {
        Ok(at) => crate::status::free_at(at.path().to_owned()).await,
        Err(_) => None,
    };
    let left = svc.libraries().library_left().await.map_err(service_err)?;
    let free_bytes = [on_disk, left].into_iter().flatten().min();
    Ok(Json(DownloadsDto {
        read_only: settings.library_writes.is_read_only(),
        items,
        now,
        format: settings.download_format,
        free_bytes,
        each_ms: state.discover.downloads_board().each_ms(),
        pause: pause(),
        most_tries: downloads::TRIES,
    }))
}

/// Fetch these songs into the library as files, in the background. Asking again for a failed
/// or finished one tries it again. An album the caller bought at Bandcamp comes from there, whole.
#[utoipa::path(post, path = "/api/downloads", tag = "curation", operation_id = "ask_downloads",
    request_body = AskDownloads,
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = DownloadsAsked), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody)))]
pub async fn ask_downloads(
    Adder(who): Adder,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<AskDownloads>,
) -> Result<Json<DownloadsAsked>, ApiError> {
    let into = match body.library {
        Some(_) if !who.allows(Scope::Admin) => return Err(ApiError::Forbidden(Scope::Admin)),
        Some(uid) => Some(found::named(&state, uid, "library").await?),
        None => None,
    };
    let mut songs = Vec::with_capacity(body.recordings.len());
    // A whole album or playlist: one song gone since the page was read doesn't refuse the others.
    let mut gone = None;
    for uid in body.recordings {
        match found::live(&state, uid).await {
            Ok(song) => songs.push(song),
            Err(e @ ApiError::NotFound(_)) => gone = Some(e),
            Err(e) => return Err(e),
        }
    }
    if let Some(e) = gone.filter(|_| songs.is_empty()) {
        return Err(e);
    }
    let user = who.user().id;
    let waiting = if let Some(library) = into {
        let svc = state.svc().downloads();
        let waiting = svc.ask_downloads_into(library, user, &songs, body.format).await.map_err(service_err)?;
        state.discover.downloads_wake().notify_one();
        waiting
    } else {
        let asked = ask(&state, user, &songs, body.format).await?;
        asked.waiting + asked.bought
    };
    Ok(Json(DownloadsAsked { waiting }))
}

/// What came of asking for songs' files.
pub(crate) struct Asked {
    /// Songs that are downloaded one by one.
    pub waiting: u32,
    /// Songs that come from Bandcamp, with the album they were bought on.
    pub bought: u32,
}

/// Fetch these songs into the asker's library.
pub(crate) async fn ask(
    state: &ApiState,
    user: UserId,
    songs: &[RecordingId],
    format: Option<DownloadFormat>,
) -> Result<Asked, ApiError> {
    let left = state.bandcamp.instead(user, songs).await.map_err(crate::bandcamp::bandcamp_err)?;
    let bought = u32::try_from(songs.len() - left.len()).unwrap_or(u32::MAX);
    let svc = state.svc().downloads();
    let waiting =
        if left.is_empty() { 0 } else { svc.ask_downloads(user, &left, format).await.map_err(service_err)? };
    state.discover.downloads_wake().notify_one();
    Ok(Asked { waiting, bought })
}

/// Take a song off the list; one being fetched now stops. Its file in the library stays. One
/// whose file waits for a scan is refused: without its place here it would join as another song.
#[utoipa::path(delete, path = "/api/downloads/{id}", tag = "curation", operation_id = "forget_download",
    params(("id" = RecordingUid, Path)),
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 204), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody)))]
pub async fn forget_download(
    _: Adder,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Recording>,
) -> Result<StatusCode, ApiError> {
    state.svc().downloads().forget_download(id).await.map_err(service_err)?;
    state.discover.downloads_board().stop(id);
    Ok(StatusCode::NO_CONTENT)
}

/// Take the finished downloads of one kind off the list: `done` (the history) or `failed`.
#[utoipa::path(post, path = "/api/downloads/clear", tag = "curation", operation_id = "clear_downloads",
    request_body = ClearDownloads,
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = DownloadsAsked, description = "`waiting`: how many went"), (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody)))]
pub async fn clear_downloads(
    _: Adder,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<ClearDownloads>,
) -> Result<Json<DownloadsAsked>, ApiError> {
    let which = match body.state {
        DownloadStateDto::Done => DownloadState::Done,
        DownloadStateDto::Failed => DownloadState::Failed,
        DownloadStateDto::Waiting | DownloadStateDto::Filed => {
            return Err(ApiError::Invalid("only `done` and `failed` downloads are cleared".into()));
        }
    };
    let gone = state.svc().downloads().clear_downloads(which).await.map_err(service_err)?;
    Ok(Json(DownloadsAsked { waiting: gone }))
}

/// Where a download pattern would put a song (an example), or why it can't be used.
#[utoipa::path(post, path = "/api/downloads/preview", tag = "admin", operation_id = "preview_download_pattern",
    request_body = PreviewPattern,
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = PatternPreview), (status = 403, body = ErrorBody)))]
pub async fn preview(
    _auth: Authed<AdminScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<PreviewPattern>,
) -> Result<Json<PatternPreview>, ApiError> {
    let svc = state.svc();
    let settings = svc.settings().library_settings().await.map_err(service_err)?;
    let dirs = svc.settings().library_dirs().await.map_err(service_err)?;
    let folder = chorus_services::downloads::folder(&dirs, settings.download_dir.as_deref());
    let format = body.format.unwrap_or(settings.download_format);
    // The example streams Opus, as YouTube Music does.
    let ending = format.making(chorus_domain::download::Kind::Opus).kind().ending();
    let pattern = match body.pattern.filter(|p| !p.trim().is_empty()) {
        Some(text) => NamePattern::parse(&text),
        None => Ok(settings.download_pattern()),
    };
    Ok(Json(match pattern {
        Ok(p) => PatternPreview {
            example: Some(p.place(&EXAMPLE).display(ending)),
            problem: folder.as_ref().err().map(ToString::to_string),
            folder: folder.ok().map(|f| f.path().to_string_lossy().into_owned()),
        },
        Err(e) => PatternPreview {
            example: None,
            problem: Some(e.to_string()),
            folder: folder.ok().map(|f| f.path().to_string_lossy().into_owned()),
        },
    }))
}
