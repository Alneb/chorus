//! What the user played, recently or most [G-116], and what it adds up to [G-086] (design/API.md).

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::entity::{Artist, Recording};
use chorus_domain::id::{ArtistUid, RecordingUid, UserId};
use chorus_domain::scope::ScrobbleScope;
use chorus_domain::time::UnixMs;
use chorus_services::model::{
    AlbumRow, ArtistRow, Heard, HeardFamily, HeardOrder, HeardQuery, ListenStats as Summed, PlayedOf, RecapQuery,
    StatsQuery, StatsStep as Step, TrackRow,
};
use chorus_wire::plays::{
    HeardAlbum, HeardArtist, HeardSong, ListenRecap, ListenStats, ListenStreak, PlayedOut, SongPlays, StatsPoint,
    StatsStep,
};
use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};

use crate::extract::{Json, Query};
use crate::guests;
use crate::library::{album_dto, artist_dto, store_err, track_dto};
use crate::media::Urls;
use crate::{ApiError, ApiState, Authed, ErrorBody, Open, found, found::Found};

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
    /// Songs only: those that credit this artist. Not with `owned`, nor for skips.
    pub artist: Option<ArtistUid>,
    /// Artists only: bands that share a member, and their members, count as one (default: each on their own).
    #[serde(default)]
    pub families: bool,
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
            until: UnixMs(i64::MAX),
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
    Ok(Json(rows.iter().map(|h| heard_album(&state, &urls, h)).collect()))
}

fn heard_album(state: &ApiState, urls: &Urls, h: &Heard<AlbumRow>) -> HeardAlbum {
    HeardAlbum { album: album_dto(state, urls, &h.item), plays: h.plays, last_at: h.last }
}

fn heard_song(state: &ApiState, urls: &Urls, h: &Heard<TrackRow>) -> HeardSong {
    HeardSong { track: track_dto(state, urls, &h.item), plays: h.plays, last_at: h.last }
}

fn heard_artist(state: &ApiState, urls: &Urls, h: &Heard<ArtistRow>) -> HeardArtist {
    HeardArtist { artist: artist_dto(state, urls, &h.item), plays: h.plays, last_at: h.last, with: Vec::new() }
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
    let rows = match p.artist {
        Some(_) if p.owned.is_some() || matches!(p.by, HeardBy::Skipped) => {
            return Err(ApiError::Invalid("one artist's songs are counted by their plays alone".to_owned()));
        }
        Some(artist) => {
            let artist = found::live(&state, artist).await?;
            state.svc().per_user().heard_songs_of(user, artist, p.query()).await
        }
        None => state.svc().per_user().heard_songs(user, p.query()).await,
    }
    .map_err(|e| store_err(&e))?;
    if urls.guest().is_some() {
        let songs: Vec<_> = rows.iter().map(|h| h.item.recording).collect();
        let mut known = guests::tracks_for(&state, &urls, &songs).await?;
        let told = rows.iter().filter_map(|h| {
            let track = known.remove(&h.item.recording)?;
            Some(HeardSong { track, plays: h.plays, last_at: h.last })
        });
        return Ok(Json(told.collect()));
    }
    Ok(Json(rows.iter().map(|h| heard_song(&state, &urls, h)).collect()))
}

fn heard_family(state: &ApiState, urls: &Urls, f: HeardFamily) -> HeardArtist {
    HeardArtist { with: f.with, ..heard_artist(state, urls, &f.heard) }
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
    let urls = Urls::for_principal(&auth.principal);
    if p.families {
        let rows = state.svc().per_user().heard_families(user, p.query()).await.map_err(|e| store_err(&e))?;
        return Ok(Json(rows.into_iter().map(|f| heard_family(&state, &urls, f)).collect()));
    }
    let rows = state.svc().per_user().heard_artists(user, p.query()).await.map_err(|e| store_err(&e))?;
    Ok(Json(rows.iter().map(|h| heard_artist(&state, &urls, h)).collect()))
}

