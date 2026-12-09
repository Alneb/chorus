//! Playlists over the native API (design/API-SURFACE.md §Playlist routes; the store is
//! chorus-store's `playlist`).
//!
//! * Access is the store's: a playlist the caller can't see is a 404 (the same as one that
//!   doesn't exist), an owner-only change by an editor is a 403.
//! * Playlists, folders and entries have their own uuids and are never merged; recordings in
//!   bodies follow merges silently.
//! * The routes only write the DB. The mirror files catch up on their own schedule (they compare
//!   revisions).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use chorus_domain::entity::{Playlist, PlaylistEntry, PlaylistFolder, Recording};
use chorus_domain::id::{Id, PlaylistFolderUid, PlaylistUid, Uid, UserId};
use chorus_domain::playlist::{EntryHints, EntryMatch, FolderContents};
use chorus_domain::scope::PlaylistsScope;
use chorus_store::{EntryRow, HasUid, NewEntry, Place, PlaylistRow, StoreError, WriteTx};
use chorus_wire::playlists::{
    AddEntries, DeletedImportDto, EntriesAdded, EntryDto, FolderDto, FolderPatch, MatchEntry, MemberDto, Members,
    MoveEntry, NewFolder, NewPlaylist, PlaylistDetail, PlaylistDto, PlaylistList, PlaylistPatch, RemoveEntries,
    RestoreImport, Restored, SetMember,
};
use serde::Deserialize;
use tracing::warn;
use utoipa::IntoParams;

use crate::found::{Found, live, uid_map};
use crate::library::{Urls, track_dto};
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// A store refusal as the caller's answer; anything else is logged and a 500.
fn store_err(e: StoreError) -> ApiError {
    match e {
        StoreError::NotFound(what) => ApiError::NotFound(what),
        StoreError::Forbidden(why) => ApiError::NotAllowed(why),
        StoreError::Refused(why) => ApiError::Invalid(why),
        e => {
            warn!(error = %e, "playlist store error");
            ApiError::Internal
        }
    }
}

fn me(auth: &Authed<PlaylistsScope>) -> UserId {
    auth.principal.user().id
}

/// Run `f` in one write transaction, committed only when it succeeds.
async fn write<T>(
    state: &ApiState,
    f: impl AsyncFnOnce(&mut WriteTx) -> Result<T, StoreError>,
) -> Result<T, ApiError> {
    let mut tx = state.store.write().await.map_err(store_err)?;
    let out = f(&mut tx).await.map_err(store_err)?;
    tx.commit().await.map_err(store_err)?;
    Ok(out)
}

/// The row a body's uuid names (ids of kinds that never merge, or a recording followed to its
/// survivor).
async fn row<T: HasUid>(state: &ApiState, uid: Uid<T>) -> Result<Id<T>, ApiError> {
    live(state, uid).await
}

async fn rows<T: HasUid>(state: &ApiState, uids: &[Uid<T>]) -> Result<Vec<Id<T>>, ApiError> {
    let mut out = Vec::with_capacity(uids.len());
    for &u in uids {
        out.push(row(state, u).await?);
    }
    Ok(out)
}

async fn opt_row<T: HasUid>(state: &ApiState, uid: Option<Uid<T>>) -> Result<Option<Id<T>>, ApiError> {
    match uid {
        Some(u) => Ok(Some(row(state, u).await?)),
        None => Ok(None),
    }
}

async fn playlist_dtos(state: &ApiState, rows: Vec<PlaylistRow>) -> Result<Vec<PlaylistDto>, ApiError> {
    let folders: Vec<_> = rows.iter().filter_map(|r| r.folder).collect();
    let folder_uids = uid_map(state, &folders).await?;
    Ok(rows
        .into_iter()
        .map(|r| PlaylistDto {
            id: r.uid,
            name: r.name,
            owner: r.owner_name,
            folder: r.folder.and_then(|f| folder_uids.get(&f).copied()),
            kind: r.kind,
            access: r.access,
            entries: r.entries,
            unresolved: r.unresolved,
            revision: r.revision,
            updated_at: r.updated_at,
        })
        .collect())
}

/// One playlist as the caller sees it now (after a change).
async fn playlist_dto(state: &ApiState, user: UserId, id: Id<Playlist>) -> Result<PlaylistDto, ApiError> {
    let row = state.store.playlist(user, id).await.map_err(store_err)?;
    Ok(playlist_dtos(state, vec![row]).await?.remove(0))
}

async fn members(state: &ApiState, user: UserId, id: Id<Playlist>) -> Result<Vec<MemberDto>, ApiError> {
    let rows = state.store.playlist_members(user, id).await.map_err(store_err)?;
    Ok(rows.into_iter().map(|m| MemberDto { user: m.name, role: m.role }).collect())
}

