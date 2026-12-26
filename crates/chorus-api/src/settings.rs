//! Settings in the database (design/SETTINGS.md).
//! - A user's own: `GET/PATCH /api/me/settings`. Scope `library`, as they shape library reads;
//!   synced to every device of the user (`Change::Settings`).
//! - The server's: `GET/PATCH /api/admin/settings`, journaled and undoable by an admin, applied
//!   live through [`ApiState::server_settings`] (the background loops watch it).

use std::sync::Arc;

use crate::extract::Json;
use axum::extract::State;
use chorus_domain::entity::Event;
use chorus_domain::scope::{AdminScope, LibraryScope};
use chorus_domain::settings::{
    LibraryWrites, ServerSettings, ServerSettingsPatch as Patch, SettingLock, SettingsPatch, UserSettings,
};
use chorus_services::model::{Actor, SettingEvent};
use chorus_wire::settings::{
    LockedSettingDto, ServerSettingsDto, ServerSettingsPage, ServerSettingsPatch, SettingChangeDto, SettingEventDto,
    UserSettingsDto, UserSettingsPatch,
};

use crate::found::Found;

use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

const fn dto(s: UserSettings) -> UserSettingsDto {
    UserSettingsDto {
        show_hidden: s.show_hidden,
        stream_quality: s.stream_quality,
        shuffle_algorithm: s.shuffle_algorithm,
        lb_weeklies: s.lb_weeklies,
        like_owns: s.like_owns,
        keep_playing: s.keep_playing,
        songs_to_try: s.songs_to_try,
        reviewers: s.reviewers,
    }
}

/// The caller's settings, defaults filled in.
#[utoipa::path(get, path = "/api/me/settings", tag = "auth", operation_id = "my_settings",
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = UserSettingsDto), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn get(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<UserSettingsDto>, ApiError> {
    let s = state.svc().settings().user_settings(auth.principal.user().id).await.map_err(service_err)?;
    Ok(Json(dto(s)))
}

/// Change some of the caller's settings (a field left out stays); answers all of them.
#[utoipa::path(patch, path = "/api/me/settings", tag = "auth", operation_id = "set_my_settings",
    request_body = UserSettingsPatch,
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = UserSettingsDto), (status = 400, body = ErrorBody), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn patch(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<UserSettingsPatch>,
) -> Result<Json<UserSettingsDto>, ApiError> {
    let user = auth.principal.user().id;
    let patch = SettingsPatch {
        show_hidden: body.show_hidden,
        stream_quality: body.stream_quality,
        shuffle_algorithm: body.shuffle_algorithm,
        lb_weeklies: body.lb_weeklies,
        like_owns: body.like_owns,
        keep_playing: body.keep_playing,
        songs_to_try: body.songs_to_try,
        reviewers: body.reviewers,
    };
    // What was chosen before stays, for when they are turned on again.
    if body.reviewers.is_some_and(|r| !r.is_empty()) && !state.server_settings.borrow().magazine_lookup {
        return Err(ApiError::Invalid("an administrator turned music magazines off on this server".into()));
    }
    let before = state.svc().settings().user_settings(user).await.map_err(service_err)?;
    let s = state.svc().settings().set_user_settings(user, patch).await.map_err(service_err)?;
    if s.lb_weeklies && !before.lb_weeklies {
        state.background.run_now(chorus_services::background::WEEKLIES);
    }
    if s.reviewers != before.reviewers {
        state.background.run_now(chorus_services::background::REVIEWS);
    }
    if body.keep_playing == Some(true) {
        crate::radio::follow(&state, user, chorus_services::radio::Look::Happened);
    }
    Ok(Json(dto(s)))
}

const HISTORY: u32 = 50;

fn server_dto(s: ServerSettings, locks: Vec<SettingLock>) -> ServerSettingsDto {
    ServerSettingsDto {
        outbox_interval_secs: s.outbox_interval_secs,
        playlist_files: s.playlist_files,
        playlist_sync_secs: s.playlist_sync_secs,
        playlist_dir: s.playlist_dir,
        library_read_only: s.library_writes.is_read_only(),
        playlist_import_at_scan: s.playlist_import_at_scan,
        stream_cache_gb: s.stream_cache_gb,
        transcode_cache_mib: s.transcode_cache_mib,
        art_cache_mib: s.art_cache_mib,
        scan_every_hours: s.scan_every_hours,
        download_dir: s.download_dir,
        download_pattern: s.download_pattern.map(|p| p.as_str().to_owned()),
        download_pattern_default: chorus_domain::download::DEFAULT_PATTERN.to_owned(),
        download_format: s.download_format,
        lyrics_lookup: s.lyrics_lookup,
        cover_lookup: s.cover_lookup,
        people_lookup: s.people_lookup,
        invidious_sites: s.invidious_sites,
        magazine_lookup: s.magazine_lookup,
        path_rules: s.path_rules.map(|r| r.as_str().to_owned()),
        path_rule_sets: s.path_rule_sets,
        locked: locks.into_iter().map(LockedSettingDto::from).collect(),
    }
}

