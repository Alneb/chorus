//! What the user played, recently or most [G-116], and what it adds up to [G-086] (design/API.md).

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::scope::ScrobbleScope;
use chorus_domain::time::UnixMs;
use chorus_services::model::{HeardOrder, HeardQuery, StatsQuery, StatsStep as Step};
use chorus_wire::plays::{HeardAlbum, HeardArtist, HeardSong, ListenStats, SongPlays, StatsPoint, StatsStep};
use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};

use crate::extract::{Json, Query};
use crate::guests;
use crate::library::{album_dto, artist_dto, store_err, track_dto};
use crate::media::Urls;
use crate::{ApiError, ApiState, Authed, ErrorBody, Open};

const DAY_MS: i64 = 86_400_000;

#[derive(Debug, Clone, Copy, Default, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum HeardBy {
    /// The last one played first.
    #[default]
    Recent,
    /// The one played most first.
    Most,
    /// Songs and albums begun and skipped before they counted, the most often first: `plays` is how
    /// often, `last_at` when last.
    Skipped,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct HeardParams {
    #[serde(default)]
    #[param(inline)]
    pub by: HeardBy,
    /// Only listens of the last so many days (default: all of them).
    pub days: Option<u32>,
    /// `false`: only songs the library has no file of, what one plays and doesn't own; `true`: only
    /// those it has. For songs and albums; a guest is told nothing about it.
    pub owned: Option<bool>,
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
                HeardBy::Skipped => HeardOrder::Skipped,
            },
            since: self.days.map_or(UnixMs(0), |d| UnixMs(crate::now_ms() - i64::from(d) * DAY_MS)),
            owned: self.owned,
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
    auth: Open<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<HeardParams>,
) -> Result<Json<Vec<HeardSong>>, ApiError> {
    let user = auth.principal.user().id;
    let urls = Urls::for_principal(&auth.principal);
    if urls.guest().is_some() && p.owned.is_some() {
        return Err(ApiError::Invalid("what the library has is not for guests".to_owned()));
    }
    let rows = state.svc().per_user().heard_songs(user, p.query()).await.map_err(|e| store_err(&e))?;
    if urls.guest().is_some() {
        let songs: Vec<_> = rows.iter().map(|h| h.item.recording).collect();
        let mut known = guests::tracks_for(&state, &urls, &songs).await?;
        let told = rows.iter().filter_map(|h| {
            let track = known.remove(&h.item.recording)?;
            Some(HeardSong { track, plays: h.plays, last_at: h.last })
        });
        return Ok(Json(told.collect()));
    }
    let told =
        rows.iter().map(|h| HeardSong { track: track_dto(&state, &urls, &h.item), plays: h.plays, last_at: h.last });
    Ok(Json(told.collect()))
}

/// The artists the user played, the last or the most played first.
#[utoipa::path(get, path = "/api/listens/artists", tag = "scrobbles", params(HeardParams),
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = [HeardArtist]), (status = 403, body = ErrorBody)))]
pub async fn heard_artists(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<HeardParams>,
) -> Result<Json<Vec<HeardArtist>>, ApiError> {
    if matches!(p.by, HeardBy::Skipped) {
        return Err(ApiError::Invalid("skips are counted per song and album".to_owned()));
    }
    let user = auth.principal.user().id;
    let rows = state.svc().per_user().heard_artists(user, p.query()).await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    let heard = rows.iter().map(|h| HeardArtist {
        artist: artist_dto(&state, &urls, &h.item),
        plays: h.plays,
        last_at: h.last,
    });
    Ok(Json(heard.collect()))
}

/// How often the user played each song they played: for sorting a list an app has already.
#[utoipa::path(get, path = "/api/listens/counts", tag = "scrobbles", operation_id = "play_counts",
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = [SongPlays]), (status = 403, body = ErrorBody)))]
pub async fn play_counts(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<SongPlays>>, ApiError> {
    let rows = state.svc().per_user().plays_by_song(auth.principal.user().id).await.map_err(|e| store_err(&e))?;
    Ok(Json(rows.into_iter().map(|(recording, plays)| SongPlays { recording, plays }).collect()))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct StatsParams {
    /// The last so many days, today included (default: since the first listen).
    #[param(minimum = 1)]
    pub days: Option<u32>,
    /// How far the caller's clock is ahead of UTC: their days and hours are counted (default 0).
    #[serde(default)]
    #[param(minimum = -840, maximum = 840)]
    pub utc_offset_minutes: i32,
}

/// What the user's listens add up to: totals, how many on each day or in each month, and at
/// which hours.
#[utoipa::path(get, path = "/api/listens/stats", tag = "scrobbles", params(StatsParams),
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = ListenStats), (status = 403, body = ErrorBody)))]
pub async fn listen_stats(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<StatsParams>,
) -> Result<Json<ListenStats>, ApiError> {
    let now = crate::now_ms();
    let q = StatsQuery {
        since: p.days.map(|d| UnixMs(now - i64::from(d.max(1) - 1) * DAY_MS)),
        until: UnixMs(now),
        utc_offset_minutes: p.utc_offset_minutes.clamp(-840, 840),
    };
    let s = state.svc().per_user().listen_stats(auth.principal.user().id, q).await.map_err(|e| store_err(&e))?;
    Ok(Json(ListenStats {
        listens: s.listens,
        songs: s.songs,
        artists: s.artists,
        heard_ms: s.heard_ms,
        step: match s.step {
            Step::Day => StatsStep::Day,
            Step::Month => StatsStep::Month,
        },
        over_time: s.over_time.into_iter().map(|p| StatsPoint { start: p.start, listens: p.listens }).collect(),
        by_hour: s.by_hour.to_vec(),
        skipped: s.skipped,
    }))
}
