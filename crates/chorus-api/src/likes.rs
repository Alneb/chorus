//! Likes and listen deletes over the native API (docs/design/SCROBBLES.md §Likes, §Deletes).
//!
//! * `GET /api/likes`: the user's likes, newest first, library recordings and tracks heard
//!   elsewhere (with their text) alike.
//! * `PUT /api/likes/{recording}` (`{"feeling": "love" | "hate"}`) and `DELETE` (no feeling):
//!   stored, synced (`Change::Like`) and mirrored to the user's ListenBrainz and Last.fm.
//! * `DELETE /api/listens/{id}`: gone here at once; the answer says which services are asked to
//!   delete it too (ListenBrainz, if it had it) and which keep it (Last.fm has no delete API).

use std::sync::Arc;

use crate::extract::Json;
use crate::extract::{Path, Query};
use axum::extract::State;
use chorus_domain::entity::Recording;
use chorus_domain::id::{Id, ListenUid, RecordingUid};
use chorus_domain::like::{Feeling, LikeTarget};
use chorus_domain::scope::{PlaylistsScope, ScrobbleScope};
use chorus_services::model::StoredLike;
use chorus_services::scrobble::ScrobbleError;
use chorus_services::scrobble::likes::LikeResult;
use chorus_wire::likes::{LikeDto, LikeIn, LikeOut, ListenDeleted};
use chorus_wire::sinks::AccountAt;
use chorus_wire::song::SongIs;
use serde::Deserialize;
use tracing::warn;
use utoipa::IntoParams;

use crate::found::{Found, uid_map};
use crate::guests::{guest, within_reach};
use crate::media::Urls;
use crate::service_call::service_err;
use crate::song::Songs;
use crate::{ApiError, ApiState, ErrorBody, Open};

fn internal(e: &ScrobbleError) -> ApiError {
    warn!(error = %e, "likes/deletes failed");
    ApiError::Internal
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LikesQuery {
    /// At most this many (default 500, at most 10,000).
    pub limit: Option<u32>,
    /// Without the newest this many: the next page of a list longer than one answer.
    #[serde(default)]
    pub offset: u32,
    /// Without the songs: each like's `song` is `unknown`. For a reader of the feelings alone (the
    /// hearts of a page): the songs are nine tenths of the answer.
    #[serde(default)]
    pub brief: bool,
}

/// The user's likes, newest first.
#[utoipa::path(get, path = "/api/likes", tag = "likes", params(LikesQuery),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = [LikeDto]), (status = 403, body = ErrorBody)))]
pub async fn list(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<LikesQuery>,
) -> Result<Json<Vec<LikeDto>>, ApiError> {
    let limit = q.limit.unwrap_or(500).min(10_000);
    let rows = state.svc().per_user().likes_after(auth.principal.user().id, q.offset, limit).await.map_err(|e| {
        warn!(error = %e, "reading likes failed");
        ApiError::Internal
    })?;
    let recordings: Vec<_> = rows.iter().filter_map(|l| l.recording).collect();
    let uids = uid_map(&state, &recordings).await?;
    // A guest's likes are those of the songs they reached, so their songs are read all the same.
    let is_guest = guest(&auth.principal).is_some();
    let wanted = if q.brief && !is_guest { &[][..] } else { &recordings[..] };
    let songs = Songs::of(&state, &Urls::for_principal(&auth.principal), wanted.iter().copied()).await?;
    if is_guest {
        let likes = rows.into_iter().filter_map(|l| guests_like(&l, songs.is(l.recording, None, None)));
        return Ok(Json(likes.map(|l| if q.brief { l.brief() } else { l }).collect()));
    }
    Ok(Json(
        rows.into_iter()
            .map(|l| LikeDto {
                song: songs.is(l.recording, None, None),
                feeling: l.feeling,
                recording: l.recording.and_then(|r| uids.get(&r).copied()),
                artist: l.artist,
                title: l.title,
                release: l.release,
                recording_mbid: l.recording_mbid.map(|m| m.to_string()),
                updated_at: l.updated_at,
            })
            .collect(),
    ))
}

/// A guest's like, in the names of its song; `None` for a song they never reached.
fn guests_like(l: &StoredLike, song: SongIs) -> Option<LikeDto> {
    let SongIs::Sure { track } = &song else { return None };
    Some(LikeDto {
        feeling: l.feeling,
        recording: Some(track.recording),
        artist: Some(track.artist.clone()),
        title: Some(track.title.clone()),
        release: Some(track.album.clone()),
        recording_mbid: None,
        updated_at: l.updated_at,
        song,
    })
}

fn like_out(recording: RecordingUid, r: LikeResult) -> LikeOut {
    LikeOut { recording, before: r.before, feeling: r.after, changed: r.changed }
}

async fn set(
    state: &ApiState,
    auth: &Open<PlaylistsScope>,
    Found { id, uid }: Found<Recording>,
    f: Option<Feeling>,
) -> Result<LikeOut, ApiError> {
    let recording: Id<Recording> = id;
    if f.is_some() {
        within_reach(state, &auth.principal, &[recording]).await?;
    }
    match state.scrobbles.set_like(auth.principal.user().id, LikeTarget::Recording(recording), f).await {
        Ok(r) => Ok(like_out(uid, r)),
        Err(ScrobbleError::UnknownRecording(_)) => Err(ApiError::NotFound("recording")),
        Err(e) => Err(internal(&e)),
    }
}

/// Love or hate a library recording.
#[utoipa::path(put, path = "/api/likes/{recording}", tag = "likes", request_body = LikeIn,
    params(("recording" = RecordingUid, Path)),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = LikeOut), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn put(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    recording: Found<Recording>,
    Json(body): Json<LikeIn>,
) -> Result<Json<LikeOut>, ApiError> {
    set(&state, &auth, recording, Some(body.feeling)).await.map(Json)
}

/// Clear the feeling about a library recording.
#[utoipa::path(delete, path = "/api/likes/{recording}", tag = "likes",
    params(("recording" = RecordingUid, Path)),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = LikeOut), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn delete(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    recording: Found<Recording>,
) -> Result<Json<LikeOut>, ApiError> {
    set(&state, &auth, recording, None).await.map(Json)
}

/// Delete one of the user's listens.
#[utoipa::path(delete, path = "/api/listens/{id}", tag = "scrobbles",
    params(("id" = ListenUid, Path)),
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = ListenDeleted), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn delete_listen(
    auth: Open<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<ListenUid>,
) -> Result<Json<ListenDeleted>, ApiError> {
    // Someone else's listen and an unknown uuid look the same: not found.
    let chorus_services::model::Resolved::Live(listen) = state.svc().ids().resolve(id).await.map_err(service_err)?
    else {
        return Err(ApiError::NotFound("listen"));
    };
    match state.scrobbles.delete_listen(auth.principal.user().id, listen).await {
        Ok(Some(d)) => {
            let at = |v: Vec<chorus_services::model::AccountRef>| -> Vec<AccountAt> {
                v.into_iter().map(|a| AccountAt { id: a.uid, protocol: a.protocol, base_url: a.base_url }).collect()
            };
            Ok(Json(ListenDeleted { id, deleting_at: at(d.deleting_at), kept_at: at(d.kept_at) }))
        }
        Ok(None) => Err(ApiError::NotFound("listen")),
        Err(e) => Err(internal(&e)),
    }
}
