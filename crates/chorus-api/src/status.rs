//! The Server page's reads (docs/design/SERVER-PAGE.md): the overview, storage and caches, the outside
//! sources' health, and the server's recent warnings and errors. Admin only, like the rest of
//! `/api/admin`.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use axum::extract::{Path as UrlPath, Query, State};
use chorus_domain::scope::AdminScope;
use chorus_domain::time::UnixMs;
use chorus_services::background::Asked;
use chorus_services::budget;
use chorus_services::disk_cache::Budget;
use chorus_services::health::{self, Health};
use chorus_services::scrobble::now;
use chorus_wire::status::{
    AskedDto, BackgroundJob, CacheName, CacheUse, DiskSpace, JobName, LibrarySize, LogLevel, LogLine, Problem,
    ServerOverview, ServerTab, SourceHealth, SourceState, Storage,
};
use serde::Deserialize;

use crate::extract::Json;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// When this process started serving (set by [`crate::router`]).
pub(crate) static STARTED: LazyLock<UnixMs> = LazyLock::new(now);

/// How many warnings and errors the log keeps in memory.
const LOG_KEPT: usize = 500;
/// Free space under this share of a disk is a problem.
const LOW_DISK_PERCENT: u64 = 5;
/// Errors logged within this many ms are a problem on the overview.
const RECENT_ERRORS_MS: i64 = 24 * 3600 * 1000;

/// The server's recent warnings and errors: `chorusd`'s tracing layer pushes, the Server page reads.
#[derive(Debug, Clone, Default)]
pub struct LogRing(Arc<Mutex<VecDeque<LogLine>>>);

impl LogRing {
    pub fn push(&self, line: LogLine) {
        let mut q = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if q.len() == LOG_KEPT {
            q.pop_front();
        }
        q.push_back(line);
    }

    /// Newest first.
    pub fn lines(&self) -> Vec<LogLine> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).iter().rev().cloned().collect()
    }
}

