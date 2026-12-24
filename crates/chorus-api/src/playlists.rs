//! Playlists over the native API (the store is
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

use crate::extract::Json;
use crate::extract::{Path, Query};
use axum::extract::State;
use axum::http::StatusCode;
use chorus_domain::entity::{Playlist, PlaylistEntry, PlaylistFolder, Recording};
use chorus_domain::id::{EventUid, Id, PlaylistFolderUid, PlaylistUid, RecordingUid, Uid, UserId};
use chorus_domain::playlist::{Access, FolderContents, PlaylistKind, Role};
use chorus_domain::scope::{PlaylistsScope, Scope};
use chorus_domain::smart::SmartRules;
use chorus_domain::time::UnixMs;
use chorus_services::discover::identify::NotFound;
use chorus_services::model::{
    DeletedPlaylist, EntryEdit, EntryRow, HasUid, Place, PlaylistEditRow, PlaylistRow, TransferBy,
};
use chorus_services::playlists::{Finder, FoundEntry};
use chorus_wire::playlists::{
    AddEntries, CopyPlaylist, DeletedImportDto, DeletedPlaylistDto, EntriesAdded, EntryDto, EntryFound, EntryLookup,
    FindEntry, FolderDto, FolderPatch, Followed, LikeAll, LikedAll, MatchEntry, MemberDto, Members, MoveEntry,
    NewFolder, NewPlaylist, PlaylistDetail, PlaylistDto, PlaylistEditDto, PlaylistEditOp, PlaylistHistory,
    PlaylistList, PlaylistPatch, RemoveEntries, RestoreImport, Restored, SetMember, SmartPreview, TransferPlaylist,
};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::discover::hit_dto;
use crate::found::{Found, live, uid_map};
use crate::guests::{guest, tracks_for, within_reach};
use crate::library::track_dto;
use crate::listenbrainz::on_dto;
use crate::media::{SignedKind, Urls};
use crate::service_call::service_err;
use crate::song::Songs;
use crate::{ApiError, ApiState, Authed, ErrorBody, Open, Principal};

fn me(principal: &Principal) -> UserId {
    principal.user().id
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

/// Where those of these playlists come from that are followed.
async fn follows_of(state: &ApiState, rows: &[PlaylistRow]) -> Result<HashMap<Id<Playlist>, Followed>, ApiError> {
    let external: Vec<_> = rows.iter().filter(|r| r.kind == PlaylistKind::External).map(|r| r.id).collect();
    if external.is_empty() {
        return Ok(HashMap::new());
    }
    let all = state.svc().playlists().playlist_follows(&external).await.map_err(service_err)?;
    Ok(all.into_iter().map(|f| (f.playlist, Followed { address: f.address, by: f.creator, gone: f.gone })).collect())
}

async fn playlist_dtos(state: &ApiState, urls: &Urls, rows: Vec<PlaylistRow>) -> Result<Vec<PlaylistDto>, ApiError> {
    let folders: Vec<_> = rows.iter().filter_map(|r| r.folder).collect();
    let folder_uids = uid_map(state, &folders).await?;
    let mut follows = follows_of(state, &rows).await?;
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
            created_at: Some(r.created_at),
            last_added_at: r.last_added_at,
            cover_url: (r.entries > r.unresolved)
                .then(|| urls.signed(state, SignedKind::PlaylistCover, r.uid))
                .flatten()
                .map(|url| format!("{url}&v={}", r.revision)),
            follows: follows.remove(&r.id),
        })
        .collect())
}

/// One playlist as the caller sees it now (after a change).
pub(crate) async fn playlist_dto(state: &ApiState, by: &Principal, id: Id<Playlist>) -> Result<PlaylistDto, ApiError> {
    let row = state.svc().playlists().playlist(me(by), id).await.map_err(service_err)?;
    Ok(playlist_dtos(state, &Urls::for_principal(by), vec![row]).await?.remove(0))
}

async fn members(state: &ApiState, user: UserId, id: Id<Playlist>) -> Result<Vec<MemberDto>, ApiError> {
    let rows = state.svc().playlists().playlist_members(user, id).await.map_err(service_err)?;
    Ok(rows.into_iter().map(|m| MemberDto { user: m.name, role: m.role }).collect())
}

