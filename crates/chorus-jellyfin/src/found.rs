//! Songs, albums and artists of the streaming providers [G-179] (chorus-services `discover::beyond`): they follow the
//! library's own in a search.
//!
//! A song that was only shown has no row: its id is made from its stream (`discover::guid`). [`find`] reads about
//! what an id names and gives nothing a row; [`used`] is for requests that use the song, and gives it one first.
//! From then on both of its ids name the same song. An album or artist never gets one: [`inside`] lists what is in it.

use std::collections::HashMap;
use std::path::PathBuf;

use chorus_domain::id::{TrackId, TrackUid};
use chorus_domain::scope::Scope;
use chorus_domain::stream::{RemoteRef, StreamRef};
use chorus_services::discover::beyond::{Follows, FoundAlbum, FoundArtist, FoundSong, Heard};
use chorus_services::discover::cover;
use chorus_services::discover::guid::{guid, is_streams, page_guid};
use chorus_services::model::{AlbumRow, ArtistRow, DeviceRow, Named, TrackRow};
use chorus_services::scrobble::now;
use serde_json::Value;
use tracing::debug;
use uuid::Uuid;

use crate::request::Refused;
use crate::{JellyfinState, dto};

/// What to do about a used song that no search showed lately.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Forgotten {
    /// Ask its provider for it.
    Ask,
    /// Leave it out: a queue is told every few seconds, and may be long.
    LeaveOut,
}

/// The streams these ids name.
async fn streams_of(app: &JellyfinState, ids: &[Uuid]) -> Result<HashMap<Uuid, StreamRef>, Refused> {
    Ok(app.svc().library().streams_of_guids(&app.discover, app.door.key(), ids).await?)
}

/// What each of these ids names in the library today; unknown ones are left out.
pub(crate) async fn find_all(app: &JellyfinState, ids: &[Uuid]) -> Result<HashMap<Uuid, Named>, Refused> {
    let mut found = app.svc().ids().named(ids).await?;
    for (id, stream) in streams_of(app, ids).await? {
        if let Some(track) = app.svc().library().track_of_stream(&stream).await? {
            found.insert(id, Named::Track(track));
        }
    }
    Ok(found)
}

/// What an id in a path names in the library today.
pub(crate) async fn find(app: &JellyfinState, raw: &str) -> Result<Option<Named>, Refused> {
    let Ok(id) = Uuid::parse_str(raw) else { return Ok(None) };
    Ok(find_all(app, &[id]).await?.remove(&id))
}

/// [`find_all`] for songs that are used: a found one gets its row.
pub(crate) async fn used_all(
    app: &JellyfinState,
    device: &DeviceRow,
    ids: &[Uuid],
    forgotten: Forgotten,
) -> Result<HashMap<Uuid, Named>, Refused> {
    let mut found = find_all(app, ids).await?;
    if !device.allows(Scope::Stream) {
        return Ok(found);
    }
    let new: Vec<Uuid> = ids.iter().filter(|id| !found.contains_key(*id)).copied().collect();
    for (id, stream) in streams_of(app, &new).await? {
        if forgotten == Forgotten::LeaveOut && app.discover.shown(&stream).is_none() {
            continue;
        }
        let library = app.svc().library();
        let track = library.place_shown(&app.discover, app.door.key(), &app.art, &stream, now()).await?;
        found.insert(id, Named::Track(track));
    }
    Ok(found)
}

/// [`find`] for an item that is used.
pub(crate) async fn used(app: &JellyfinState, device: &DeviceRow, raw: &str) -> Result<Named, Refused> {
    let id = Uuid::parse_str(raw).map_err(|_| Refused::NotFound("item"))?;
    used_all(app, device, &[id], Forgotten::Ask).await?.remove(&id).ok_or(Refused::NotFound("item"))
}

const fn track(item: &Named) -> Option<TrackId> {
    if let Named::Track(t) = item { Some(*t) } else { None }
}

/// The songs of a queue by the ids the app has for them, where those are streams'.
pub(crate) async fn queued(
    app: &JellyfinState,
    device: &DeviceRow,
    ids: &[Uuid],
) -> Result<HashMap<Uuid, TrackUid>, Refused> {
    let ids: Vec<Uuid> = ids.iter().copied().filter(|id| is_streams(*id)).collect();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let found = used_all(app, device, &ids, Forgotten::LeaveOut).await?;
    let tracks: Vec<TrackId> = found.values().filter_map(track).collect();
    let uids = app.svc().ids().uids_of(&tracks).await?;
    Ok(found.iter().filter_map(|(id, item)| Some((*id, *uids.get(&track(item)?)?))).collect())
}

/// An answer under the id the app asked with. An app that restores its queue looks for the ids it kept, and would
/// drop a song that got its row meanwhile.
pub(crate) fn as_asked(mut answer: Value, raw: &str) -> Value {
    if let Some(id) = Uuid::parse_str(raw).ok().filter(|id| is_streams(*id)) {
        for at in ["/Id", "/UserData/Key", "/UserData/ItemId", "/MediaSources/0/Id"] {
            if let Some(own) = answer.pointer_mut(at) {
                *own = Value::String(crate::request::guid(id));
            }
        }
    }
    answer
}