/// The server at a glance.
#[utoipa::path(get, path = "/api/admin/overview", tag = "admin", operation_id = "admin_overview",
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = ServerOverview), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn overview(
    _: Authed<AdminScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<ServerOverview>, ApiError> {
    let svc = state.svc();
    let counts = svc.curation().counts().await.map_err(service_err)?;
    let users = svc.accounts().users().await.map_err(service_err)?;
    let devices = svc.accounts().devices().await.map_err(service_err)?;
    let disks = disks(&state).await?;
    let sources = sources_of(&state);
    let mut problems = disk_problems(&disks);
    problems.extend(source_problems(&sources));
    problems.extend(log_problems(&state.ports.log.lines(), now()));
    Ok(Json(ServerOverview {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        started_at: *STARTED,
        library: LibrarySize {
            artists: counts.artists,
            albums: counts.releases,
            songs: counts.recordings,
            files: counts.files,
        },
        disks,
        people: users.iter().filter(|u| !u.user.disabled).count() as u64,
        apps: devices.iter().filter(|d| !d.revoked).count() as u64,
        scanning: state.scans.progress().is_some(),
        problems,
    }))
}

/// Free space where the music and chorus's data are, one entry per disk.
async fn disks(state: &ApiState) -> Result<Vec<DiskSpace>, ApiError> {
    let svc = state.svc();
    let mut places: Vec<(String, PathBuf)> = Vec::new();
    for dir in svc.settings().library_dirs().await.map_err(service_err)? {
        places.push((format!("Music: {}", dir.label), PathBuf::from(dir.path)));
    }
    if let Some(db) = svc.settings().database_file().await.map_err(service_err)? {
        places.push(("chorus's data".to_owned(), db));
    }
    Ok(tokio::task::spawn_blocking(move || one_per_disk(&places)).await.unwrap_or_default())
}

/// `statvfs` each place; places on one file system share an entry (labels joined).
fn one_per_disk(places: &[(String, PathBuf)]) -> Vec<DiskSpace> {
    let mut by_fs: BTreeMap<u64, DiskSpace> = BTreeMap::new();
    for (label, path) in places {
        let Ok(st) = rustix::fs::statvfs(path) else { continue };
        let entry = by_fs.entry(st.f_fsid).or_insert_with(|| DiskSpace {
            label: String::new(),
            free_bytes: st.f_bavail.saturating_mul(st.f_frsize),
            total_bytes: st.f_blocks.saturating_mul(st.f_frsize),
        });
        if !entry.label.is_empty() {
            entry.label.push_str(", ");
        }
        entry.label.push_str(label);
    }
    by_fs.into_values().collect()
}

/// The bytes free where `path` is.
pub(crate) async fn free_at(path: PathBuf) -> Option<u64> {
    let of = move || rustix::fs::statvfs(&path).ok().map(|st| st.f_bavail.saturating_mul(st.f_frsize));
    tokio::task::spawn_blocking(of).await.ok().flatten()
}

fn disk_problems(disks: &[DiskSpace]) -> Vec<Problem> {
    disks
        .iter()
        .filter(|d| d.total_bytes > 0 && d.free_bytes.saturating_mul(100) / d.total_bytes < LOW_DISK_PERCENT)
        .map(|d| Problem {
            title: format!("Little space left ({})", d.label),
            detail: format!("{} GB free of {} GB.", d.free_bytes / 1_000_000_000, d.total_bytes / 1_000_000_000),
            tab: ServerTab::Library,
        })
        .collect()
}

fn source_problems(sources: &[SourceHealth]) -> Vec<Problem> {
    sources
        .iter()
        .filter(|s| s.state == SourceState::Failing)
        .map(|s| Problem {
            title: format!("{} isn't answering", s.name),
            detail: s.failure.clone().unwrap_or_default(),
            tab: ServerTab::Sources,
        })
        .collect()
}

fn log_problems(log: &[LogLine], now: UnixMs) -> Vec<Problem> {
    let errors = log.iter().filter(|l| l.level == LogLevel::Error && now.0 - l.at.0 < RECENT_ERRORS_MS).count();
    (errors > 0)
        .then(|| Problem {
            title: format!("{errors} error{} in the last day", if errors == 1 { "" } else { "s" }),
            detail: "The Activity tab lists them.".to_owned(),
            tab: ServerTab::Activity,
        })
        .into_iter()
        .collect()
}

/// The database and each cache.
#[utoipa::path(get, path = "/api/admin/storage", tag = "admin", operation_id = "admin_storage",
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = Storage), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn storage(_: Authed<AdminScope>, State(state): State<Arc<ApiState>>) -> Result<Json<Storage>, ApiError> {
    Ok(Json(storage_of(&state).await?))
}

/// Empty one cache (it fills again on demand); answers the storage after.
#[utoipa::path(post, path = "/api/admin/storage/{cache}/empty", tag = "admin", operation_id = "admin_empty_cache",
    params(("cache" = CacheName, Path)),
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = Storage), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "this server runs no such cache")))]
pub async fn empty_cache(
    _: Authed<AdminScope>,
    State(state): State<Arc<ApiState>>,
    UrlPath(cache): UrlPath<CacheName>,
) -> Result<Json<Storage>, ApiError> {
    cache_of(&state, cache).ok_or(ApiError::NotFound("cache"))?.empty().await;
    Ok(Json(storage_of(&state).await?))
}

fn cache_of(state: &ApiState, cache: CacheName) -> Option<&Budget> {
    match cache {
        CacheName::Streams => state.discover.stream_cache().map(chorus_services::discover::StreamCache::cache),
        CacheName::Bought => state.discover.full_sound().map(chorus_services::bandcamp::full::FullSound::cache),
        CacheName::Transcodes => Some(state.transcoder.cache()),
        CacheName::Art => Some(state.art.cache()),
    }
}