async fn entry_dtos(state: &ApiState, urls: &Urls, rows: Vec<EntryRow>) -> Result<Vec<EntryDto>, ApiError> {
    let recordings: Vec<_> = rows.iter().filter_map(|e| e.matched.recording()).collect();
    let rec_uids = uid_map(state, &recordings).await?;
    let tracks = tracks_for(state, urls, &recordings).await?;
    let open: Vec<_> = rows.iter().filter(|e| e.matched.recording().is_none()).map(|e| e.id).collect();
    let lookups = state.svc().playlists().entry_lookups(&open).await.map_err(service_err)?;
    let guesses = state.svc().playlists().entry_guesses(&open).await.map_err(service_err)?;
    // What a guest put there while they were a member, of songs they never reached since, isn't shown.
    let hidden =
        |e: &EntryRow| urls.guest().is_some() && !e.matched.recording().is_some_and(|r| tracks.contains_key(&r));
    let songs = Songs::of(state, urls, recordings.iter().copied().chain(guesses.values().map(|g| g.recording))).await?;
    let mut names: HashMap<UserId, String> = HashMap::new();
    for u in rows.iter().filter_map(|e| e.added_by).collect::<HashSet<_>>() {
        if let Some(user) = state.svc().accounts().user_by_id(u).await.map_err(service_err)? {
            names.insert(u, user.name);
        }
    }
    Ok(rows
        .into_iter()
        .filter(|e| !hidden(e))
        .map(|e| {
            let rec = e.matched.recording();
            EntryDto {
                id: e.uid,
                resolution: e.matched.resolution(),
                recording: rec.and_then(|r| rec_uids.get(&r).copied()),
                track: rec.and_then(|r| tracks.get(&r)).cloned(),
                song: songs.is(rec, guesses.get(&e.id), lookups.get(&e.id).copied()),
                hints: e.hints,
                added_at: e.added_at,
                added_by: e.added_by.and_then(|u| names.get(&u).cloned()),
            }
        })
        .collect())
}

/// Which of the caller's playlists (their own and shared ones) have this song already.
#[utoipa::path(get, path = "/api/library/recordings/{id}/playlists", tag = "playlists", operation_id = "list_recording_playlists",
    params(("id" = RecordingUid, Path)), security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = Vec<PlaylistUid>), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"), (status = 404, body = ErrorBody)))]
pub async fn holding(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Recording>,
) -> Result<Json<Vec<PlaylistUid>>, ApiError> {
    Ok(Json(state.svc().playlists().playlists_holding(me(&auth.principal), id).await.map_err(service_err)?))
}

