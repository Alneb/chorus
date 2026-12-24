//! Playlists: the caller's own and those shared with them. As with Subsonic, an app sees the
//! entries that have a song to play; the others stay where they are, untouched by its edits.
//! An entry's `PlaylistItemId` is its public id, so removing and moving name the entry itself, not
//! a position that may have changed.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chorus_domain::entity::PlaylistEntry;
use chorus_domain::id::{PlaylistEntryId, PlaylistId, RecordingId, Uid};
use chorus_services::model::{DeviceRow, Named, NewEntry, Place};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::found::{Forgotten, used_all};
use crate::items::Looks;
use crate::request::{Call, Refused, field, guid, named, parse_ids, text};
use crate::{JellyfinState, dto};

pub(crate) async fn answer(
    app: &JellyfinState,
    call: &Call,
    device: &DeviceRow,
    path: &[&str],
) -> Result<Response, Refused> {
    let (id, rest) = match path {
        ["playlists"] if call.is("POST") => return create(app, call, device).await,
        [_, id, rest @ ..] => (playlist(app, id).await?, rest),
        _ => return Err(Refused::NotFound("playlist")),
    };
    match call.parts.method.as_str() {
        "GET" | "HEAD" => shown(app, call, device, id, rest).await,
        "POST" | "DELETE" => {
            change(app, call, device, id, rest).await?;
            Ok(StatusCode::NO_CONTENT.into_response())
        }
        _ => Err(UNKNOWN),
    }
}

const UNKNOWN: Refused = Refused::NotFound("this part of Jellyfin's API is not here");

/// What a playlist holds and who may change it.
async fn shown(
    app: &JellyfinState,
    call: &Call,
    device: &DeviceRow,
    id: PlaylistId,
    rest: &[&str],
) -> Result<Response, Refused> {
    let (user, playlists) = (device.user.id, app.svc().playlists());
    let body = match *rest {
        [] => {
            let songs = playlists.playable_entries(user, id).await?;
            let ids: Vec<String> = songs.iter().map(|(_, t)| guid(t.uid.uuid())).collect();
            json!({ "OpenAccess": false, "Shares": [], "ItemIds": ids })
        }
        ["items"] => songs(app, call, device, id).await?,
        ["users", ref one @ ..] => {
            let row = playlists.playlist(user, id).await?;
            let mine = json!({ "UserId": guid(device.user.uid.uuid()), "CanEdit": row.access.edits_entries() });
            if one.is_empty() { json!([mine]) } else { mine }
        }
        _ => return Err(UNKNOWN),
    };
    Ok(Json(body).into_response())
}

/// The requests that change a playlist; the use cases check that the caller may.
async fn change(
    app: &JellyfinState,
    call: &Call,
    device: &DeviceRow,
    id: PlaylistId,
    rest: &[&str],
) -> Result<(), Refused> {
    let (user, playlists) = (device.user.id, app.svc().playlists());
    match (rest, call.is("DELETE")) {
        ([], true) => Ok(playlists.delete_playlist(user, id).await?),
        ([], false) => update(app, call, device, id).await,
        (["items"], true) => {
            let gone = entry_ids(app, &call.ids("entryids")?).await?;
            Ok(playlists.edit_entries(user, id, None, &gone, &[]).await?)
        }
        (["items"], false) => {
            let new = entries(app, device, &call.ids("ids")?).await?;
            Ok(playlists.edit_entries(user, id, None, &[], &new).await?)
        }
        (["items", entry, "move", to], false) => move_to(app, device, id, entry, to).await,
        _ => Err(UNKNOWN),
    }
}

async fn playlist(app: &JellyfinState, raw: &str) -> Result<PlaylistId, Refused> {
    match named(app, raw).await? {
        Named::Playlist(p) => Ok(p),
        _ => Err(Refused::NotFound("playlist")),
    }
}

/// A playlist as an item, with the length of its songs.
pub(crate) async fn one(app: &JellyfinState, device: &DeviceRow, id: PlaylistId) -> Result<Value, Refused> {
    let playlists = app.svc().playlists();
    let row = playlists.playlist(device.user.id, id).await?;
    let songs = playlists.playable_entries(device.user.id, id).await?;
    Ok(dto::playlist(&app.server_id, &row, songs.iter().filter_map(|(_, t)| t.duration_ms).sum()))
}

