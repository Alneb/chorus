//! Imports over the native API (design/API-ADMIN.md §Imports):
//!
//! * **Listen history** (`/api/imports`, scope `scrobble`): export files uploaded as
//!   `multipart/form-data`, spooled to disk, then imported in a background task through the same
//!   pipeline as `chorusd import` ([`crate::ports::ListenImports`]). Progress and the per-file
//!   reports are kept **in the database** and the uploads in the spool until the job ends, so an
//!   import a restart interrupted continues ([`resume`], called by `chorusd serve`; G-002,
//!   design/API-ADMIN.md §Resumable imports). One import per user at a time.
//! * **Playlist files in the library** (`POST /api/admin/playlists/imports`, admin): a folder of
//!   the library imported as one user's playlists (`chorusd playlist import`). Admin-only (owner,
//!   session 007): it reads server folders.
//! * **The playlist-file mirror** (`POST /api/admin/playlist-files/sync`, admin): one sync now
//!   (`chorusd playlist sync`; the server also runs it on a timer).

use std::path::{Component, Path as FsPath, PathBuf};
use std::sync::Arc;

use crate::extract::Json;
use crate::extract::{Path, Query};
use crate::service_call::{service_err, sync_err};
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use chorus_domain::id::{ImportJobId, ImportJobUid, UserId};
use chorus_domain::listen::ImportFormat;
use chorus_domain::path::{LibDirs, LibRoot};
use chorus_domain::scope::{AdminScope, ScrobbleScope};
use chorus_services::model::{ImportEnd, ImportJobRow, ImportJobState};
use chorus_wire::imports::{
    ImportFileReport, ImportState, ImportStatus, ImportUpload, PlaylistDirImport, PlaylistDirReport, PlaylistSyncReport,
};
use serde::Deserialize;
use tokio::io::AsyncWriteExt;
use tracing::{info, warn};
use utoipa::IntoParams;

use crate::{ApiError, ApiState, Authed, ErrorBody};

/// The largest upload accepted (all files of one import together). Exports are streamed to
/// disk, so this bounds disk use, not memory. A 15-year Last.fm history is ~100 MB of JSON.
pub const MAX_UPLOAD: u64 = 1 << 30;

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ImportQuery {
    /// The export's format.
    format: ImportFormat,
    /// Send the listens on to your scrobble accounts too (never to the service they came from).
    /// Last.fm refuses scrobbles older than about two weeks.
    #[serde(default)]
    forward: bool,
}

fn bad_upload(e: &multer::Error) -> ApiError {
    match e {
        multer::Error::StreamSizeExceeded { .. } => ApiError::TooLarge(MAX_UPLOAD),
        e => ApiError::Invalid(format!("could not read the upload: {e}")),
    }
}

pub(crate) fn spool_failed(e: &dyn std::fmt::Display) -> ApiError {
    warn!(error = %e, "could not spool an uploaded import file");
    ApiError::Internal
}

/// The upload as a multipart stream limited to [`MAX_UPLOAD`]. Read from the raw body (not
/// axum's `Multipart`, which applies the router-wide 2 MB body limit).
pub(crate) fn form(headers: &HeaderMap, body: Body) -> Result<multer::Multipart<'static>, ApiError> {
    let content_type = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
    let boundary = multer::parse_boundary(content_type)
        .map_err(|_| ApiError::BadRequest("send the files as multipart/form-data"))?;
    let limit = multer::Constraints::new().size_limit(multer::SizeLimit::new().whole_stream(MAX_UPLOAD));
    Ok(multer::Multipart::with_constraints(body.into_data_stream(), boundary, limit))
}

/// Stream every `file` part into `dir`, as `0`, `1`… in upload order; returns the uploaded names.
pub(crate) async fn spool(mut form: multer::Multipart<'static>, dir: &FsPath) -> Result<Vec<String>, ApiError> {
    let mut files = Vec::new();
    while let Some(mut field) = form.next_field().await.map_err(|e| bad_upload(&e))? {
        if field.name() != Some("file") {
            continue;
        }
        let name = field.file_name().unwrap_or("upload").to_owned();
        // Stored under a number: the uploaded name is only a label, never a path.
        let path = dir.join(files.len().to_string());
        let mut out = tokio::fs::File::create(&path).await.map_err(|e| spool_failed(&e))?;
        while let Some(chunk) = field.chunk().await.map_err(|e| bad_upload(&e))? {
            out.write_all(&chunk).await.map_err(|e| spool_failed(&e))?;
        }
        out.flush().await.map_err(|e| spool_failed(&e))?;
        files.push(name);
    }
    if files.is_empty() {
        return Err(ApiError::BadRequest("no file: upload each export file in a part named `file`"));
    }
    Ok(files)
}