async fn entry_dtos(state: &ApiState, urls: &Urls, rows: Vec<EntryRow>) -> Result<Vec<EntryDto>, ApiError> {
    let recordings: Vec<_> = rows.iter().filter_map(|e| e.matched.recording()).collect();
    let rec_uids = uid_map(state, &recordings).await?;
    let tracks = state.store.playable_tracks(&recordings).await.map_err(store_err)?;
    let mut names: HashMap<UserId, String> = HashMap::new();
    for u in rows.iter().filter_map(|e| e.added_by).collect::<HashSet<_>>() {
        if let Some(user) = state.store.user_by_id(u).await.map_err(store_err)? {
            names.insert(u, user.name);
        }
    }
    Ok(rows
        .into_iter()
        .map(|e| {
            let rec = e.matched.recording();
            EntryDto {
                id: e.uid,
                resolution: e.matched.resolution(),
                recording: rec.and_then(|r| rec_uids.get(&r).copied()),
                track: rec.and_then(|r| tracks.get(&r)).map(|t| track_dto(state, urls, t)),
                hints: e.hints,
                added_at: e.added_at,
                added_by: e.added_by.and_then(|u| names.get(&u).cloned()),
            }
        })
        .collect())
}

/// The caller's playlists (their own and shared ones, by name) and their folders.
#[utoipa::path(get, operation_id = "list_playlists", path = "/api/playlists", tag = "playlists",
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = PlaylistList), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn list(auth: Authed<PlaylistsScope>, State(state): State<Arc<ApiState>>) -> Result<Json<PlaylistList>, ApiError> {
    let user = me(&auth);
    let rows = state.store.playlists(user).await.map_err(store_err)?;
    let folders = state.store.playlist_folders(user).await.map_err(store_err)?;
    let ids: Vec<_> = folders.iter().flat_map(|f| [Some(f.id), f.parent]).flatten().collect();
    let uids = uid_map(&state, &ids).await?;
    let folders = folders
        .into_iter()
        .filter_map(|f| {
            Some(FolderDto { id: *uids.get(&f.id)?, parent: f.parent.and_then(|p| uids.get(&p).copied()), name: f.name })
        })
        .collect();
    Ok(Json(PlaylistList { playlists: playlist_dtos(&state, rows).await?, folders }))
}

/// A new, empty playlist of the caller's.
#[utoipa::path(post, operation_id = "create_playlist", path = "/api/playlists", tag = "playlists", request_body = NewPlaylist,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 201, body = PlaylistDto), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody, description = "no such folder of the caller's")))]
pub async fn create(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<NewPlaylist>,
) -> Result<(StatusCode, Json<PlaylistDto>), ApiError> {
    let user = me(&auth);
    let folder = opt_row(&state, body.folder).await?;
    let id = write(&state, async |tx| tx.create_playlist(user, folder, &body.name).await).await?;
    Ok((StatusCode::CREATED, Json(playlist_dto(&state, user, id).await?)))
}

/// One playlist with its members and entries in order.
#[utoipa::path(get, operation_id = "get_playlist", path = "/api/playlists/{id}", tag = "playlists", params(("id" = PlaylistUid, Path)),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = PlaylistDetail), (status = 404, body = ErrorBody)))]
pub async fn get(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Playlist>,
) -> Result<Json<PlaylistDetail>, ApiError> {
    let user = me(&auth);
    let playlist = playlist_dto(&state, user, id).await?;
    let entries = state.store.playlist_entries(user, id).await.map_err(store_err)?;
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(PlaylistDetail {
        playlist,
        members: members(&state, user, id).await?,
        entries: entry_dtos(&state, &urls, entries).await?,
    }))
}

/// Rename and/or move to a folder (owner only).
#[utoipa::path(patch, operation_id = "patch_playlist", path = "/api/playlists/{id}", tag = "playlists", params(("id" = PlaylistUid, Path)),
    request_body = PlaylistPatch, security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = PlaylistDto), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn patch(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Playlist>,
    Json(body): Json<PlaylistPatch>,
) -> Result<Json<PlaylistDto>, ApiError> {
    let user = me(&auth);
    let folder = match body.folder {
        Some(w) => Some(opt_row(&state, w.folder()).await?),
        None => None,
    };
    write(&state, async |tx| {
        if let Some(name) = &body.name {
            tx.rename_playlist(user, id, name).await?;
        }
        if let Some(f) = folder {
            tx.move_playlist(user, id, f).await?;
        }
        Ok(())
    })
    .await?;
    Ok(Json(playlist_dto(&state, user, id).await?))
}