/// The caller's playlists (their own and shared ones, by name) and their folders.
#[utoipa::path(get, operation_id = "list_playlists", path = "/api/playlists", tag = "playlists",
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = PlaylistList), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn list(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<PlaylistList>, ApiError> {
    let user = me(&auth.principal);
    let rows = state.svc().playlists().playlists(user).await.map_err(service_err)?;
    let folders = state.svc().playlists().playlist_folders(user).await.map_err(service_err)?;
    let ids: Vec<_> = folders.iter().flat_map(|f| [Some(f.id), f.parent]).flatten().collect();
    let uids = uid_map(&state, &ids).await?;
    let folders = folders
        .into_iter()
        .filter_map(|f| {
            Some(FolderDto {
                id: *uids.get(&f.id)?,
                parent: f.parent.and_then(|p| uids.get(&p).copied()),
                name: f.name,
            })
        })
        .collect();
    Ok(Json(PlaylistList {
        playlists: playlist_dtos(&state, &Urls::for_principal(&auth.principal), rows).await?,
        folders,
    }))
}

/// A new playlist of the caller's: empty, or a smart one its `rules` fill (not for a guest). Sent again with
/// the same `id`, it is the same one.
#[utoipa::path(post, operation_id = "create_playlist", path = "/api/playlists", tag = "playlists", request_body = NewPlaylist,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 201, body = PlaylistDto), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody, description = "no such folder of the caller's")))]
pub async fn create(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<NewPlaylist>,
) -> Result<(StatusCode, Json<PlaylistDto>), ApiError> {
    let user = me(&auth.principal);
    let folder = opt_row(&state, body.folder).await?;
    let playlists = state.svc().playlists();
    let id = match (body.rules, body.id) {
        (Some(_), Some(_)) => return Err(ApiError::BadRequest("a smart playlist's id is the server's")),
        (Some(rules), None) => {
            no_guest(&auth.principal)?;
            state.svc().smart().create(user, folder, &body.name, rules).await
        }
        (None, Some(uid)) => playlists.create_playlist_as(user, folder, &body.name, uid).await,
        (None, None) => playlists.create_playlist(user, folder, &body.name).await,
    }
    .map_err(service_err)?;
    Ok((StatusCode::CREATED, Json(playlist_dto(&state, &auth.principal, id).await?)))
}

/// Rules draw from the whole library, which a guest doesn't see.
fn no_guest(p: &Principal) -> Result<(), ApiError> {
    guest(p).map_or(Ok(()), |_| Err(ApiError::NotAllowed("a guest has no smart playlists")))
}

/// How many songs a preview shows.
const PREVIEWED: usize = 20;

/// How many songs these rules would hold, and the first of them.
#[utoipa::path(post, operation_id = "preview_smart_playlist", path = "/api/playlists/preview", tag = "playlists",
    request_body = SmartRules, security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = SmartPreview), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn preview(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Json(rules): Json<SmartRules>,
) -> Result<Json<SmartPreview>, ApiError> {
    let songs = state.svc().smart().preview(me(&auth.principal), &rules).await.map_err(service_err)?;
    let shown = songs.get(..PREVIEWED).unwrap_or(&songs);
    let mut tracks = tracks_for(&state, &Urls::for_principal(&auth.principal), shown).await?;
    Ok(Json(SmartPreview {
        songs: u32::try_from(songs.len()).unwrap_or(u32::MAX),
        first: shown.iter().filter_map(|r| tracks.remove(r)).collect(),
    }))
}

/// One playlist with its members and entries in order.
#[utoipa::path(get, operation_id = "get_playlist", path = "/api/playlists/{id}", tag = "playlists", params(("id" = PlaylistUid, Path)),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = PlaylistDetail), (status = 404, body = ErrorBody)))]
pub async fn get(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Playlist>,
) -> Result<Json<PlaylistDetail>, ApiError> {
    let user = me(&auth.principal);
    let playlist = playlist_dto(&state, &auth.principal, id).await?;
    let entries = state.svc().playlists().playlist_entries(user, id).await.map_err(service_err)?;
    let urls = Urls::for_principal(&auth.principal);
    let on_listenbrainz = match playlist.access {
        Access::Owner => state.svc().playlists().playlist_on_lb(id).await.map_err(service_err)?,
        _ => None,
    };
    Ok(Json(PlaylistDetail {
        playlist,
        members: members(&state, user, id).await?,
        entries: entry_dtos(&state, &urls, entries).await?,
        rules: state.svc().smart().rules(user, id).await.map_err(service_err)?,
        on_listenbrainz: on_listenbrainz.map(on_dto),
    }))
}

/// Rename, move to a folder, and/or change a smart playlist's rules (owner only).
#[utoipa::path(patch, operation_id = "patch_playlist", path = "/api/playlists/{id}", tag = "playlists", params(("id" = PlaylistUid, Path)),
    request_body = PlaylistPatch, security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = PlaylistDto), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn patch(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Playlist>,
    Json(body): Json<PlaylistPatch>,
) -> Result<Json<PlaylistDto>, ApiError> {
    let user = me(&auth.principal);
    let folder = match body.folder {
        Some(w) => Some(opt_row(&state, w.folder()).await?),
        None => None,
    };
    if let Some(rules) = body.rules {
        no_guest(&auth.principal)?;
        state.svc().smart().set_rules(user, id, rules).await.map_err(service_err)?;
    }
    state.svc().playlists().update_playlist(user, id, body.name.as_deref(), folder).await.map_err(service_err)?;
    Ok(Json(playlist_dto(&state, &auth.principal, id).await?))
}