/// A page of a playlist's songs, in its order.
pub(crate) async fn songs(
    app: &JellyfinState,
    call: &Call,
    device: &DeviceRow,
    id: PlaylistId,
) -> Result<Value, Refused> {
    let all = app.svc().playlists().playable_entries(device.user.id, id).await?;
    let (start, limit) = call.page();
    let total = all.len();
    let (entries, rows): (Vec<PlaylistEntryId>, Vec<_>) = all.into_iter().skip(start).take(limit).unzip();
    let uids = app.svc().ids().uids_of(&entries).await?;
    let looks = Looks::of(app, device, &rows).await?;
    let look = looks.look(app, call.wants("mediasources"));
    let shown = entries.iter().zip(&rows).map(|(entry, row)| {
        let mut item = look.song(row);
        item["PlaylistItemId"] = json!(uids.get(entry).map(|u| guid(u.uuid())));
        item
    });
    Ok(dto::page(shown.collect(), total, start))
}

/// New entries for the songs these ids name; an album is its songs, a playlist its own.
async fn entries(app: &JellyfinState, device: &DeviceRow, ids: &[Uuid]) -> Result<Vec<NewEntry>, Refused> {
    let svc = app.svc();
    let found = used_all(app, device, ids, Forgotten::Ask).await?;
    let mut recordings: Vec<RecordingId> = Vec::new();
    for id in ids {
        match found.get(id) {
            Some(Named::Track(t)) => {
                recordings.push(svc.library().track(*t).await?.ok_or(Refused::NotFound("song"))?.recording);
            }
            Some(Named::Album(a)) => {
                recordings.extend(svc.library().album_tracks(*a).await?.iter().map(|t| t.recording));
            }
            Some(Named::Playlist(p)) => {
                let songs = svc.playlists().playable_entries(device.user.id, *p).await?;
                recordings.extend(songs.iter().map(|(_, t)| t.recording));
            }
            // Before anything is written: a bad id changes nothing.
            _ => return Err(Refused::NotFound("song")),
        }
    }
    Ok(svc.playlists().new_entries(&recordings).await?)
}

async fn entry_ids(app: &JellyfinState, ids: &[Uuid]) -> Result<Vec<PlaylistEntryId>, Refused> {
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        // One already gone is what the app wants.
        out.extend(app.svc().ids().live(Uid::<PlaylistEntry>::from_uuid(*id)).await?);
    }
    Ok(out)
}

fn ids_in(body: &Value) -> Result<Option<Vec<Uuid>>, Refused> {
    let Some(ids) = field(body, "Ids").and_then(Value::as_array) else { return Ok(None) };
    parse_ids(ids.iter().filter_map(Value::as_str)).map(Some)
}

/// `POST /Playlists`: from the body, or (older apps) from the query.
async fn create(app: &JellyfinState, call: &Call, device: &DeviceRow) -> Result<Response, Refused> {
    let body = call.json()?;
    let name = text(&body, "Name").or_else(|| call.get("name"));
    let name = name.ok_or_else(|| Refused::Bad("a playlist needs a name".to_owned()))?;
    let ids = match ids_in(&body)? {
        Some(ids) => ids,
        None => call.ids("ids")?,
    };
    let new = entries(app, device, &ids).await?;
    let id = app.svc().playlists().create_with_entries(device.user.id, name, &new).await?;
    let uid = app.svc().ids().uid_of(id).await?.ok_or(Refused::NotFound("playlist"))?;
    Ok(Json(json!({ "Id": guid(uid.uuid()) })).into_response())
}

/// `POST /Playlists/{id}`: a new name, and with `Ids` new songs in place of those listed.
/// Whether it is public is not taken: chorus shares by invitation.
async fn update(app: &JellyfinState, call: &Call, device: &DeviceRow, id: PlaylistId) -> Result<(), Refused> {
    let (body, user, playlists) = (call.json()?, device.user.id, app.svc().playlists());
    let name = text(&body, "Name");
    match ids_in(&body)? {
        Some(ids) => {
            let new = entries(app, device, &ids).await?;
            let old: Vec<_> = playlists.playable_entries(user, id).await?.into_iter().map(|(e, _)| e).collect();
            playlists.replace_entries(user, id, name, &old, &new).await?;
        }
        None => playlists.edit_entries(user, id, name, &[], &[]).await?,
    }
    Ok(())
}

/// `…/Items/{entry}/Move/{index}`: the entry ends up at that place among those listed.
async fn move_to(
    app: &JellyfinState,
    device: &DeviceRow,
    id: PlaylistId,
    entry: &str,
    to: &str,
) -> Result<(), Refused> {
    let to: usize = to.parse().map_err(|_| Refused::Bad("the new place is not a number".to_owned()))?;
    let entry = parse_ids(std::iter::once(entry))?;
    let entry = entry_ids(app, &entry).await?.pop().ok_or(Refused::NotFound("playlist entry"))?;
    let playlists = app.svc().playlists();
    let others = playlists.playable_entries(device.user.id, id).await?.into_iter().map(|(e, _)| e);
    let before = others.filter(|e| *e != entry).nth(to).map_or(Place::End, Place::Before);
    Ok(playlists.move_entries(device.user.id, id, &[entry], before).await?)
}