/// Delete a playlist (owner only). An imported one is remembered, so importing again skips it
/// until it is restored (`/api/playlists/deleted-imports`).
#[utoipa::path(delete, operation_id = "delete_playlist", path = "/api/playlists/{id}", tag = "playlists", params(("id" = PlaylistUid, Path)),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 204), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn delete(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Playlist>,
) -> Result<StatusCode, ApiError> {
    let user = me(&auth);
    write(&state, async |tx| tx.delete_playlist(user, id).await).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// What a new entry says about its recording (so files and unmatched views can show it).
fn hints_of(facts: Option<&chorus_store::EntryFacts>) -> EntryHints {
    facts.map_or_else(EntryHints::default, |f| EntryHints {
        title: f.title.clone(),
        artist: f.artist.clone(),
        album: f.album.clone(),
        duration_ms: f.duration_ms,
        recording_mbid: f.mbid.clone(),
        isrc: f.isrc.clone(),
        location: None,
    })
}

/// Add library recordings (owner and editors).
#[utoipa::path(post, path = "/api/playlists/{id}/entries", tag = "playlists", params(("id" = PlaylistUid, Path)),
    request_body = AddEntries, security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = EntriesAdded), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn add_entries(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Playlist>,
    Json(body): Json<AddEntries>,
) -> Result<Json<EntriesAdded>, ApiError> {
    let user = me(&auth);
    let recordings: Vec<Id<Recording>> = rows(&state, &body.recordings).await?;
    let place = opt_row(&state, body.before).await?.map_or(Place::End, Place::Before);
    let facts = state.store.entry_facts(&recordings).await.map_err(store_err)?;
    let new: Vec<NewEntry> = recordings
        .iter()
        .map(|r| NewEntry { matched: EntryMatch::Resolved(*r), hints: hints_of(facts.get(r)) })
        .collect();
    let ids = write(&state, async |tx| tx.add_playlist_entries(user, id, place, &new).await).await?;
    let uids = uid_map(&state, &ids).await?;
    Ok(Json(EntriesAdded {
        playlist: playlist_dto(&state, user, id).await?,
        entries: ids.iter().filter_map(|i| uids.get(i).copied()).collect(),
    }))
}

/// Move one entry (owner and editors).
#[utoipa::path(post, path = "/api/playlists/{id}/entries/move", tag = "playlists", params(("id" = PlaylistUid, Path)),
    request_body = MoveEntry, security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = PlaylistDto), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn move_entry(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Playlist>,
    Json(body): Json<MoveEntry>,
) -> Result<Json<PlaylistDto>, ApiError> {
    let user = me(&auth);
    let entry = row(&state, body.entry).await?;
    let place = opt_row(&state, body.before).await?.map_or(Place::End, Place::Before);
    write(&state, async |tx| tx.move_playlist_entry(user, id, entry, place).await).await?;
    Ok(Json(playlist_dto(&state, user, id).await?))
}

/// Remove entries (owner and editors). Entries already gone are skipped.
#[utoipa::path(post, path = "/api/playlists/{id}/entries/remove", tag = "playlists", params(("id" = PlaylistUid, Path)),
    request_body = RemoveEntries, security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = PlaylistDto), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn remove_entries(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Playlist>,
    Json(body): Json<RemoveEntries>,
) -> Result<Json<PlaylistDto>, ApiError> {
    let user = me(&auth);
    let mut entries = Vec::with_capacity(body.entries.len());
    for &e in &body.entries {
        // An entry removed meanwhile (its uuid gone) is no reason to fail the rest.
        match row::<PlaylistEntry>(&state, e).await {
            Ok(i) => entries.push(i),
            Err(ApiError::NotFound(_)) => {}
            Err(other) => return Err(other),
        }
    }
    write(&state, async |tx| tx.remove_playlist_entries(user, id, &entries).await).await?;
    Ok(Json(playlist_dto(&state, user, id).await?))
}

/// Match an entry to a library recording by hand (owner and editors).
#[utoipa::path(post, path = "/api/playlists/{id}/entries/match", tag = "playlists", params(("id" = PlaylistUid, Path)),
    request_body = MatchEntry, security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = PlaylistDto), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn match_entry(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Playlist>,
    Json(body): Json<MatchEntry>,
) -> Result<Json<PlaylistDto>, ApiError> {
    let user = me(&auth);
    let (entry, recording) = (row(&state, body.entry).await?, row(&state, body.recording).await?);
    write(&state, async |tx| tx.match_playlist_entry(user, id, entry, recording).await).await?;
    Ok(Json(playlist_dto(&state, user, id).await?))
}