/// How often, when last and how much of late the user played each song: for sorting and shuffling in an app.
#[utoipa::path(get, path = "/api/listens/counts", tag = "scrobbles", operation_id = "play_counts",
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = [SongPlays]), (status = 403, body = ErrorBody)))]
pub async fn play_counts(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<SongPlays>>, ApiError> {
    let rows = state.svc().per_user().plays_by_song(auth.principal.user().id).await.map_err(|e| store_err(&e))?;
    let told = rows.into_iter().map(|h| SongPlays {
        recording: h.song,
        plays: h.plays,
        last_at: Some(h.last),
        lately: h.fond,
        skips: h.skips,
    });
    Ok(Json(told.collect()))
}

/// How often the user played this song, first and last.
#[utoipa::path(get, path = "/api/listens/songs/{id}", tag = "scrobbles", operation_id = "song_played",
    params(("id" = RecordingUid, Path)), security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = PlayedOut), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn song_played(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Recording>,
) -> Result<Json<PlayedOut>, ApiError> {
    played(&state, auth.principal.user().id, PlayedOf::Song(id)).await
}

/// How often the user played any song that credits this artist, first and last.
#[utoipa::path(get, path = "/api/listens/artists/{id}", tag = "scrobbles", operation_id = "artist_played",
    params(("id" = ArtistUid, Path)), security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = PlayedOut), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn artist_played(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Artist>,
) -> Result<Json<PlayedOut>, ApiError> {
    played(&state, auth.principal.user().id, PlayedOf::Artist(id)).await
}

async fn played(state: &ApiState, user: UserId, of: PlayedOf) -> Result<Json<PlayedOut>, ApiError> {
    let p = state.svc().per_user().played(user, of).await.map_err(|e| store_err(&e))?;
    Ok(Json(PlayedOut { plays: p.map_or(0, |p| p.plays), first_at: p.map(|p| p.first), last_at: p.map(|p| p.last) }))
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
    Ok(Json(stats_dto(s)))
}

fn stats_dto(s: Summed) -> ListenStats {
    ListenStats {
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
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RecapParams {
    #[param(minimum = 1970, maximum = 9999)]
    pub year: u16,
    /// Only this month of it (1 to 12).
    #[param(minimum = 1, maximum = 12)]
    pub month: Option<u8>,
    /// How far the caller's clock is ahead of UTC (default 0).
    #[serde(default)]
    #[param(minimum = -840, maximum = 840)]
    pub utc_offset_minutes: i32,
    /// Count the bands with the same members together among the most played artists, as `/api/listens/artists` does.
    #[serde(default)]
    pub families: bool,
}

/// How many of the most played songs, albums and artists a recap names.
const MOST: u32 = 5;

/// A year or a month of the user's listening told back: what it adds up to, what they played most,
/// the artists they met, the busiest day and the longest run of days with music.
#[utoipa::path(get, path = "/api/listens/recap", tag = "scrobbles", params(RecapParams),
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = ListenRecap), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn listen_recap(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<RecapParams>,
) -> Result<Json<ListenRecap>, ApiError> {
    if !(1970..=9999).contains(&p.year) || p.month.is_some_and(|m| !(1..=12).contains(&m)) {
        return Err(ApiError::Invalid("a year from 1970 on, and a month from 1 to 12".to_owned()));
    }
    let q = RecapQuery {
        year: p.year,
        month: p.month,
        utc_offset_minutes: p.utc_offset_minutes.clamp(-840, 840),
        most: MOST,
        families: p.families,
    };
    let r = state.svc().per_user().recap(auth.principal.user().id, q).await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(ListenRecap {
        stats: stats_dto(r.stats),
        before: r.before,
        songs: r.songs.iter().map(|h| heard_song(&state, &urls, h)).collect(),
        albums: r.albums.iter().map(|h| heard_album(&state, &urls, h)).collect(),
        artists: r.artists.into_iter().map(|f| heard_family(&state, &urls, f)).collect(),
        met: r.met.iter().map(|h| heard_artist(&state, &urls, h)).collect(),
        met_in_all: r.met_in_all,
        busiest: r.busiest.map(|d| StatsPoint { start: d.start, listens: d.listens }),
        streak: r.streak.map(|s| ListenStreak { days: s.days, start: s.start }),
        first_year: r.first_year,
    }))
}
