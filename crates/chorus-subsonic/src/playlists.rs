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

use chorus_domain::id::{PlaylistEntryId, PlaylistId, UserId};
use chorus_domain::playlist::EntryMatch;
use chorus_store::{DeviceRow, EntryFacts, NewEntry, Personal, Place, Store, StoreError, TrackRow, WriteTx};
use axum::response::Response;

use crate::ids::SubsonicId;
use crate::response::{ErrorCode, Format, SubsonicError, ok, to_value};
use crate::{Method, Params, internal, payload};

/// A store refusal as the app's error; anything else is logged.
fn refused(e: StoreError) -> SubsonicError {
    match e {
        StoreError::NotFound(what) => SubsonicError::not_found(what),
        StoreError::Forbidden(why) => SubsonicError::new(ErrorCode::NotAuthorized, why),
        StoreError::Refused(why) => SubsonicError::new(ErrorCode::Generic, why),
        e => internal(&e),
    }
}

/// Answer one of the playlist methods.
pub(crate) async fn answer(
    store: &Store,
    method: Method,
    p: &Params,
    f: Format,
    device: &DeviceRow,
    st: &Personal,
) -> Result<Response, SubsonicError> {
    let user = device.user.id;
    match method {
        Method::GetPlaylists => list(store, p, f, device).await,
        Method::GetPlaylist => {
            let id = playlist_id(store, p.require("id")?).await?;
            one(store, f, user, id, st).await
        }
        Method::CreatePlaylist => {
            let id = create(store, p, user).await?;
            one(store, f, user, id, st).await
        }
        Method::UpdatePlaylist => {
            update(store, p, user).await?;
            Ok(ok(f, None, None))
        }
        Method::DeletePlaylist => {
            let id = playlist_id(store, p.require("id")?).await?;
            write(store, async |tx| tx.delete_playlist(user, id).await).await?;
            Ok(ok(f, None, None))
        }
        _ => Err(SubsonicError::new(ErrorCode::Generic, "not a playlist method")),
    }
}

/// Run `f` in one write transaction, committed only when it succeeds.
async fn write<T>(store: &Store, f: impl AsyncFnOnce(&mut WriteTx) -> Result<T, StoreError>) -> Result<T, SubsonicError> {
    let mut tx = store.write().await.map_err(refused)?;
    let out = f(&mut tx).await.map_err(refused)?;
    tx.commit().await.map_err(refused)?;
    Ok(out)
}

async fn playlist_id(store: &Store, raw: &str) -> Result<PlaylistId, SubsonicError> {
    match SubsonicId::find(store, raw).await.map_err(|e| internal(&e))? {
        Some(SubsonicId::Playlist(id)) => Ok(id),
        _ => Err(SubsonicError::not_found("playlist")),
    }
}

/// The entries an app sees, in order: those with a playable track.
async fn listed(store: &Store, user: UserId, id: PlaylistId) -> Result<Vec<(PlaylistEntryId, TrackRow)>, SubsonicError> {
    let rows = store.playlist_entries(user, id).await.map_err(refused)?;
    let recordings: Vec<_> = rows.iter().filter_map(|e| e.matched.recording()).collect();
    let tracks = store.playable_tracks(&recordings).await.map_err(|e| internal(&e))?;
    Ok(rows
        .into_iter()
        .filter_map(|e| Some((e.id, tracks.get(&e.matched.recording()?)?.clone())))
        .collect())
}

fn tracks_of(entries: Vec<(PlaylistEntryId, TrackRow)>) -> Vec<TrackRow> {
    entries.into_iter().map(|(_, t)| t).collect()
}

/// `getPlaylists`: the caller's own and shared playlists. `username` may only name the caller
/// (another user's playlists are theirs; Subsonic reserves it for admins, chorus for nobody).
async fn list(store: &Store, p: &Params, f: Format, device: &DeviceRow) -> Result<Response, SubsonicError> {
    if p.get("username").is_some_and(|u| u != device.user.name) {
        return Err(SubsonicError::new(ErrorCode::NotAuthorized, "only your own playlists are listed"));
    }
    let user = device.user.id;
    let mut out = Vec::new();
    for row in store.playlists(user).await.map_err(refused)? {
        let tracks = tracks_of(listed(store, user, row.id).await?);
        out.push(payload::playlist(&row, &tracks, &Personal::default(), false));
    }
    Ok(ok(f, Some("playlists"), Some(serde_json::json!({ "playlist": to_value(&out)? }))))
}