/// Invite a user, change their role, or take them off (owner only).
#[utoipa::path(put, path = "/api/playlists/{id}/members", tag = "playlists", params(("id" = PlaylistUid, Path)),
    request_body = SetMember, security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = Members), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn set_member(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Playlist>,
    Json(body): Json<SetMember>,
) -> Result<Json<Members>, ApiError> {
    let user = me(&auth);
    // Only the owner learns whether a user name exists: the access check comes first.
    let access = state.store.playlist_access(user, id).await.map_err(store_err)?;
    match access {
        None => return Err(ApiError::NotFound("playlist")),
        Some(a) if !a.manages() => return Err(ApiError::NotAllowed("only the owner manages members")),
        Some(_) => {}
    }
    let member = state.store.user_by_name(&body.user).await.map_err(store_err)?.ok_or(ApiError::NotFound("user"))?;
    let changed = write(&state, async |tx| tx.set_playlist_member(user, id, member.id, body.role).await).await?;
    Ok(Json(Members { changed, members: members(&state, user, id).await? }))
}

/// The caller's folders are listed with `GET /api/playlists`; this makes a new one.
#[utoipa::path(post, path = "/api/playlist-folders", tag = "playlists", request_body = NewFolder,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 201, body = FolderDto), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn create_folder(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<NewFolder>,
) -> Result<(StatusCode, Json<FolderDto>), ApiError> {
    let user = me(&auth);
    let parent = opt_row(&state, body.parent).await?;
    let id = write(&state, async |tx| tx.create_playlist_folder(user, parent, &body.name).await).await?;
    Ok((StatusCode::CREATED, Json(folder_dto(&state, user, id).await?)))
}

async fn folder_dto(state: &ApiState, user: UserId, id: Id<PlaylistFolder>) -> Result<FolderDto, ApiError> {
    let f = state
        .store
        .playlist_folders(user)
        .await
        .map_err(store_err)?
        .into_iter()
        .find(|f| f.id == id)
        .ok_or(ApiError::NotFound("playlist folder"))?;
    let ids: Vec<_> = [Some(f.id), f.parent].into_iter().flatten().collect();
    let uids = uid_map(state, &ids).await?;
    Ok(FolderDto {
        id: *uids.get(&f.id).ok_or(ApiError::NotFound("playlist folder"))?,
        parent: f.parent.and_then(|p| uids.get(&p).copied()),
        name: f.name,
    })
}

/// Rename and/or move a folder of the caller's. The playlists below it keep their place.
#[utoipa::path(patch, path = "/api/playlist-folders/{id}", tag = "playlists", params(("id" = PlaylistFolderUid, Path)),
    request_body = FolderPatch, security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = FolderDto), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn patch_folder(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<PlaylistFolder>,
    Json(body): Json<FolderPatch>,
) -> Result<Json<FolderDto>, ApiError> {
    let user = me(&auth);
    let parent = match body.parent {
        Some(w) => Some(opt_row(&state, w.folder()).await?),
        None => None,
    };
    write(&state, async |tx| {
        if let Some(name) = &body.name {
            tx.rename_playlist_folder(user, id, name).await?;
        }
        if let Some(p) = parent {
            tx.move_playlist_folder(user, id, p).await?;
        }
        Ok(())
    })
    .await?;
    Ok(Json(folder_dto(&state, user, id).await?))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DeleteFolderQuery {
    /// `keep` (the default): its playlists and subfolders move up to its parent. `delete`: they
    /// are deleted with it.
    #[param(inline)]
    contents: Option<FolderContents>,
}

/// Delete a folder of the caller's, keeping or deleting what is inside it (`?contents=`).
#[utoipa::path(delete, path = "/api/playlist-folders/{id}", tag = "playlists",
    params(("id" = PlaylistFolderUid, Path), DeleteFolderQuery),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 204), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn delete_folder(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<PlaylistFolder>,
    Query(q): Query<DeleteFolderQuery>,
) -> Result<StatusCode, ApiError> {
    let (user, contents) = (me(&auth), q.contents.unwrap_or(FolderContents::Keep));
    write(&state, async |tx| tx.delete_playlist_folder(user, id, contents).await).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The caller's deleted imports, newest first.
#[utoipa::path(get, path = "/api/playlists/deleted-imports", tag = "playlists",
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = [DeletedImportDto])))]
pub async fn deleted_imports(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<DeletedImportDto>>, ApiError> {
    let rows = state.store.deleted_imports(me(&auth)).await.map_err(store_err)?;
    Ok(Json(
        rows.into_iter().map(|d| DeletedImportDto { source: d.source, name: d.name, deleted_at: d.deleted_at }).collect(),
    ))
}

/// Let a deleted import come back on the next import.
#[utoipa::path(post, path = "/api/playlists/deleted-imports/restore", tag = "playlists", request_body = RestoreImport,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = Restored)))]
pub async fn restore_import(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<RestoreImport>,
) -> Result<Json<Restored>, ApiError> {
    let user = me(&auth);
    let restored = write(&state, async |tx| tx.restore_deleted_import(user, &body.source).await).await?;
    Ok(Json(Restored { restored }))
}
