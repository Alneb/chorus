//! Playlists for Subsonic apps (`getPlaylists`, `getPlaylist`, `createPlaylist`,
//! `updatePlaylist`, `deletePlaylist`) over chorus's playlist store (design/API-PER-USER.md
//! §Subsonic playlists).
//!
//! * Ids are `pl-<uuid>` (the playlist's public id). The caller sees their own playlists and the
//!   ones shared with them; access is the store's (a playlist they can't see is "not found", an
//!   owner-only change by an editor is error 50).
//! * A Subsonic song needs a file, so only entries with a playable track are listed. Indexes
//!   (`songIndexToRemove`) count those listed entries, as the app saw them. Entries the app never
//!   saw (unmatched ones) are never removed through Subsonic, not even by `createPlaylist` with
//!   `playlistId`, which replaces the listed entries only.
//! * `comment` and `public` are ignored: chorus keeps no comment, and shares by invitation only.

use axum::response::Response;
use chorus_domain::id::{PlaylistEntryId, PlaylistId, UserId};
use chorus_services::model::{DeviceRow, NewEntry, Personal, TrackRow};
use chorus_services::{ServiceError, Services};

use crate::ids::SubsonicId;
use crate::response::{ErrorCode, Format, SubsonicError, ok, to_value};
use crate::{Method, Params, internal, payload};

/// A service refusal as the app's error; anything else is logged.
pub(crate) fn refused(e: ServiceError) -> SubsonicError {
    match e {
        ServiceError::NotFound(what) => SubsonicError::not_found(what),
        ServiceError::Forbidden(why) => SubsonicError::new(ErrorCode::NotAuthorized, why),
        ServiceError::Refused(why) | ServiceError::Conflict(why) => SubsonicError::new(ErrorCode::Generic, why),
        e @ ServiceError::Store(_) => internal(&e),
    }
}

/// Answer one of the playlist methods.
pub(crate) async fn answer(
    svc: Services<'_>,
    method: Method,
    p: &Params,
    f: Format,
    device: &DeviceRow,
    st: &Personal,
) -> Result<Response, SubsonicError> {
    let user = device.user.id;
    match method {
        Method::GetPlaylists => list(svc, p, f, device).await,
        Method::GetPlaylist => {
            let id = playlist_id(svc, p.require("id")?).await?;
            one(svc, f, user, id, st).await
        }
        Method::CreatePlaylist => {
            let id = create(svc, p, user).await?;
            one(svc, f, user, id, st).await
        }
        Method::UpdatePlaylist => {
            update(svc, p, user).await?;
            Ok(ok(f, None, None))
        }
        Method::DeletePlaylist => {
            let id = playlist_id(svc, p.require("id")?).await?;
            svc.playlists().delete_playlist(user, id).await.map_err(refused)?;
            Ok(ok(f, None, None))
        }
        _ => Err(SubsonicError::new(ErrorCode::Generic, "not a playlist method")),
    }
}

async fn playlist_id(svc: Services<'_>, raw: &str) -> Result<PlaylistId, SubsonicError> {
    match SubsonicId::find(svc, raw).await.map_err(|e| internal(&e))? {
        Some(SubsonicId::Playlist(id)) => Ok(id),
        _ => Err(SubsonicError::not_found("playlist")),
    }
}

/// The entries an app sees, in order: those with a playable track.
async fn listed(
    svc: Services<'_>,
    user: UserId,
    id: PlaylistId,
) -> Result<Vec<(PlaylistEntryId, TrackRow)>, SubsonicError> {
    svc.playlists().playable_entries(user, id).await.map_err(refused)
}

fn tracks_of(entries: Vec<(PlaylistEntryId, TrackRow)>) -> Vec<TrackRow> {
    entries.into_iter().map(|(_, t)| t).collect()
}