/// Delete a playlist (owner only). An imported one is remembered, so importing again skips it
/// until it is restored (`/api/playlists/deleted-imports`).
#[utoipa::path(delete, operation_id = "delete_playlist", path = "/api/playlists/{id}", tag = "playlists", params(("id" = PlaylistUid, Path)),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 204), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn delete(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Playlist>,
) -> Result<StatusCode, ApiError> {
    let user = me(&auth.principal);
    state.svc().playlists().delete_playlist(user, id).await.map_err(service_err)?;
    Ok(StatusCode::NO_CONTENT)
}

/// "Save a copy": a new static playlist of the caller's with the entries of one they can see.
/// The way to edit a chorus-made playlist, whose entries are read-only (403 on entry changes).
#[utoipa::path(post, operation_id = "copy_playlist", path = "/api/playlists/{id}/copy", tag = "playlists",
    params(("id" = PlaylistUid, Path)), request_body = CopyPlaylist, security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 201, body = PlaylistDto), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn copy(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Playlist>,
    Json(body): Json<CopyPlaylist>,
) -> Result<(StatusCode, Json<PlaylistDto>), ApiError> {
    let user = me(&auth.principal);
    let folder = opt_row(&state, body.folder).await?;
    let copy =
        state.svc().playlists().copy_playlist(user, id, folder, body.name.as_deref()).await.map_err(service_err)?;
    Ok((StatusCode::CREATED, Json(playlist_dto(&state, &auth.principal, copy).await?)))
}

/// Add library recordings (owner and editors).
#[utoipa::path(post, path = "/api/playlists/{id}/entries", tag = "playlists", params(("id" = PlaylistUid, Path)),
    request_body = AddEntries, security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = EntriesAdded), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn add_entries(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Playlist>,
    Json(body): Json<AddEntries>,
) -> Result<Json<EntriesAdded>, ApiError> {
    let user = me(&auth.principal);
    let recordings: Vec<Id<Recording>> = rows(&state, &body.recordings).await?;
    let place = opt_row(&state, body.before).await?.map_or(Place::End, Place::Before);
    within_reach(&state, &auth.principal, &recordings).await?;
    let playlists = state.svc().playlists();
    let new = match guest(&auth.principal) {
        Some(g) => playlists.new_entries_of_guest(g, &recordings).await,
        None => playlists.new_entries(&recordings).await,
    }
    .map_err(service_err)?;
    let ids =
        state.svc().playlists().add_playlist_entries_as(user, id, place, &new, &body.ids).await.map_err(service_err)?;
    let uids = uid_map(&state, &ids).await?;
    Ok(Json(EntriesAdded {
        playlist: playlist_dto(&state, &auth.principal, id).await?,
        entries: ids.iter().filter_map(|i| uids.get(i).copied()).collect(),
    }))
}

/// Move entries (owner and editors): one, or several in the order given, all or none of them.
#[utoipa::path(post, path = "/api/playlists/{id}/entries/move", tag = "playlists", params(("id" = PlaylistUid, Path)),
    request_body = MoveEntry, security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = PlaylistDto), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn move_entry(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Playlist>,
    Json(body): Json<MoveEntry>,
) -> Result<Json<PlaylistDto>, ApiError> {
    let user = me(&auth.principal);
    let mut entries = vec![row(&state, body.entry).await?];
    for uid in body.with {
        entries.push(row(&state, uid).await?);
    }
    let place = opt_row(&state, body.before).await?.map_or(Place::End, Place::Before);
    state.svc().playlists().move_entries(user, id, &entries, place).await.map_err(service_err)?;
    Ok(Json(playlist_dto(&state, &auth.principal, id).await?))
}

/// Love every song of the playlist (anyone who may see it; the likes are the caller's). Songs not
/// in the library are liked by their title and artist and linked when they arrive.
#[utoipa::path(post, path = "/api/playlists/{id}/like-all", tag = "playlists", params(("id" = PlaylistUid, Path)),
    request_body = LikeAll, security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = LikedAll), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn like_all(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Playlist>,
    Json(body): Json<LikeAll>,
) -> Result<Json<LikedAll>, ApiError> {
    match state.scrobbles.like_playlist(me(&auth.principal), id, body.forward).await {
        Ok(d) => Ok(Json(LikedAll { liked: d.liked, kept: d.kept, skipped: d.skipped })),
        // The store answers "not found" for a playlist this user may not see.
        Err(chorus_services::scrobble::ScrobbleError::Store(e)) => Err(service_err(e.into())),
        Err(e) => Err(crate::service_call::internal("liking a playlist's songs")(&e)),
    }
}