/// The song an id names, as a search showed it lately.
async fn shown(app: &JellyfinState, id: Uuid) -> Result<Option<FoundSong>, Refused> {
    Ok(streams_of(app, &[id]).await?.remove(&id).and_then(|stream| app.discover.shown(&stream)))
}

fn described(app: &JellyfinState, song: &FoundSong, sources: bool) -> Value {
    dto::found(&app.server_id, guid(app.door.key(), &song.stream), song, sources)
}

/// A shown song, album or artist as an item.
pub(crate) async fn item(app: &JellyfinState, id: Uuid, sources: bool) -> Result<Option<Value>, Refused> {
    if let Some(song) = shown(app, id).await? {
        return Ok(Some(described(app, &song, sources)));
    }
    Ok(match page(app, id) {
        Some(RemoteRef::Album(at)) => app.discover.shown_album(&at).map(|a| album(app, &a)),
        Some(RemoteRef::Artist(at)) => app.discover.shown_artist(&at).map(|a| artist(app, &a)),
        _ => None,
    })
}

/// The album or artist an id names, if it was shown lately.
fn page(app: &JellyfinState, id: Uuid) -> Option<RemoteRef> {
    is_streams(id).then(|| app.discover.page_of_guid(app.door.key(), id))?
}

fn album(app: &JellyfinState, a: &FoundAlbum) -> Value {
    dto::found_album(&app.server_id, page_guid(app.door.key(), &RemoteRef::Album(a.at.clone())), a)
}

fn artist(app: &JellyfinState, a: &FoundArtist) -> Value {
    dto::found_artist(&app.server_id, page_guid(app.door.key(), &RemoteRef::Artist(a.at.clone())), a)
}

/// What an app wants of an artist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Of {
    Albums,
    Songs,
}

/// What is in a provider's album or artist; `None` when the id names none.
pub(crate) async fn inside(
    app: &JellyfinState,
    device: &DeviceRow,
    id: Uuid,
    of: Of,
    sources: bool,
) -> Result<Option<Vec<Value>>, Refused> {
    let Some(page) = page(app, id).filter(|_| device.allows(Scope::Stream)) else { return Ok(None) };
    let songs = |all: &[FoundSong]| all.iter().map(|song| described(app, song, sources)).collect();
    Ok(match page {
        RemoteRef::Album(at) => Some(songs(&app.discover.open_album(&at).await?.songs)),
        RemoteRef::Artist(at) => {
            let open = app.discover.open_artist(&at).await?;
            Some(match of {
                Of::Albums => open.albums.iter().map(|a| album(app, a)).collect(),
                Of::Songs => songs(&open.songs),
            })
        }
        RemoteRef::Track { .. } => None,
    })
}

/// The provider's picture of a shown song, album or artist.
pub(crate) async fn picture(app: &JellyfinState, raw: &str, size: Option<u32>) -> Result<Option<PathBuf>, Refused> {
    let Ok(id) = Uuid::parse_str(raw) else { return Ok(None) };
    let picture = match page(app, id) {
        Some(RemoteRef::Album(at)) => app.discover.shown_album(&at).and_then(|a| a.picture),
        Some(RemoteRef::Artist(at)) => app.discover.shown_artist(&at).and_then(|a| a.picture),
        _ => shown(app, id).await?.and_then(|song| song.picture),
    };
    let Some(picture) = picture else { return Ok(None) };
    Ok(cover::fetch_found(&app.art, None, &picture, size).await.unwrap_or_else(|e| {
        debug!(error = %e, "a found picture can't be had");
        None
    }))
}

/// What follows the library's own answer.
pub(crate) enum More {
    /// It is here, but the words didn't find it: its row.
    Here(i64),
    Found(Value),
}

/// The songs that follow `mine`, the library's for the words, while there is room.
pub(crate) async fn songs(app: &JellyfinState, heard: &Heard, mine: &[TrackRow], sources: bool) -> Vec<More> {
    let more = app.svc().library().beyond(&app.discover, &app.search, heard, mine).await;
    more.into_iter()
        .map(|b| match b {
            Follows::Here(row) => More::Here(row.id.raw()),
            Follows::Found(song) => More::Found(described(app, &song, sources)),
        })
        .collect()
}

/// As [`songs`], albums.
pub(crate) async fn albums(app: &JellyfinState, heard: &Heard, mine: &[AlbumRow]) -> Vec<More> {
    let more = app.svc().library().albums_beyond(&app.discover, &app.search, heard, mine).await;
    more.into_iter()
        .map(|b| match b {
            Follows::Here(row) => More::Here(row.id.raw()),
            Follows::Found(a) => More::Found(album(app, &a)),
        })
        .collect()
}

/// As [`songs`], artists.
pub(crate) async fn artists(app: &JellyfinState, heard: &Heard, mine: &[ArtistRow]) -> Vec<More> {
    let more = app.svc().library().artists_beyond(&app.discover, &app.search, heard, mine).await;
    more.into_iter()
        .map(|b| match b {
            Follows::Here(row) => More::Here(row.id.raw()),
            Follows::Found(a) => More::Found(artist(app, &a)),
        })
        .collect()
}