/// How many of a user's imports `GET /api/imports` lists.
const LISTED_IMPORTS: u32 = 50;

/// A job's spool directory: its files are `<ordinal>` inside.
fn job_dir(state: &ApiState, uid: ImportJobUid) -> PathBuf {
    state.ports.spool.join(format!("import-{uid}"))
}

/// A job as the API shows it: each read file's report, in order.
fn status(row: &ImportJobRow) -> ImportStatus {
    let reports = row
        .files
        .iter()
        .filter_map(|f| f.report.as_deref())
        .map(|r| serde_json::from_str::<ImportFileReport>(r).unwrap_or_default())
        .collect();
    ImportStatus {
        id: row.uid,
        format: row.format,
        state: match row.state {
            ImportJobState::Running => ImportState::Running,
            ImportJobState::Done => ImportState::Done,
            ImportJobState::Failed => ImportState::Failed,
        },
        files: u32::try_from(row.files.len()).unwrap_or(u32::MAX),
        reports,
        error: row.error.clone(),
        started_at: row.started_at,
        finished_at: row.finished_at,
    }
}

/// Import the job's files that have no report yet, in order, storing each report as it comes;
/// then end the job and remove its spool. Shared by `POST /api/imports` and [`resume`]: a file
/// a restart interrupted is simply read again (an import never stores a listen twice).
async fn run(state: Arc<ApiState>, row: ImportJobRow) {
    let (id, uid, user) = (row.id, row.uid, row.user);
    let dir = job_dir(&state, uid);
    let mut failed = None;
    for f in row.files.iter().filter(|f| f.report.is_none()) {
        let path = dir.join(f.ordinal.to_string());
        if !path.is_file() {
            failed = Some(format!(
                "{}: the uploaded file is gone; upload the files again (nothing is stored twice)",
                f.name
            ));
            break;
        }
        match state.ports.imports.import_file(user, row.format, &f.name, &path, row.forward).await {
            Ok(report) => {
                let json = serde_json::to_string(&report).unwrap_or_default();
                if let Err(e) = file_done(&state, id, f.ordinal, &json).await {
                    failed = Some(format!("{}: could not save the report: {e}", f.name));
                    break;
                }
            }
            Err(e) => {
                warn!(import = %uid, file = %f.name, error = %e, "listen import stopped");
                failed = Some(format!("{}: {e}", f.name));
                break;
            }
        }
    }
    let end = failed.map_or(ImportEnd::Done, ImportEnd::Failed);
    if let Err(e) = state.svc().imports().end_import_job(id, &end).await {
        warn!(import = %uid, error = %e, "could not record the end of a listen import");
    }
    if let Err(e) = tokio::fs::remove_dir_all(&dir).await {
        warn!(import = %uid, dir = %dir.display(), error = %e, "could not remove an import's spool");
    }
    info!(import = %uid, user = user.raw(), ?end, "listen import finished");
}

/// [`run`] with the person's own library, as their listens are matched when they play: a guest has none.
async fn run_as_theirs(state: Arc<ApiState>, row: ImportJobRow) {
    let (id, user) = (row.id, row.user);
    if let Err(e) = state.svc().as_seen_by(user, Box::pin(run(state.clone(), row))).await {
        warn!(user = user.raw(), error = %e, "listen import: whose library it is couldn't be read");
        let end = ImportEnd::Failed("your library couldn't be read; send the files again".into());
        if let Err(e) = state.svc().imports().end_import_job(id, &end).await {
            warn!(user = user.raw(), error = %e, "could not record the end of a listen import");
        }
    }
}

async fn file_done(state: &ApiState, id: ImportJobId, ordinal: u32, report: &str) -> Result<(), String> {
    state.svc().imports().import_file_done(id, ordinal, report).await.map_err(|e| e.to_string())
}