/// Remove entries (owner and editors). Entries already gone are skipped.
#[utoipa::path(post, path = "/api/playlists/{id}/entries/remove", tag = "playlists", params(("id" = PlaylistUid, Path)),
    request_body = RemoveEntries, security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = PlaylistDto), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn remove_entries(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Playlist>,
    Json(body): Json<RemoveEntries>,
) -> Result<Json<PlaylistDto>, ApiError> {
    let user = me(&auth.principal);
    let mut entries = Vec::with_capacity(body.entries.len());
    for &e in &body.entries {
        // An entry removed meanwhile (its uuid gone) is no reason to fail the rest.
        match row::<PlaylistEntry>(&state, e).await {
            Ok(i) => entries.push(i),
            Err(ApiError::NotFound(_)) => {}
            Err(other) => return Err(other),
        }
    }
    state.svc().playlists().remove_playlist_entries(user, id, &entries).await.map_err(service_err)?;
    Ok(Json(playlist_dto(&state, &auth.principal, id).await?))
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
    let user = me(&auth.principal);
    let (entry, recording) = (row(&state, body.entry).await?, row(&state, body.recording).await?);
    state.svc().playlists().match_playlist_entry(user, id, entry, recording).await.map_err(service_err)?;
    Ok(Json(playlist_dto(&state, &auth.principal, id).await?))
}

/// Find the stream an unmatched entry names: search the stream providers and compare title,
/// artist and length. A sure match is kept when the caller may edit the playlist; an unsure one
/// comes back as `offers` to choose from. Takes up to 8 s.
#[utoipa::path(post, path = "/api/playlists/{id}/entries/find", tag = "playlists", params(("id" = PlaylistUid, Path)),
    request_body = FindEntry, security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = EntryFound), (status = 404, body = ErrorBody)))]
pub async fn find_entry(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Playlist>,
    Json(body): Json<FindEntry>,
) -> Result<Json<EntryFound>, ApiError> {
    let entry = row(&state, body.entry).await?;
    let now = chorus_domain::time::UnixMs(crate::now_ms());
    let with = Finder { discover: &state.discover, key: &state.key, art: &state.art, now };
    let found = state.svc().playlists().find_entry(me(&auth.principal), id, entry, with).await.map_err(service_err)?;
    Ok(Json(entry_found(&state, &auth.principal, found, now).await?))
}

