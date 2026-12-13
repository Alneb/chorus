//! What the user played, recently or most [G-116] (design/API.md).

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::scope::ScrobbleScope;
use chorus_domain::time::UnixMs;
use chorus_services::model::{HeardOrder, HeardQuery};
use chorus_wire::plays::{HeardAlbum, HeardSong};
use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};

use crate::extract::{Json, Query};
use crate::library::{Urls, album_dto, store_err, track_dto};
use crate::{ApiError, ApiState, Authed, ErrorBody};

const DAY_MS: i64 = 86_400_000;

#[derive(Debug, Clone, Copy, Default, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum HeardBy {
    /// The last one played first.
    #[default]
    Recent,
    /// The one played most first.
    Most,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct HeardParams {
    #[serde(default)]
    #[param(inline)]
    pub by: HeardBy,
    /// Only listens of the last so many days (default: all of them).
    pub days: Option<u32>,
    /// Default 50, at most 500.
    pub limit: Option<u32>,
    #[serde(default)]
    pub offset: u32,
}

impl HeardParams {
    fn query(&self) -> HeardQuery {
        HeardQuery {
            order: match self.by {
                HeardBy::Recent => HeardOrder::Recent,
                HeardBy::Most => HeardOrder::Most,
            },
            since: self.days.map_or(UnixMs(0), |d| UnixMs(crate::now_ms() - i64::from(d) * DAY_MS)),
            limit: self.limit.unwrap_or(50).clamp(1, 500),
            offset: self.offset,
        }
    }
}

/// The albums the user played, the last or the most played first.
#[utoipa::path(get, path = "/api/listens/albums", tag = "scrobbles", params(HeardParams),
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = [HeardAlbum]), (status = 403, body = ErrorBody)))]
pub async fn heard_albums(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<HeardParams>,
) -> Result<Json<Vec<HeardAlbum>>, ApiError> {
    let user = auth.principal.user().id;
    let rows = state.svc().per_user().heard_albums(user, p.query()).await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    let told =
        rows.iter().map(|h| HeardAlbum { album: album_dto(&state, &urls, &h.item), plays: h.plays, last_at: h.last });
    Ok(Json(told.collect()))
}

/// The songs the user played, the last or the most played first.
#[utoipa::path(get, path = "/api/listens/songs", tag = "scrobbles", params(HeardParams),
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = [HeardSong]), (status = 403, body = ErrorBody)))]
pub async fn heard_songs(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<HeardParams>,
) -> Result<Json<Vec<HeardSong>>, ApiError> {
    let user = auth.principal.user().id;
    let rows = state.svc().per_user().heard_songs(user, p.query()).await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    let told =
        rows.iter().map(|h| HeardSong { track: track_dto(&state, &urls, &h.item), plays: h.plays, last_at: h.last });
    Ok(Json(told.collect()))
}