async fn storage_of(state: &ApiState) -> Result<Storage, ApiError> {
    let db = state.svc().settings().database_file().await.map_err(service_err)?;
    let mut caches = Vec::new();
    for name in [CacheName::Streams, CacheName::Bought, CacheName::Transcodes, CacheName::Art] {
        let (bytes, files, limit_bytes) = match cache_of(state, name) {
            Some(b) => {
                let u = b.usage().await;
                (u.bytes, u.files, Some(b.limit()))
            }
            None => (0, 0, None),
        };
        caches.push(CacheUse { name, bytes, files, limit_bytes });
    }
    let database_bytes = match db {
        Some(p) => tokio::task::spawn_blocking(move || database_size(&p)).await.unwrap_or(0),
        None => 0,
    };
    Ok(Storage { database_bytes, caches })
}

/// The database file with its write-ahead log and shared-memory file.
fn database_size(db: &Path) -> u64 {
    ["", "-wal", "-shm"]
        .iter()
        .filter_map(|suffix| {
            let mut name = db.as_os_str().to_owned();
            name.push(suffix);
            std::fs::metadata(PathBuf::from(name)).ok().map(|m| m.len())
        })
        .sum()
}

/// Each outside service chorus talked to since it started, and the sign-in service.
#[utoipa::path(get, path = "/api/admin/sources", tag = "admin", operation_id = "admin_sources",
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = Vec<SourceHealth>), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn sources(_: Authed<AdminScope>, State(state): State<Arc<ApiState>>) -> Json<Vec<SourceHealth>> {
    Json(sources_of(&state))
}

fn sources_of(state: &ApiState) -> Vec<SourceHealth> {
    let now = now();
    let mut out: Vec<SourceHealth> = health::snapshot().into_iter().map(|(name, h)| source(name, &h, now)).collect();
    if let Some(idp) = state.deployment.oidc() {
        let found = idp.found();
        out.insert(
            0,
            SourceHealth {
                name: "The sign-in service".to_owned(),
                state: if found { SourceState::Ok } else { SourceState::Failing },
                last_ok: None,
                last_failure: None,
                failure: (!found)
                    .then(|| "not found yet: logins through it wait (chorus retries in the background)".to_owned()),
                ok_count: 0,
                failed_count: 0,
                waiting_until: None,
                asked: None,
            },
        );
    }
    out.extend(budget::shared().map(|b| youtube(b.spent())));
    out
}

/// YouTube, YouTube Music included: how much it was asked, and what waits.
fn youtube(s: budget::Spent) -> SourceHealth {
    let state = if s.paused_until.or(s.plays_until).is_some() {
        SourceState::Waiting
    } else if s.day == 0 {
        SourceState::Unused
    } else {
        SourceState::Ok
    };
    SourceHealth {
        name: "YouTube".to_owned(),
        state,
        last_ok: None,
        last_failure: None,
        failure: s.why,
        ok_count: 0,
        failed_count: 0,
        waiting_until: s.paused_until,
        asked: Some(AskedDto {
            hour: s.hour,
            day: s.day,
            hour_unattended: s.hour_unattended,
            most_unattended: budget::UNATTENDED,
            plays_until: s.plays_until,
        }),
    }
}

fn source(name: String, h: &Health, now: UnixMs) -> SourceHealth {
    let state = if h.waiting_until.is_some_and(|w| w > now) {
        SourceState::Waiting
    } else if h.failing() {
        SourceState::Failing
    } else if h.last_ok.is_some() {
        SourceState::Ok
    } else {
        SourceState::Unused
    };
    SourceHealth {
        name,
        state,
        last_ok: h.last_ok,
        last_failure: h.last_failure,
        failure: h.failure.clone(),
        ok_count: h.ok_count,
        failed_count: h.failed_count,
        waiting_until: h.waiting_until.filter(|w| *w > now),
        asked: None,
    }
}