/// A found song as the API answers it: its track, or the rows to choose from.
pub(crate) async fn entry_found(
    state: &ApiState,
    principal: &crate::Principal,
    found: FoundEntry,
    now: chorus_domain::time::UnixMs,
) -> Result<EntryFound, ApiError> {
    let ended = |outcome| EntryFound { outcome, track: None, kept: false, offers: Vec::new(), why: None };
    Ok(match found {
        FoundEntry::Plays { recording, kept } => {
            let tracks = state.svc().playlists().playable_tracks(&[recording]).await.map_err(service_err)?;
            let urls = Urls::for_principal(principal);
            if let Some(t) = tracks.get(&recording)
                && let Some(metadata) = &state.ports.metadata
            {
                metadata.learn_soon(t.album_id);
            }
            let track = tracks.get(&recording).map(|t| track_dto(state, &urls, t));
            EntryFound { track, kept, ..ended(EntryLookup::Found) }
        }
        FoundEntry::Unsure { hits, .. } => {
            let offers = hits.iter().map(|h| hit_dto(h, &state.key, now)).collect();
            EntryFound { offers, ..ended(EntryLookup::Unsure) }
        }
        FoundEntry::NotFound(NotFound::NoName) => ended(EntryLookup::NoName),
        FoundEntry::NotFound(NotFound::NoResult) => ended(EntryLookup::NoResult),
        FoundEntry::NotFound(NotFound::Partly | NotFound::NoProvider) => {
            EntryFound { why: state.discover.silence(), ..ended(EntryLookup::NoProvider) }
        }
    })
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct HistoryQuery {
    /// Older than this edit (the previous page's `next`).
    pub before: Option<EventUid>,
    /// At most this many (default 50, at most 200).
    pub limit: Option<u32>,
    /// New names and members too, not only what happened to the entries (an older app can't read those).
    #[serde(default)]
    pub all: bool,
}

fn edit_dto(e: PlaylistEditRow) -> Result<PlaylistEditDto, ApiError> {
    let uid = |t: &str| Uid::parse(t).map_err(|_| ApiError::Internal);
    let op = match e.edit {
        EntryEdit::Added { .. } => PlaylistEditOp::Added,
        EntryEdit::Removed { .. } => PlaylistEditOp::Removed,
        EntryEdit::Moved { .. } | EntryEdit::Arranged { .. } => PlaylistEditOp::Moved,
        EntryEdit::Matched { .. } => PlaylistEditOp::Matched,
        EntryEdit::Renamed { .. } => PlaylistEditOp::Renamed,
        EntryEdit::Member { .. } => PlaylistEditOp::Member,
    };
    let entries = u32::try_from(e.edit.count()).unwrap_or(u32::MAX);
    let role = |r: Option<Role>| r.map(|r| r.as_str().to_owned());
    let (member, before, after) = match e.edit {
        EntryEdit::Renamed { before, after } => (None, Some(before), Some(after)),
        EntryEdit::Member { name, before, after, .. } => (Some(name), role(before), role(after)),
        _ => (None, None, None),
    };
    Ok(PlaylistEditDto {
        id: uid(&e.uuid)?,
        at: e.at,
        by: e.by,
        op,
        entries,
        song: e.song,
        member,
        before,
        after,
        undoes: e.undoes.as_deref().map(uid).transpose()?,
        undone_by: e.undone_by.as_deref().map(uid).transpose()?,
    })
}

/// An event named by uuid, as a row id (unknown: not found).
async fn event_id(state: &ApiState, uid: EventUid) -> Result<i64, ApiError> {
    Ok(crate::found::named(state, uid, "playlist edit").await?.raw())
}

/// Name the songs of `edits` as the guest found them; one they never reached has no name.
async fn say_as_found(
    state: &ApiState,
    guest: &Principal,
    playlist: Id<Playlist>,
    edits: &mut [PlaylistEditRow],
) -> Result<(), ApiError> {
    let entries = state.svc().playlists().playlist_entries(guest.user().id, playlist).await.map_err(service_err)?;
    let there: HashMap<i64, Id<Recording>> =
        entries.iter().filter_map(|e| Some((e.id.raw(), e.matched.recording()?))).collect();
    let song = |edit: &EntryEdit| match edit {
        EntryEdit::Added { entries } | EntryEdit::Removed { entries } => {
            entries.first()?.get("recording_id")?.as_i64().map(Id::from_raw)
        }
        EntryEdit::Moved { entry, .. } | EntryEdit::Matched { entry, .. } => there.get(entry).copied(),
        EntryEdit::Arranged { entries } => there.get(&entries.first()?.0).copied(),
        EntryEdit::Renamed { .. } | EntryEdit::Member { .. } => None,
    };
    let songs: Vec<_> = edits.iter().map(|e| song(&e.edit)).collect();
    let reached: Vec<_> = songs.iter().flatten().copied().collect();
    let tracks = tracks_for(state, &Urls::for_principal(guest), &reached).await?;
    for (edit, song) in edits.iter_mut().zip(songs) {
        edit.song = song.and_then(|s| tracks.get(&s)).map(|t| t.title.clone());
    }
    Ok(())
}

/// The playlist's history: every add, removal, move and hand match by a person, newest first, and with `all` its
/// new names and members
/// (anyone who can read the playlist).
#[utoipa::path(get, operation_id = "playlist_history", path = "/api/playlists/{id}/history", tag = "playlists",
    params(("id" = PlaylistUid, Path), HistoryQuery), security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = PlaylistHistory), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn history(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Playlist>,
    Query(q): Query<HistoryQuery>,
) -> Result<Json<PlaylistHistory>, ApiError> {
    let before = match q.before {
        Some(uid) => Some(event_id(&state, uid).await?),
        None => None,
    };
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let user = me(&auth.principal);
    let mut rows =
        state.svc().playlists().playlist_history(user, id, before, limit + 1, q.all).await.map_err(service_err)?;
    if guest(&auth.principal).is_some() {
        say_as_found(&state, &auth.principal, id, &mut rows).await?;
    }
    let more = rows.len() > limit as usize;
    let items = rows.into_iter().take(limit as usize).map(edit_dto).collect::<Result<Vec<_>, _>>()?;
    let next = if more { items.last().map(|e| e.id) } else { None };
    Ok(Json(PlaylistHistory { items, next }))
}