fn event_dto(e: SettingEvent) -> SettingEventDto {
    SettingEventDto {
        id: e.uuid,
        at: e.at,
        actor: e.actor,
        changes: e.changes.into_iter().map(|(key, before, after)| SettingChangeDto { key, before, after }).collect(),
        undoes: e.undoes,
        undone: e.undone,
    }
}

async fn server_page(state: &ApiState) -> Result<ServerSettingsPage, ApiError> {
    let settings = state.svc().settings().server_settings().await.map_err(service_err)?;
    let locks = state.svc().settings().server_setting_locks().await.map_err(service_err)?;
    let history = state.svc().settings().setting_events(HISTORY).await.map_err(service_err)?;
    Ok(ServerSettingsPage {
        settings: server_dto(settings, locks),
        history: history.into_iter().map(event_dto).collect(),
    })
}

/// Tell the background loops (outbox, playlist mirror) what is in force now.
async fn apply_live(state: &ApiState) -> Result<(), ApiError> {
    let now = state.svc().settings().server_settings().await.map_err(service_err)?;
    state.server_settings.send_if_modified(|s| {
        let changed = *s != now;
        *s = now;
        changed
    });
    Ok(())
}

/// The server's settings and their latest changes.
#[utoipa::path(get, path = "/api/admin/settings", tag = "admin", operation_id = "admin_settings",
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = ServerSettingsPage), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn server_get(
    _: Authed<AdminScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<ServerSettingsPage>, ApiError> {
    Ok(Json(server_page(&state).await?))
}

/// Change some server settings (a field left out stays): one journal entry, applied at once.
/// A change away from a value a start flag holds (`locked`) is refused whole with 409.
#[utoipa::path(patch, path = "/api/admin/settings", tag = "admin", operation_id = "set_admin_settings",
    request_body = ServerSettingsPatch,
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = ServerSettingsPage), (status = 400, body = ErrorBody, description = "a value out of range, a playlist or download folder that does not exist, a download pattern that is not one, or an Invidious site chorus can't ask"), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "a setting locked by a start flag (`--read-only-library`)")))]
pub async fn server_patch(
    auth: Authed<AdminScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<ServerSettingsPatch>,
) -> Result<Json<ServerSettingsPage>, ApiError> {
    let actor = Actor::User(auth.principal.user().id);
    // A playlist folder must exist now (the store checks only that it is absolute).
    let playlist_dir = body.playlist_dir.map(|d| d.map(|d| d.trim_end_matches('/').to_owned()));
    if let Some(Some(d)) = &playlist_dir
        && !std::path::Path::new(d).is_dir()
    {
        return Err(ApiError::Invalid(format!("`{d}` is not an existing directory")));
    }
    // A download folder must be one a scan reaches, or the songs never join the library.
    let download_dir = body.download_dir.map(|d| d.map(|d| d.trim_end_matches('/').to_owned()));
    if let Some(Some(d)) = &download_dir {
        let dirs = state.svc().settings().library_dirs().await.map_err(service_err)?;
        chorus_services::downloads::folder(&dirs, Some(d)).map_err(|why| ApiError::Invalid(why.to_string()))?;
    }
    if let Some(Some(sites)) = &body.invidious_sites {
        chorus_services::invidious::addresses(sites).map_err(ApiError::Invalid)?;
    }
    let patch = Patch {
        outbox_interval_secs: body.outbox_interval_secs,
        playlist_files: body.playlist_files,
        playlist_sync_secs: body.playlist_sync_secs,
        playlist_dir,
        library_writes: body.library_read_only.map(LibraryWrites::from_read_only),
        playlist_import_at_scan: body.playlist_import_at_scan,
        stream_cache_gb: body.stream_cache_gb,
        transcode_cache_mib: body.transcode_cache_mib,
        art_cache_mib: body.art_cache_mib,
        scan_every_hours: body.scan_every_hours,
        download_dir,
        download_pattern: body.download_pattern,
        download_format: body.download_format,
        lyrics_lookup: body.lyrics_lookup,
        cover_lookup: body.cover_lookup,
        people_lookup: body.people_lookup,
        invidious_sites: body.invidious_sites,
        magazine_lookup: body.magazine_lookup,
        path_rules: body.path_rules,
        path_rule_sets: body.path_rule_sets,
    };
    state.svc().settings().set_server_settings(patch, &actor).await.map_err(service_err)?;
    apply_live(&state).await?;
    if body.magazine_lookup == Some(true) {
        state.background.run_now(chorus_services::background::REVIEWS);
    }
    Ok(Json(server_page(&state).await?))
}

/// Take back one server-setting change (its values return); the undo is an entry too.
#[utoipa::path(post, path = "/api/admin/settings/history/{id}/undo", tag = "admin", operation_id = "undo_admin_setting",
    params(("id" = chorus_domain::id::EventUid, Path)),
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = ServerSettingsPage), (status = 400, body = ErrorBody, description = "already undone"), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "it would move a setting locked by a start flag")))]
pub async fn server_undo(
    auth: Authed<AdminScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Event>,
) -> Result<Json<ServerSettingsPage>, ApiError> {
    let actor = Actor::User(auth.principal.user().id);
    state.svc().settings().undo_setting(id.raw(), &actor).await.map_err(service_err)?;
    apply_live(&state).await?;
    Ok(Json(server_page(&state).await?))
}