/// What the server does again and again by itself, by name, and how each last went.
#[utoipa::path(get, path = "/api/admin/background", tag = "admin", operation_id = "admin_background",
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = Vec<BackgroundJob>), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn background(_: Authed<AdminScope>, State(state): State<Arc<ApiState>>) -> Json<Vec<BackgroundJob>> {
    Json(state.background.list())
}

/// Run one job now instead of at its next time (nothing if it runs already); answers them all.
#[utoipa::path(post, path = "/api/admin/background/run", tag = "admin", operation_id = "admin_run_background",
    request_body = JobName,
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = Vec<BackgroundJob>), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "this server has no such job")))]
pub async fn run_background(
    _: Authed<AdminScope>,
    State(state): State<Arc<ApiState>>,
    Json(job): Json<JobName>,
) -> Result<Json<Vec<BackgroundJob>>, ApiError> {
    asked(&state, state.background.run_now(&job.name))
}

/// Stop the round one job is in (nothing if it isn't in one); it runs again at its next time.
#[utoipa::path(post, path = "/api/admin/background/stop", tag = "admin", operation_id = "admin_stop_background",
    request_body = JobName,
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = Vec<BackgroundJob>), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "this server has no such job")))]
pub async fn stop_background(
    _: Authed<AdminScope>,
    State(state): State<Arc<ApiState>>,
    Json(job): Json<JobName>,
) -> Result<Json<Vec<BackgroundJob>>, ApiError> {
    asked(&state, state.background.cut(&job.name))
}

fn asked(state: &ApiState, asked: Asked) -> Result<Json<Vec<BackgroundJob>>, ApiError> {
    match asked {
        Asked::Unknown => Err(ApiError::NotFound("job")),
        Asked::Done | Asked::Nothing => Ok(Json(state.background.list())),
    }
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LogQuery {
    /// Only errors (`error`), or warnings and errors (left out).
    level: Option<LogLevel>,
}

/// The server's recent warnings and errors, newest first (at most 500, since it started).
#[utoipa::path(get, path = "/api/admin/log", tag = "admin", operation_id = "admin_log", params(LogQuery),
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = Vec<LogLine>), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn log(
    _: Authed<AdminScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<LogQuery>,
) -> Json<Vec<LogLine>> {
    let lines = state.ports.log.lines();
    Json(match q.level {
        Some(level) => lines.into_iter().filter(|l| l.level == level).collect(),
        None => lines,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(at: i64, level: LogLevel) -> LogLine {
        LogLine { at: UnixMs(at), level, target: "t".into(), message: "m".into(), fields: String::new() }
    }

    #[test]
    fn the_log_keeps_the_newest_and_answers_them_first() {
        let ring = LogRing::default();
        let kept = i64::try_from(LOG_KEPT).unwrap();
        for i in 0..kept + 3 {
            ring.push(line(i, LogLevel::Warn));
        }
        let recent = ring.lines();
        assert_eq!(recent.len(), LOG_KEPT);
        assert_eq!(recent[0].at, UnixMs(kept + 2), "newest first");
        assert_eq!(recent.last().unwrap().at, UnixMs(3), "the oldest three went");
    }

    #[test]
    fn only_recent_errors_are_a_problem() {
        let now = UnixMs(RECENT_ERRORS_MS * 2);
        let log = [line(now.0 - 1000, LogLevel::Error), line(now.0 - 1000, LogLevel::Warn), line(1, LogLevel::Error)];
        let p = log_problems(&log, now);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].title, "1 error in the last day");
    }

    #[test]
    fn a_nearly_full_disk_is_a_problem() {
        let full = DiskSpace { label: "Music".into(), free_bytes: 4, total_bytes: 100 };
        let fine = DiskSpace { label: "data".into(), free_bytes: 50, total_bytes: 100 };
        let p = disk_problems(&[full, fine]);
        assert_eq!(p.len(), 1);
        assert!(p[0].title.contains("Music"));
    }
}