/// Take back one edit of the playlist (owner and editors): removed entries come back in their
/// places, added ones go, a move or a match is reversed, and for the owner a name or a member. Refused once undone, or when those
/// entries changed since. The answer is the playlist as it is now; the undo is itself an edit.
#[utoipa::path(post, operation_id = "undo_playlist_edit", path = "/api/playlists/{id}/history/{edit}/undo", tag = "playlists",
    params(("id" = PlaylistUid, Path), ("edit" = EventUid, Path)), security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = PlaylistDto), (status = 400, body = ErrorBody, description = "already undone, or changed since"),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn undo_edit(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    axum::extract::Path((playlist, edit)): axum::extract::Path<(PlaylistUid, EventUid)>,
) -> Result<Json<PlaylistDto>, ApiError> {
    let (user, id) = (me(&auth.principal), live(&state, playlist).await?);
    let event = event_id(&state, edit).await?;
    state.svc().playlists().undo_playlist_edit(user, id, event).await.map_err(service_err)?;
    Ok(Json(playlist_dto(&state, &auth.principal, id).await?))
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
    let user = me(&auth.principal);
    require_owner(&state, user, id, "only the owner manages members").await?;
    let member = state
        .svc()
        .accounts()
        .user_by_name(&body.user)
        .await
        .map_err(service_err)?
        .ok_or(ApiError::NotFound("user"))?;
    let changed =
        state.svc().playlists().set_playlist_member(user, id, member.id, body.role).await.map_err(service_err)?;
    Ok(Json(Members { changed, members: members(&state, user, id).await? }))
}

/// Hand the playlist to another user: its owner may, and so may an admin, for any user's
/// playlist (owner decisions, session 012 and 2026-12-11; admin power needs a browser session,
/// as every admin route). The new owner must be an enabled user; the previous owner stays on as
/// an editor, the new owner stops being a member, and the playlist leaves the previous owner's
/// folder. Every member's next sync sees it. A playlist chorus generates can't be handed over
/// (400; save a copy). The answer is the playlist as the caller now sees it.
#[utoipa::path(put, path = "/api/playlists/{id}/owner", tag = "playlists", operation_id = "transfer_playlist",
    params(("id" = PlaylistUid, Path)), request_body = TransferPlaylist, security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = PlaylistDto), (status = 400, body = ErrorBody, description = "to themselves, a disabled account, or a generated playlist"),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody, description = "no such playlist, or (for its owner) no such user")))]
pub async fn transfer(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Playlist>,
    Json(body): Json<TransferPlaylist>,
) -> Result<Json<PlaylistDto>, ApiError> {
    let user = me(&auth.principal);
    // An admin may move any playlist (no membership needed, so no access check: a stranger
    // admin learns nothing an admin can't already see). Everyone else must own it.
    let by = if auth.principal.allows(Scope::Admin) {
        TransferBy::Admin
    } else {
        require_owner(&state, user, id, "only the owner (or an admin) hands a playlist over").await?;
        TransferBy::Owner(user)
    };
    let to = state
        .svc()
        .accounts()
        .user_by_name(&body.user)
        .await
        .map_err(service_err)?
        .ok_or(ApiError::NotFound("user"))?;
    state.svc().playlists().transfer_playlist(by, id, to.id).await.map_err(service_err)?;
    Ok(Json(playlist_dto(&state, &auth.principal, id).await?))
}

/// Only the owner learns whether a user name exists: this access check comes before any user
/// lookup, so a stranger gets the playlist's 404 and a member a 403.
async fn require_owner(state: &ApiState, user: UserId, id: Id<Playlist>, why: &'static str) -> Result<(), ApiError> {
    match state.svc().playlists().playlist_access(user, id).await.map_err(service_err)? {
        None => Err(ApiError::NotFound("playlist")),
        Some(a) if !a.manages() => Err(ApiError::NotAllowed(why)),
        Some(_) => Ok(()),
    }
}

