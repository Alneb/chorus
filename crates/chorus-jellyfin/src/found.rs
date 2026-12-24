//! Songs of the streaming providers [G-179] (chorus-services `discover::beyond`): they follow the library's own
//! in a search.
//!
//! A song that was only shown has no row: its id is made from its stream (`discover::guid`). [`find`] reads about
//! what an id names and gives nothing a row; [`used`] is for requests that use the song, and gives it one first.
//! From then on both of its ids name the same song.

use std::collections::HashMap;
use std::path::PathBuf;

use chorus_domain::id::{TrackId, TrackUid};
use chorus_domain::scope::Scope;
use chorus_domain::stream::StreamRef;
use chorus_services::discover::beyond::{Beyond, FoundSong, Typed};
use chorus_services::discover::cover::fetch_found;
use chorus_services::discover::guid::{guid, is_streams};
use chorus_services::model::{DeviceRow, Named, TrackRow};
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

/// A shown song as an item.
pub(crate) async fn item(app: &JellyfinState, id: Uuid, sources: bool) -> Result<Option<Value>, Refused> {
    Ok(shown(app, id).await?.map(|song| described(app, &song, sources)))
}

/// The provider's picture of a shown song.
pub(crate) async fn picture(app: &JellyfinState, raw: &str, size: Option<u32>) -> Result<Option<PathBuf>, Refused> {
    let Ok(id) = Uuid::parse_str(raw) else { return Ok(None) };
    let Some(picture) = shown(app, id).await?.and_then(|song| song.picture) else { return Ok(None) };
    Ok(fetch_found(&app.art, None, &picture, size).await.unwrap_or_else(|e| {
        debug!(error = %e, "a found song's picture can't be had");
        None
    }))
}

/// A song that follows the library's own answer.
pub(crate) enum More {
    /// It is here, but the words didn't find it.
    Here(TrackId),
    Found(Value),
}

/// What follows `mine`, the library's songs for the words, while there is room.
pub(crate) async fn beyond(app: &JellyfinState, typed: Typed<'_>, mine: &[TrackRow], sources: bool) -> Vec<More> {
    let more = app.svc().library().beyond(&app.discover, &app.search, typed, mine).await;
    let one = |b: Beyond| match b {
        Beyond::Here(row) => More::Here(row.id),
        Beyond::Found(song) => More::Found(described(app, &song, sources)),
    };
    more.into_iter().map(one).collect()
}
