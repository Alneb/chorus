//! What a list shows of its songs, by who reads it (docs/design/GUESTS.md). To a member a song is the
//! library's row; to a guest it is what the provider called it when they found it, and a song they
//! never reached isn't there.

use std::collections::HashMap;

use chorus_domain::change::Change;
use chorus_domain::entity::{Recording, Track};
use chorus_domain::id::{Id, TrackUid, UserId};
use chorus_services::discover::cover::{Picture, found_path};
use chorus_services::model::{GuestTrack, HasUid};
use chorus_wire::library::TrackDto;

use crate::library::track_dto;
use crate::media::{SignedKind, Urls};
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Principal};

/// The user, when they are a guest.
pub(crate) fn guest(p: &Principal) -> Option<UserId> {
    let user = p.user();
    user.standing.is_guest().then_some(user.id)
}

/// Whether a guest is told of their own change `c`: what they may read is, the rest (requests, alerts,
/// stars and ratings of the library) is not.
pub(crate) const fn told(c: &Change) -> bool {
    matches!(
        c,
        Change::Playlist { .. }
            | Change::Like { .. }
            | Change::Listen { .. }
            | Change::Queue { .. }
            | Change::Device { .. }
            | Change::Settings { .. }
    )
}

/// The track each of `recordings` plays as, for the caller `urls` signs for. One that plays nothing for
/// them is absent.
pub(crate) async fn tracks_for(
    state: &ApiState,
    urls: &Urls,
    recordings: &[Id<Recording>],
) -> Result<HashMap<Id<Recording>, TrackDto>, ApiError> {
    if let Some(guest) = urls.guest() {
        let rows = state.svc().per_user().guest_tracks(guest, recordings).await.map_err(service_err)?;
        return Ok(rows.into_iter().map(|(r, t)| (r, guest_track(state, urls, t))).collect());
    }
    let rows = state.svc().playlists().playable_tracks(recordings).await.map_err(service_err)?;
    Ok(rows.into_iter().map(|(r, t)| (r, track_dto(state, urls, &t))).collect())
}

/// The track a path names, as a guest sees it: the ids they asked for, the stream that plays. `None`
/// for a member, who reads the library's row.
pub(crate) async fn guests_track(
    state: &ApiState,
    caller: &Principal,
    id: Id<Track>,
    uid: TrackUid,
) -> Result<Option<TrackDto>, ApiError> {
    if guest(caller).is_none() {
        return Ok(None);
    }
    let row = state.svc().library().track(id).await.map_err(service_err)?.ok_or(ApiError::NotFound("track"))?;
    let mut tracks = tracks_for(state, &Urls::for_principal(caller), &[row.recording]).await?;
    let track = tracks.remove(&row.recording).ok_or(ApiError::NotFound("track"))?;
    Ok(Some(TrackDto { id: uid, ..track }))
}

/// Refuse a guest a song they never reached, as one that doesn't exist.
pub(crate) async fn within_reach(
    state: &ApiState,
    caller: &Principal,
    recordings: &[Id<Recording>],
) -> Result<(), ApiError> {
    let Some(guest) = guest(caller) else { return Ok(()) };
    let reached = state.svc().per_user().guest_tracks(guest, recordings).await.map_err(service_err)?;
    if recordings.iter().all(|r| reached.contains_key(r)) { Ok(()) } else { Err(ApiError::NotFound("recording")) }
}

/// Whether `caller` may be told that an id they gave leads to `id` now, since a merge: a guest only of a
/// song they reached.
pub(crate) async fn may_follow<T: HasUid>(state: &ApiState, caller: &Principal, id: Id<T>) -> Result<bool, ApiError> {
    if guest(caller).is_none() {
        return Ok(true);
    }
    let song = if T::TABLE == Recording::TABLE {
        Some(Id::from_raw(id.raw()))
    } else if T::TABLE == Track::TABLE {
        state.svc().library().track(Id::from_raw(id.raw())).await.map_err(service_err)?.map(|t| t.recording)
    } else {
        None
    };
    let Some(song) = song else { return Ok(false) };
    match within_reach(state, caller, &[song]).await {
        Ok(()) => Ok(true),
        Err(ApiError::NotFound(_)) => Ok(false),
        Err(e) => Err(e),
    }
}

fn guest_track(state: &ApiState, urls: &Urls, at: GuestTrack) -> TrackDto {
    let GuestTrack { track, recording, song } = at;
    let cover = song.picture.and_then(|p| found_path(&state.key, &Picture::provider(song.provider, p)));
    TrackDto {
        id: track,
        recording,
        album: song.album.unwrap_or_else(|| song.title.clone()),
        title: song.title,
        artist: song.artist,
        artist_id: None,
        // Not the album it stands on here: two songs of one album of the library would say so.
        album_id: track.cast(),
        disc: None,
        number: None,
        year: song.year,
        duration_ms: song.duration_ms,
        codec: song.provider.usual_codec(),
        codec_known: false,
        bitrate_kbps: None,
        streamed: Some(song.provider),
        also_streams: None,
        loudness: None,
        cover_url: cover,
        stream_url: urls.signed(state, SignedKind::Stream, track),
    }
}