/// The caller's folders are listed with `GET /api/playlists`; this makes a new one.
#[utoipa::path(post, path = "/api/playlist-folders", tag = "playlists", request_body = NewFolder,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 201, body = FolderDto), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn create_folder(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<NewFolder>,
) -> Result<(StatusCode, Json<FolderDto>), ApiError> {
    let user = me(&auth.principal);
    let parent = opt_row(&state, body.parent).await?;
    let id = state.svc().playlists().create_playlist_folder(user, parent, &body.name).await.map_err(service_err)?;
    Ok((StatusCode::CREATED, Json(folder_dto(&state, user, id).await?)))
}

async fn folder_dto(state: &ApiState, user: UserId, id: Id<PlaylistFolder>) -> Result<FolderDto, ApiError> {
    let f = state
        .svc()
        .playlists()
        .playlist_folders(user)
        .await
        .map_err(service_err)?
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
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<PlaylistFolder>,
    Json(body): Json<FolderPatch>,
) -> Result<Json<FolderDto>, ApiError> {
    let user = me(&auth.principal);
    let parent = match body.parent {
        Some(w) => Some(opt_row(&state, w.folder()).await?),
        None => None,
    };
    state.svc().playlists().update_folder(user, id, body.name.as_deref(), parent).await.map_err(service_err)?;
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
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<PlaylistFolder>,
    Query(q): Query<DeleteFolderQuery>,
) -> Result<StatusCode, ApiError> {
    let (user, contents) = (me(&auth.principal), q.contents.unwrap_or(FolderContents::Keep));
    state.svc().playlists().delete_playlist_folder(user, id, contents).await.map_err(service_err)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The caller's deleted playlists that can still come back, newest first. They are kept for 30 days.
#[utoipa::path(get, path = "/api/playlists/deleted", tag = "playlists",
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = [DeletedPlaylistDto])))]
pub async fn deleted_playlists(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<DeletedPlaylistDto>>, ApiError> {
    let now = UnixMs(crate::now_ms());
    let rows = state.svc().playlists().deleted_playlists(me(&auth.principal), now).await.map_err(service_err)?;
    let dto = |d: DeletedPlaylist| DeletedPlaylistDto {
        id: d.uid,
        name: d.name,
        entries: d.entries,
        deleted_at: d.deleted_at,
    };
    Ok(Json(rows.into_iter().map(dto).collect()))
}

/// Bring a deleted playlist back: its songs in their order, folder, members and rules, under the id it had. A song
/// that is gone from the library meanwhile stays in its place by its name.
#[utoipa::path(post, path = "/api/playlists/deleted/{id}/restore", tag = "playlists",
    security(("device_key" = ["playlists"]), ("session" = [])),
    params(("id" = PlaylistUid, Path)),
    responses((status = 200, body = PlaylistDto),
              (status = 404, description = "Not a deleted playlist of the caller's, or deleted too long ago", body = ErrorBody)))]
pub async fn restore_playlist(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Path(uid): Path<PlaylistUid>,
) -> Result<Json<PlaylistDto>, ApiError> {
    let id = state.svc().playlists().restore_playlist(me(&auth.principal), uid).await.map_err(service_err)?;
    Ok(Json(playlist_dto(&state, &auth.principal, id).await?))
}

/// The caller's deleted imports, newest first.
#[utoipa::path(get, path = "/api/playlists/deleted-imports", tag = "playlists",
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = [DeletedImportDto])))]
pub async fn deleted_imports(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<DeletedImportDto>>, ApiError> {
    let rows = state.svc().playlists().deleted_imports(me(&auth.principal)).await.map_err(service_err)?;
    Ok(Json(
        rows.into_iter()
            .map(|d| DeletedImportDto { source: d.source, name: d.name, deleted_at: d.deleted_at })
            .collect(),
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
    let user = me(&auth.principal);
    let restored = state.svc().playlists().restore_deleted_import(user, &body.source).await.map_err(service_err)?;
    Ok(Json(Restored { restored }))
}