/// `getPlaylists`: the caller's own and shared playlists. `username` may only name the caller
/// (another user's playlists are theirs; Subsonic reserves it for admins, chorus for nobody).
async fn list(svc: Services<'_>, p: &Params, f: Format, device: &DeviceRow) -> Result<Response, SubsonicError> {
    if p.get("username").is_some_and(|u| !u.eq_ignore_ascii_case(&device.user.name)) {
        return Err(SubsonicError::new(ErrorCode::NotAuthorized, "only your own playlists are listed"));
    }
    let user = device.user.id;
    let mut out = Vec::new();
    for row in svc.playlists().playlists(user).await.map_err(refused)? {
        let tracks = tracks_of(listed(svc, user, row.id).await?);
        out.push(payload::playlist(&row, &tracks, &Personal::default(), false));
    }
    Ok(ok(f, Some("playlists"), Some(serde_json::json!({ "playlist": to_value(&out)? }))))
}

/// `getPlaylist`, and the answer of `createPlaylist`: the playlist with its listed songs.
async fn one(
    svc: Services<'_>,
    f: Format,
    user: UserId,
    id: PlaylistId,
    st: &Personal,
) -> Result<Response, SubsonicError> {
    let row = svc.playlists().playlist(user, id).await.map_err(refused)?;
    let tracks = tracks_of(listed(svc, user, id).await?);
    Ok(ok(f, Some("playlist"), Some(to_value(&payload::playlist(&row, &tracks, st, true))?)))
}

/// New entries for every `key` song id, in order (every id checked before anything is written).
async fn songs(svc: Services<'_>, p: &Params, key: &str) -> Result<Vec<NewEntry>, SubsonicError> {
    let mut recordings = Vec::new();
    for raw in p.all(key) {
        let Some(SubsonicId::Track(t)) = SubsonicId::find(svc, raw).await.map_err(|e| internal(&e))? else {
            return Err(SubsonicError::not_found("song"));
        };
        let track =
            svc.library().track(t).await.map_err(|e| internal(&e))?.ok_or_else(|| SubsonicError::not_found("song"))?;
        recordings.push(track.recording);
    }
    svc.playlists().new_entries(&recordings).await.map_err(|e| internal(&e))
}

/// `createPlaylist`: a new playlist (`name`), or (`playlistId`) the listed entries replaced by
/// the given songs, renamed too when `name` is given.
async fn create(svc: Services<'_>, p: &Params, user: UserId) -> Result<PlaylistId, SubsonicError> {
    let new = songs(svc, p, "songId").await?;
    let name = p.get("name");
    let Some(raw) = p.get("playlistId") else {
        let name = name.ok_or_else(|| SubsonicError::missing("name"))?;
        return svc.playlists().create_with_entries(user, name, &new).await.map_err(refused);
    };
    let id = playlist_id(svc, raw).await?;
    let old: Vec<_> = listed(svc, user, id).await?.into_iter().map(|(e, _)| e).collect();
    svc.playlists().replace_entries(user, id, name, &old, &new).await.map_err(refused)?;
    Ok(id)
}

/// `updatePlaylist`: `name`, `songIndexToRemove` (positions in the listed songs, before any
/// adds) and `songIdToAdd` (appended), in one transaction.
async fn update(svc: Services<'_>, p: &Params, user: UserId) -> Result<(), SubsonicError> {
    let id = playlist_id(svc, p.require("playlistId")?).await?;
    let entries = listed(svc, user, id).await?;
    let mut gone = Vec::new();
    for raw in p.all("songIndexToRemove") {
        let entry = raw.parse::<usize>().ok().and_then(|i| entries.get(i)).ok_or_else(|| {
            SubsonicError::new(ErrorCode::Generic, format!("songIndexToRemove {raw} is not a position in the playlist"))
        })?;
        gone.push(entry.0);
    }
    let new = songs(svc, p, "songIdToAdd").await?;
    let name = p.get("name");
    svc.playlists().edit_entries(user, id, name, &gone, &new).await.map_err(refused)
}
