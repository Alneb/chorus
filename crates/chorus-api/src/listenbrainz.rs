//! Playlists at ListenBrainz [G-069]: putting one's own there, taking it off again, and following somebody's
//! public one here (design/SINKS-IMPORTS.md, "Playlists at ListenBrainz"). The background keeps both up to date.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use chorus_auth::seal::Sealer;
use chorus_domain::entity::Playlist;
use chorus_domain::id::PlaylistUid;
use chorus_domain::outbox::Sink;
use chorus_domain::scope::PlaylistsScope;
use chorus_services::listenbrainz::{LbError, page_of};
use chorus_services::model::PlaylistOnLb;
use chorus_wire::playlists::{FollowPlaylist, OnListenBrainz, PlaylistDto, PutOnListenBrainz};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::extract::{Json, Query};
use crate::found::Found;
use crate::playlists::playlist_dto;
use crate::service_call::{service_err, sync_err};
use crate::{ApiError, ApiState, Authed, ErrorBody};

fn lb_err(e: LbError) -> ApiError {
    match e {
        LbError::Service(e) => service_err(e),
        LbError::Match(e) => sync_err(e),
        LbError::Away(why) => ApiError::Upstream(why.to_owned()),
    }
}

pub(crate) fn on_dto(on: PlaylistOnLb) -> OnListenBrainz {
    OnListenBrainz {
        address: page_of(&on.remote),
        public: on.public,
        songs: on.songs,
        left_out: on.left_out,
        sent_at: on.sent_at,
        gone: on.gone,
        failure: on.failure,
    }
}

/// Put a playlist on ListenBrainz with the owner's account there, and keep it up to date from then on; again, to
/// change whether it is public (owner only). Songs unknown to MusicBrainz are left out.
#[utoipa::path(put, operation_id = "put_on_listenbrainz", path = "/api/playlists/{id}/listenbrainz", tag = "playlists",
    params(("id" = PlaylistUid, Path)), request_body = PutOnListenBrainz, security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = OnListenBrainz), (status = 400, body = ErrorBody, description = "none of its songs can go there, or it comes from there"),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "no ListenBrainz account of yours to do it with"),
        (status = 502, body = ErrorBody, description = "ListenBrainz refused or didn't answer")))]
pub async fn put(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Playlist>,
    Json(body): Json<PutOnListenBrainz>,
) -> Result<Json<OnListenBrainz>, ApiError> {
    let (sealer, base) = (Sealer::for_sinks(&state.key), state.ports.links.default_url(Sink::ListenBrainz));
    let lists = state.svc().listenbrainz(&sealer, &base);
    Ok(Json(on_dto(lists.put(auth.principal.user().id, id, body.public).await.map_err(lb_err)?)))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct TakeOff {
    /// Delete it at ListenBrainz too; else it stays there as it is.
    #[serde(default)]
    delete: bool,
}

/// Stop keeping a playlist at ListenBrainz (owner only). When it can't be deleted there, nothing changes.
#[utoipa::path(delete, operation_id = "take_off_listenbrainz", path = "/api/playlists/{id}/listenbrainz", tag = "playlists",
    params(("id" = PlaylistUid, Path), TakeOff), security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 204), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "no ListenBrainz account of yours to delete it with"),
        (status = 502, body = ErrorBody, description = "ListenBrainz refused or didn't answer")))]
pub async fn take_off(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Playlist>,
    Query(q): Query<TakeOff>,
) -> Result<StatusCode, ApiError> {
    let (sealer, base) = (Sealer::for_sinks(&state.key), state.ports.links.default_url(Sink::ListenBrainz));
    let lists = state.svc().listenbrainz(&sealer, &base);
    lists.take_off(auth.principal.user().id, id, q.delete).await.map_err(lb_err)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Follow a public ListenBrainz playlist: a playlist of the caller's with its songs, which nobody changes here
/// and which is read again now and then.
#[utoipa::path(post, operation_id = "follow_playlist", path = "/api/playlists/follow", tag = "playlists", request_body = FollowPlaylist,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 201, body = PlaylistDto), (status = 400, body = ErrorBody, description = "no public playlist there"),
        (status = 403, body = ErrorBody), (status = 409, body = ErrorBody, description = "you have it already"),
        (status = 502, body = ErrorBody, description = "ListenBrainz didn't answer")))]
pub async fn follow(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<FollowPlaylist>,
) -> Result<(StatusCode, Json<PlaylistDto>), ApiError> {
    let (sealer, base) = (Sealer::for_sinks(&state.key), state.ports.links.default_url(Sink::ListenBrainz));
    let lists = state.svc().listenbrainz(&sealer, &base);
    let id = lists.follow(auth.principal.user().id, &body.address).await.map_err(lb_err)?;
    Ok((StatusCode::CREATED, Json(playlist_dto(&state, &auth.principal, id).await?)))
}
