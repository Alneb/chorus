//! Imports over the native API (design/API-ADMIN.md §Imports):
//!
//! * **Listen history** (`/api/imports`, scope `scrobble`): export files uploaded as
//!   `multipart/form-data`, spooled to disk, then imported in a background task through the same
//!   pipeline as `chorusd import` ([`crate::ports::ListenImports`]). Progress and the per-file
//!   reports are kept **in memory** (an import is idempotent, so one lost to a restart is simply
//!   uploaded again); one import per user at a time.
//! * **Playlist files in the library** (`POST /api/admin/playlists/imports`, admin): a folder of
//!   the library imported as one user's playlists (`chorusd playlist import`). Admin-only (owner,
//!   session 007): it reads server folders.
//! * **The playlist-file mirror** (`POST /api/admin/playlist-files/sync`, admin): one sync now
//!   (`chorusd playlist sync`; the server also runs it on a timer).

use std::path::{Component, Path as FsPath, PathBuf};
use std::sync::Arc;

use crate::extract::Json;
use crate::extract::{Path, Query};
use crate::store_call::store_err;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use chorus_domain::id::UserId;
use chorus_domain::listen::ImportSource;
use chorus_domain::scope::{AdminScope, ScrobbleScope};
use chorus_domain::time::UnixMs;
use chorus_services::playlist_files::import::import_dir;
use chorus_services::playlist_files::places::Places;
use chorus_services::playlist_files::sync::{SyncError, sync_configured};
use chorus_wire::imports::{
    ImportId, ImportState, ImportStatus, ImportUpload, PlaylistDirImport, PlaylistDirReport, PlaylistSyncReport,
};
use serde::Deserialize;
use tokio::io::AsyncWriteExt;
use tracing::{info, warn};
use utoipa::IntoParams;

use crate::{ApiError, ApiState, Authed, ErrorBody, now_ms};

/// The largest upload accepted (all files of one import together). Exports are streamed to
/// disk, so this bounds disk use, not memory. A 15-year Last.fm history is ~100 MB of JSON.
pub const MAX_UPLOAD: u64 = 1 << 30;

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ImportQuery {
    /// The export's format.
    format: ImportSource,
}

/// An uploaded file, spooled.
struct Spooled {
    name: String,
    path: PathBuf,
}

fn bad_upload(e: &multer::Error) -> ApiError {
    match e {
        multer::Error::StreamSizeExceeded { .. } => ApiError::TooLarge(MAX_UPLOAD),
        e => ApiError::Invalid(format!("could not read the upload: {e}")),
    }
}

fn spool_failed(e: &dyn std::fmt::Display) -> ApiError {
    warn!(error = %e, "could not spool an uploaded import file");
    ApiError::Internal
}

/// The upload as a multipart stream limited to [`MAX_UPLOAD`]. Read from the raw body (not
/// axum's `Multipart`, which applies the router-wide 2 MB body limit).
fn form(headers: &HeaderMap, body: Body) -> Result<multer::Multipart<'static>, ApiError> {
    let content_type = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
    let boundary = multer::parse_boundary(content_type)
        .map_err(|_| ApiError::BadRequest("send the files as multipart/form-data"))?;
    let limit = multer::Constraints::new().size_limit(multer::SizeLimit::new().whole_stream(MAX_UPLOAD));
    Ok(multer::Multipart::with_constraints(body.into_data_stream(), boundary, limit))
}

/// Stream every `file` part into `dir`.
async fn spool(mut form: multer::Multipart<'static>, dir: &FsPath) -> Result<Vec<Spooled>, ApiError> {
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
        files.push(Spooled { name, path });
    }
    if files.is_empty() {
        return Err(ApiError::BadRequest("no file: upload each export file in a part named `file`"));
    }
    Ok(files)
}

/// Apply `f` to job `id`'s status.
fn update(state: &ApiState, id: ImportId, f: impl FnOnce(&mut ImportStatus)) {
    if let Some(job) = state.ports.jobs().by_id.get_mut(&id) {
        f(&mut job.status);
    }
}

/// The background task: import each file in turn, recording its report; the spool goes when done.
async fn run(
    state: Arc<ApiState>,
    id: ImportId,
    user: UserId,
    format: ImportSource,
    spool: tempfile::TempDir,
    files: Vec<Spooled>,
) {
    let mut failed = None;
    for f in &files {
        match state.ports.imports.import_file(user, format, &f.name, &f.path).await {
            Ok(report) => update(&state, id, |s| s.reports.push(report)),
            Err(e) => {
                warn!(import = id, file = %f.name, error = %e, "listen import stopped");
                failed = Some(format!("{}: {e}", f.name));
                break;
            }
        }
    }
    update(&state, id, |s| {
        s.state = if failed.is_some() { ImportState::Failed } else { ImportState::Done };
        s.error = failed;
        s.finished_at = Some(UnixMs(now_ms()));
    });
    info!(import = id, user = user.raw(), "listen import finished");
    drop(spool);
}