/// Continue every import a restart interrupted (G-002). `chorusd serve` calls it once at
/// start-up, after the ports are wired; each job runs in its own background task.
pub async fn resume(state: &Arc<ApiState>) {
    match state.svc().imports().running_import_jobs().await {
        Ok(jobs) => {
            for row in jobs {
                let left = row.files.iter().filter(|f| f.report.is_none()).count();
                info!(import = %row.uid, user = row.user.raw(), files_left = left, "resuming an interrupted listen import");
                tokio::spawn(run_as_theirs(state.clone(), row));
            }
        }
        Err(e) => warn!(error = %e, "could not read the interrupted listen imports; they stay as they are"),
    }
}

/// Import a listening history from export files (multipart, each in a part named `file`). Runs
/// in the background; poll `GET /api/imports/{id}`. Imported listens are forwarded
/// only with `forward=true`, and importing the same files again stores nothing twice. A restart doesn't lose it: the server
/// continues it when it starts again.
#[utoipa::path(post, operation_id = "import_start", path = "/api/imports", tag = "imports", params(ImportQuery),
    request_body(content = ImportUpload, content_type = "multipart/form-data"),
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 202, body = ImportStatus), (status = 400, body = ErrorBody, description = "no file, or a broken upload"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "an import of yours is still running"),
        (status = 413, description = "over 1 GiB")))]
pub async fn start(
    State(state): State<Arc<ApiState>>,
    auth: Authed<ScrobbleScope>,
    Query(q): Query<ImportQuery>,
    headers: HeaderMap,
    body: Body,
) -> Result<(StatusCode, Json<ImportStatus>), ApiError> {
    let user = auth.principal.user().id;
    if running(&state, user).await? {
        return Err(ApiError::Conflict("an import of yours is still running; wait for it to finish".into()));
    }
    std::fs::create_dir_all(&state.ports.spool).map_err(|e| spool_failed(&e))?;
    let upload =
        tempfile::Builder::new().prefix("upload-").tempdir_in(&state.ports.spool).map_err(|e| spool_failed(&e))?;
    let names = spool(form(&headers, body)?, upload.path()).await?;
    // From here on it goes on without the client: one that leaves now would leave a job nobody runs, and
    // the next import refused until a restart.
    let begun = tokio::spawn(begin(state, user, q, upload, names)).await;
    let shown = begun.map_err(|e| spool_failed(&e))??;
    Ok((StatusCode::ACCEPTED, Json(shown)))
}

/// Make the uploaded files a job and run it.
async fn begin(
    state: Arc<ApiState>,
    user: UserId,
    q: ImportQuery,
    upload: tempfile::TempDir,
    names: Vec<String>,
) -> Result<ImportStatus, ApiError> {
    // The database decides "one running import per user" (two uploads may finish at once).
    let (id, uid) =
        state.svc().imports().create_import_job(user, q.format, &names, q.forward).await.map_err(service_err)?;
    // The spool becomes the job's: kept (not a temp dir) so a restart can continue it.
    if let Err(e) = std::fs::rename(upload.path(), job_dir(&state, uid)) {
        let end = ImportEnd::Failed("the uploaded files could not be kept".into());
        state.svc().imports().end_import_job(id, &end).await.map_err(service_err)?;
        return Err(spool_failed(&e));
    }
    let row = state.svc().imports().import_job(user, uid).await.map_err(service_err)?.ok_or(ApiError::Internal)?;
    info!(import = %uid, user = user.raw(), format = %q.format, files = names.len(), forward = q.forward, "listen import started");
    let shown = status(&row);
    tokio::spawn(run_as_theirs(state, row));
    Ok(shown)
}

async fn running(state: &ApiState, user: UserId) -> Result<bool, ApiError> {
    let jobs = state.svc().imports().import_jobs(user, 1).await.map_err(service_err)?;
    Ok(jobs.first().is_some_and(|j| j.state == ImportJobState::Running))
}

/// The caller's imports, newest first (the last 50).
#[utoipa::path(get, operation_id = "import_list", path = "/api/imports", tag = "imports",
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = Vec<ImportStatus>), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn list(
    State(state): State<Arc<ApiState>>,
    auth: Authed<ScrobbleScope>,
) -> Result<Json<Vec<ImportStatus>>, ApiError> {
    let user = auth.principal.user().id;
    let rows = state.svc().imports().import_jobs(user, LISTED_IMPORTS).await.map_err(service_err)?;
    Ok(Json(rows.iter().map(status).collect()))
}