/// `getPlaylist`, and the answer of `createPlaylist`: the playlist with its listed songs.
async fn one(store: &Store, f: Format, user: UserId, id: PlaylistId, st: &Personal) -> Result<Response, SubsonicError> {
    let row = store.playlist(user, id).await.map_err(refused)?;
    let tracks = tracks_of(listed(store, user, id).await?);
    Ok(ok(f, Some("playlist"), Some(to_value(&payload::playlist(&row, &tracks, st, true))?)))
}

/// New entries for every `key` song id, in order (every id checked before anything is written).
async fn songs(store: &Store, p: &Params, key: &str) -> Result<Vec<NewEntry>, SubsonicError> {
    let mut recordings = Vec::new();
    for raw in p.all(key) {
        let Some(SubsonicId::Track(t)) = SubsonicId::find(store, raw).await.map_err(|e| internal(&e))? else {
            return Err(SubsonicError::not_found("song"));
        };
        let track = store.track(t).await.map_err(|e| internal(&e))?.ok_or_else(|| SubsonicError::not_found("song"))?;
        recordings.push(track.recording);
    }
    let facts = store.entry_facts(&recordings).await.map_err(|e| internal(&e))?;
    Ok(recordings
        .iter()
        .map(|r| NewEntry {
            matched: EntryMatch::Resolved(*r),
            hints: facts.get(r).map(EntryFacts::hints).unwrap_or_default(),
        })
        .collect())
}

/// `createPlaylist`: a new playlist (`name`), or (`playlistId`) the listed entries replaced by
/// the given songs, renamed too when `name` is given.
async fn create(store: &Store, p: &Params, user: UserId) -> Result<PlaylistId, SubsonicError> {
    let new = songs(store, p, "songId").await?;
    let name = p.get("name");
    match p.get("playlistId") {
        Some(raw) => {
            let id = playlist_id(store, raw).await?;
            let old: Vec<_> = listed(store, user, id).await?.into_iter().map(|(e, _)| e).collect();
            write(store, async |tx| {
                if let Some(n) = name {
                    tx.rename_playlist(user, id, n).await?;
                }
                tx.remove_playlist_entries(user, id, &old).await?;
                tx.add_playlist_entries(user, id, Place::End, &new).await
            })
            .await?;
            Ok(id)
        }
        None => {
            let name = name.ok_or_else(|| SubsonicError::missing("name"))?;
            write(store, async |tx| {
                let id = tx.create_playlist(user, None, name).await?;
                tx.add_playlist_entries(user, id, Place::End, &new).await?;
                Ok(id)
            })
            .await
        }
    }
}

/// `updatePlaylist`: `name`, `songIndexToRemove` (positions in the listed songs, before any
/// adds) and `songIdToAdd` (appended), in one transaction.
async fn update(store: &Store, p: &Params, user: UserId) -> Result<(), SubsonicError> {
    let id = playlist_id(store, p.require("playlistId")?).await?;
    let entries = listed(store, user, id).await?;
    let mut gone = Vec::new();
    for raw in p.all("songIndexToRemove") {
        let entry = raw.parse::<usize>().ok().and_then(|i| entries.get(i)).ok_or_else(|| {
            SubsonicError::new(ErrorCode::Generic, format!("songIndexToRemove {raw} is not a position in the playlist"))
        })?;
        gone.push(entry.0);
    }
    let new = songs(store, p, "songIdToAdd").await?;
    let name = p.get("name");
    write(store, async |tx| {
        if let Some(n) = name {
            tx.rename_playlist(user, id, n).await?;
        }
        if !gone.is_empty() {
            tx.remove_playlist_entries(user, id, &gone).await?;
        }
        if !new.is_empty() {
            tx.add_playlist_entries(user, id, Place::End, &new).await?;
        }
        Ok(())
    })
    .await
}