/// Import a listening history from export files (multipart, each in a part named `file`). Runs
/// in the background; poll `GET /api/imports/{id}`. Imported listens are never forwarded, and
/// importing the same files again stores nothing twice.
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
    if running(&state, user) {
        return Err(ApiError::Conflict("an import of yours is still running; wait for it to finish".into()));
    }
    std::fs::create_dir_all(&state.ports.spool).map_err(|e| spool_failed(&e))?;
    let dir =
        tempfile::Builder::new().prefix("import-").tempdir_in(&state.ports.spool).map_err(|e| spool_failed(&e))?;
    let files = spool(form(&headers, body)?, dir.path()).await?;
    let status = ImportStatus {
        id: 0,
        format: q.format,
        state: ImportState::Running,
        files: u32::try_from(files.len()).unwrap_or(u32::MAX),
        reports: Vec::new(),
        error: None,
        started_at: UnixMs(now_ms()),
        finished_at: None,
    };
    let id = {
        let mut jobs = state.ports.jobs();
        // Checked again under the lock: two uploads may have finished spooling at once.
        if jobs.by_id.values().any(|j| j.user == user && j.status.state == ImportState::Running) {
            return Err(ApiError::Conflict("an import of yours is still running; wait for it to finish".into()));
        }
        jobs.add(user, status)
    };
    info!(import = id, user = user.raw(), format = %q.format, files = files.len(), "listen import started");
    tokio::spawn(run(state.clone(), id, user, q.format, dir, files));
    Ok((StatusCode::ACCEPTED, Json(job(&state, user, id)?)))
}

fn running(state: &ApiState, user: UserId) -> bool {
    state.ports.jobs().by_id.values().any(|j| j.user == user && j.status.state == ImportState::Running)
}

/// The caller's import `id`; 404 for someone else's.
fn job(state: &ApiState, user: UserId, id: ImportId) -> Result<ImportStatus, ApiError> {
    match state.ports.jobs().by_id.get(&id) {
        Some(j) if j.user == user => Ok(j.status.clone()),
        _ => Err(ApiError::NotFound("import")),
    }
}

/// The caller's imports since the server started, newest first.
#[utoipa::path(get, operation_id = "import_list", path = "/api/imports", tag = "imports",
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = Vec<ImportStatus>), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn list(State(state): State<Arc<ApiState>>, auth: Authed<ScrobbleScope>) -> Json<Vec<ImportStatus>> {
    let user = auth.principal.user().id;
    let jobs = state.ports.jobs();
    Json(jobs.by_id.values().rev().filter(|j| j.user == user).map(|j| j.status.clone()).collect())
}

/// One import: its progress, and each file's report.
#[utoipa::path(get, operation_id = "import_get", path = "/api/imports/{id}", tag = "imports",
    params(("id" = u64, Path, description = "the import id")),
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = ImportStatus), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "no import of yours by this id (ids last until a restart)")))]
pub async fn get(
    State(state): State<Arc<ApiState>>,
    auth: Authed<ScrobbleScope>,
    Path(id): Path<ImportId>,
) -> Result<Json<ImportStatus>, ApiError> {
    Ok(Json(job(&state, auth.principal.user().id, id)?))
}

/// `dir` (relative to the library root) as a folder inside it, or why not. `..`, absolute paths
/// and symlinks leading out of the library are refused.
fn library_dir(root: &FsPath, dir: &str) -> Result<PathBuf, ApiError> {
    // Only trailing slashes go: a leading one makes the path absolute, which is refused.
    let rel = FsPath::new(dir.trim().trim_end_matches('/'));
    if rel.components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir)) {
        return Err(ApiError::Invalid("give a folder relative to the library root, without `..`".into()));
    }
    let not_found = || ApiError::NotFound("folder in the library");
    let full = root.join(rel);
    let (canon, canon_root) =
        (full.canonicalize().map_err(|_| not_found())?, root.canonicalize().map_err(|_| not_found())?);
    if !canon.starts_with(&canon_root) || !canon.is_dir() {
        return Err(not_found());
    }
    // Not canonical: the importer matches it against the library directories as stored.
    Ok(full)
}

fn sync_err(e: SyncError) -> ApiError {
    match e {
        // A read-only or full library: the admin's to fix, not a server bug.
        SyncError::Io { path, source } => ApiError::Conflict(format!("{}: {source}", path.display())),
        e => {
            warn!(error = %e, "playlist files failed");
            ApiError::Internal
        }
    }
}

/// Import the playlist files (JSPF, XSPF, M3U8) under a folder of the library as one user's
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
    let dir = library_dir(state.root.as_path(), &body.dir)?;
    let places = Places::configured(&state.store).await.map_err(store_err)?.ok_or(ApiError::NotFound("library"))?;
    let r = import_dir(&state.store, &places, owner, &dir).await.map_err(sync_err)?;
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
    let r = sync_configured(&state.store).await.map_err(sync_err)?;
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