/// One import: its progress, and each file's report.
#[utoipa::path(get, operation_id = "import_get", path = "/api/imports/{id}", tag = "imports",
    params(("id" = ImportJobUid, Path, description = "the import id")),
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = ImportStatus), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "no import of yours by this id")))]
pub async fn get(
    State(state): State<Arc<ApiState>>,
    auth: Authed<ScrobbleScope>,
    Path(id): Path<ImportJobUid>,
) -> Result<Json<ImportStatus>, ApiError> {
    let row = state.svc().imports().import_job(auth.principal.user().id, id).await.map_err(service_err)?;
    row.map(|r| Json(status(&r))).ok_or(ApiError::NotFound("import"))
}

/// `dir` as a folder of the library: the first library directory that has it, oldest first. `..`,
/// absolute paths and symlinks leading out of the directory are refused.
fn library_dir(dirs: &LibDirs, dir: &str) -> Result<PathBuf, ApiError> {
    // Only trailing slashes go: a leading one makes the path absolute, which is refused.
    let rel = FsPath::new(dir.trim().trim_end_matches('/'));
    if rel.components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir)) {
        return Err(ApiError::Invalid("give a folder relative to a library directory, without `..`".into()));
    }
    let inside = |root: &LibRoot| {
        // Not canonical: the importer matches it against the library directories as stored.
        let full = root.as_path().join(rel);
        let (canon, canon_root) = (full.canonicalize().ok()?, root.as_path().canonicalize().ok()?);
        (canon.starts_with(&canon_root) && canon.is_dir()).then_some(full)
    };
    dirs.roots().find_map(inside).ok_or(ApiError::NotFound("folder in the library"))
}

/// Import the playlist files (JSPF, XSPF, M3U8, NSP) under a folder of the library as one user's
/// playlists (the admin's own unless `owner` names another), where they are. Safe to run again:
/// unchanged files are skipped, changed ones refresh their playlist, deleted imports stay
/// deleted. Writes nothing to the library.
#[utoipa::path(post, operation_id = "admin_import_playlist_dir", path = "/api/admin/playlists/imports", tag = "admin", request_body = PlaylistDirImport,
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = PlaylistDirReport), (status = 400, body = ErrorBody, description = "not a relative path"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "no such folder in the library, or no such owner")))]
pub async fn playlist_dir(
    State(state): State<Arc<ApiState>>,
    auth: Authed<AdminScope>,
    Json(body): Json<PlaylistDirImport>,
) -> Result<Json<PlaylistDirReport>, ApiError> {
    let owner = match &body.owner {
        Some(user) => crate::accounts::named(&state, *user).await?.id,
        None => auth.principal.user().id,
    };
    let dirs = state.svc().settings().lib_dirs().await.map_err(service_err)?;
    let dir = library_dir(&dirs, &body.dir)?;
    let places =
        state.svc().playlists().configured_places().await.map_err(service_err)?.ok_or(ApiError::NotFound("library"))?;
    let r = state.svc().playlists().import_dir(&places, owner, &dir).await.map_err(sync_err)?;
    Ok(Json(PlaylistDirReport {
        files: r.files,
        siblings_skipped: r.siblings_skipped,
        created: r.created,
        refreshed: r.refreshed,
        unchanged: r.unchanged,
        unreadable: r.unreadable,
        deleted: r.deleted,
        entries: r.entries,
        unresolved: r.unresolved,
        linked: r.linked,
    }))
}

/// Sync the playlist-file mirror now: write every playlist to `Playlists/<owner>/` and read back
/// edits made to those files outside chorus. Waits for a sync already running.
#[utoipa::path(post, operation_id = "admin_sync_playlist_files", path = "/api/admin/playlist-files/sync", tag = "admin",
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = PlaylistSyncReport), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "a file could not be written (a read-only library?)")))]
pub async fn sync_playlist_files(
    State(state): State<Arc<ApiState>>,
    _: Authed<AdminScope>,
) -> Result<Json<PlaylistSyncReport>, ApiError> {
    let r = state.svc().playlists().sync_files().await.map_err(sync_err)?;
    Ok(Json(PlaylistSyncReport {
        written: r.written,
        unchanged: r.unchanged,
        removed: r.removed,
        edits_read: r.edits_read,
        conflicts: r.conflicts,
        entries_added: r.entries_added,
        entries_removed: r.entries_removed,
    }))
}
