//! The library as something to play from end to end: a random mix [G-246], and whole orders as ids
//! for a queue that goes on past the rows a page has read.

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::entity::Genre;
use chorus_domain::id::{GenreUid, Id};
use chorus_domain::scope::LibraryScope;
use chorus_domain::shuffle::Seed;
use chorus_services::model::{Named, Years};
use chorus_wire::library::{MixAround, RandomTracks, Shuffled, TrackIds};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::extract::{Json, Query};
use crate::found::live;
use crate::library::{AlbumSort, ordered_tracks, store_err, track_dto};
use crate::media::Urls;
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// What a random mix draws from.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MixQuery {
    /// How many tracks; `random-tracks`: default 50, capped at 500; `shuffled`: all that fit a queue.
    pub size: Option<u32>,
    /// Only releases from this year on (undated ones are left out when a year is given).
    pub from_year: Option<i32>,
    /// Only releases up to this year.
    pub to_year: Option<i32>,
    /// Only songs of this genre (an id of `GET /api/genres`).
    pub genre: Option<GenreUid>,
    /// Repeat an earlier mix (the `seed` it answered); omitted, a fresh one is drawn.
    pub seed: Option<u64>,
}

impl MixQuery {
    /// The years and the genre it keeps to, and the seed to repeat.
    async fn drawn_from(&self, state: &ApiState) -> Result<((Years, Option<Id<Genre>>), Option<Seed>), ApiError> {
        let genre = match self.genre {
            Some(g) => Some(live(state, g).await?),
            None => None,
        };
        Ok(((Years { from: self.from_year, to: self.to_year }, genre), self.seed.map(Seed)))
    }
}

/// A random mix for the caller [G-246]: their shuffler (Settings) over the library, never a song
/// they hid from shuffle (and, weighted, never a hated one). Subsonic's `getRandomSongs` is the
/// same call.
#[utoipa::path(get, path = "/api/library/random-tracks", tag = "library", operation_id = "random_tracks", params(MixQuery),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = RandomTracks), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn random_tracks(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<MixQuery>,
) -> Result<Json<RandomTracks>, ApiError> {
    let (from, seed) = q.drawn_from(&state).await?;
    let size = q.size.unwrap_or(50).min(500) as usize;
    let user = auth.principal.user().id;
    let mix = state.svc().library().mix(user, from, size, seed).await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(RandomTracks {
        algorithm: mix.algorithm,
        seed: mix.seed,
        items: mix.tracks.iter().map(|t| track_dto(&state, &urls, t)).collect(),
    }))
}

/// What a mix goes around.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AroundQuery {
    /// The id of a song, album, artist or genre.
    #[param(value_type = String)]
    pub item: uuid::Uuid,
    /// How many tracks; default 50, capped at 500.
    pub size: Option<u32>,
    /// Repeat an earlier mix (the `seed` it answered); omitted, a fresh one is drawn.
    pub seed: Option<u64>,
}

/// A mix around a song, album, artist or genre for the caller [G-248]: its artist, the artists related to
/// them and its genre, what the caller likes likelier. A song comes first in its own mix. Never a song
/// they hid from shuffle or hate.
#[utoipa::path(get, path = "/api/library/mix-around", tag = "library", operation_id = "mix_around", params(AroundQuery),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = MixAround), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn mix_around(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<AroundQuery>,
) -> Result<Json<MixAround>, ApiError> {
    let named = state.svc().ids().named(&[q.item]).await.map_err(|e| store_err(&e))?;
    let item = match named.get(&q.item) {
        Some(Named::Playlist(_)) => {
            return Err(ApiError::BadRequest("a mix goes around a song, album, artist or genre"));
        }
        Some(item) => *item,
        None => return Err(ApiError::NotFound("item")),
    };
    let size = q.size.unwrap_or(50).min(500) as usize;
    let user = auth.principal.user().id;
    let mix =
        state.svc().recommend().mix_around(user, item, size, q.seed.map(Seed)).await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(MixAround { seed: mix.seed, items: mix.tracks.iter().map(|t| track_dto(&state, &urls, t)).collect() }))
}

/// The whole library shuffled for the caller, as ids: the mix of `random-tracks` without its limit
/// and without the songs' details, for a queue that goes on as long as the library. `size` caps it.
#[utoipa::path(get, path = "/api/library/shuffled", tag = "library", operation_id = "shuffled", params(MixQuery),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Shuffled), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn shuffled(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<MixQuery>,
) -> Result<Json<Shuffled>, ApiError> {
    let (from, seed) = q.drawn_from(&state).await?;
    let user = auth.principal.user().id;
    let (algorithm, seed, mut tracks) =
        state.svc().library().shuffled_uids(user, from, seed).await.map_err(|e| store_err(&e))?;
    tracks.truncate(q.size.map_or(usize::MAX, |n| n as usize));
    Ok(Json(Shuffled { algorithm, seed, tracks }))
}

/// Which part of which list.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct IdsQuery {
    /// As for `/api/library/tracks`; by title when left out.
    #[param(inline)]
    pub order: Option<AlbumSort>,
    #[serde(default)]
    pub offset: u32,
    /// As for `/api/library/tracks`.
    #[serde(default)]
    pub all: bool,
}

/// The songs of the library in one order, as ids, from `offset` on: for a queue that goes on past
/// the rows a page has read so far.
#[utoipa::path(get, path = "/api/library/track-ids", tag = "library", operation_id = "track_ids", params(IdsQuery),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = TrackIds), (status = 400, body = ErrorBody)))]
pub async fn track_ids(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<IdsQuery>,
) -> Result<Json<TrackIds>, ApiError> {
    let most = u32::try_from(chorus_domain::queue::MAX_ENTRIES).unwrap_or(u32::MAX);
    let (user, sort) = (auth.principal.user().id, q.order.unwrap_or(AlbumSort::Name));
    let rows = ordered_tracks(&state, user, sort, q.all, (q.offset, most)).await?;
    Ok(Json(TrackIds { tracks: rows.iter().map(|t| t.uid).collect() }))
}
