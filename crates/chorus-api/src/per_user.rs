//! A user's own marks over the native API (design/API-PER-USER.md): album and artist stars,
//! ratings and shuffle/radio exclusions. Song likes are [`crate::likes`].
//!
//! * Every row is the caller's own: no route takes a user, and another user's marks are never
//!   read or changed (each store call is keyed by the principal's user).
//! * A mark is named by `{kind}/{id}` in the path, `id` being a public uuid of that kind. A
//!   merged-away uuid answers 308 to the survivor, as [`Found`](crate::found::Found) does. A
//!   release stands for its release group (an album's marks are on the group, so every edition
//!   shows them); answers name the group.
//! * `PUT` sets, `DELETE` clears; both answer what the mark is now and whether it changed, so a
//!   retried request is harmless.

use std::collections::HashMap;
use std::sync::Arc;

use crate::extract::Json;
use axum::extract::State;
use crate::extract::{Path, Query};
use axum::http::Uri;
use chorus_domain::entity::{Artist, Recording, Release, ReleaseGroup};
use chorus_domain::id::{ArtistId, ReleaseGroupId, UserId};
use chorus_domain::rating::{ExclusionScope, StarKind, Stars, Target, TargetKind};
use chorus_domain::scope::PlaylistsScope;
use chorus_wire::per_user::{
    ExclusionDto, ExclusionOut, RatingDto, RatingIn, RatingOut, StarDto, StarOut, TargetRef,
};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::found::{follow, uid_map};
use crate::store_call::{store_err, write};
use crate::{ApiError, ApiState, Authed, ErrorBody};

fn me(auth: &Authed<PlaylistsScope>) -> UserId {
    auth.principal.user().id
}

/// What can carry a star (songs are liked instead).
#[derive(Debug, Clone, Copy)]
enum StarTarget {
    Group(ReleaseGroupId),
    Artist(ArtistId),
}

impl StarTarget {
    const fn target(self) -> Target {
        match self {
            Self::Group(g) => Target::ReleaseGroup(g),
            Self::Artist(a) => Target::Artist(a),
        }
    }
}

/// The group a release (or a group uuid) names; the 308 for a merged-away one.
async fn group_of(state: &ApiState, uri: &Uri, kind: StarKind, id: &str) -> Result<StarTarget, ApiError> {
    Ok(match kind {
        StarKind::ReleaseGroup => StarTarget::Group(follow::<ReleaseGroup>(state, uri, id).await?),
        StarKind::Release => {
            let release = follow::<Release>(state, uri, id).await?;
            match state.store.release_target(release).await.map_err(store_err)? {
                Some(Target::ReleaseGroup(g)) => StarTarget::Group(g),
                _ => return Err(ApiError::NotFound("release")),
            }
        }
        StarKind::Artist => StarTarget::Artist(follow::<Artist>(state, uri, id).await?),
    })
}

/// The target a `{kind}/{id}` path names.
async fn target_of(state: &ApiState, uri: &Uri, kind: TargetKind, id: &str) -> Result<Target, ApiError> {
    let star = |k| async move { group_of(state, uri, k, id).await.map(StarTarget::target) };
    match kind {
        TargetKind::Recording => Ok(Target::Recording(follow::<Recording>(state, uri, id).await?)),
        TargetKind::ReleaseGroup => star(StarKind::ReleaseGroup).await,
        TargetKind::Release => star(StarKind::Release).await,
        TargetKind::Artist => star(StarKind::Artist).await,
    }
}

/// The public names of these targets (one query per kind). A target whose row is gone
/// meanwhile is absent.
async fn refs(state: &ApiState, targets: &[Target]) -> Result<HashMap<Target, TargetRef>, ApiError> {
    let (mut recs, mut groups, mut artists) = (Vec::new(), Vec::new(), Vec::new());
    for t in targets {
        match *t {
            Target::Recording(r) => recs.push(r),
            Target::ReleaseGroup(g) => groups.push(g),
            Target::Artist(a) => artists.push(a),
        }
    }
    let (recs, groups, artists) =
        (uid_map(state, &recs).await?, uid_map(state, &groups).await?, uid_map(state, &artists).await?);
    Ok(targets
        .iter()
        .filter_map(|&t| {
            let r = match t {
                Target::Recording(r) => TargetRef::Recording(*recs.get(&r)?),
                Target::ReleaseGroup(g) => TargetRef::ReleaseGroup(*groups.get(&g)?),
                Target::Artist(a) => TargetRef::Artist(*artists.get(&a)?),
            };
            Some((t, r))
        })
        .collect())
}

async fn one_ref(state: &ApiState, target: Target) -> Result<TargetRef, ApiError> {
    refs(state, &[target]).await?.remove(&target).ok_or(ApiError::NotFound("target"))
}

/// The caller's starred albums (release groups) and artists, newest first.
#[utoipa::path(get, path = "/api/stars", tag = "personal",
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = [StarDto]), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn stars(auth: Authed<PlaylistsScope>, State(state): State<Arc<ApiState>>) -> Result<Json<Vec<StarDto>>, ApiError> {
    let rows = state.store.stars(me(&auth)).await.map_err(store_err)?;
    let targets: Vec<Target> = rows.iter().map(|(t, _)| *t).collect();
    let names = refs(&state, &targets).await?;
    Ok(Json(
        rows.into_iter()
            .filter_map(|(t, at)| Some(StarDto { target: *names.get(&t)?, starred_at: at }))
            .collect(),
    ))
}

async fn set_star(
    state: &ApiState,
    user: UserId,
    uri: &Uri,
    (kind, id): (StarKind, String),
    on: bool,
) -> Result<StarOut, ApiError> {
    let target = group_of(state, uri, kind, &id).await?;
    let changed = write(state, async |tx| match target {
        StarTarget::Group(g) => tx.star_release_group(user, g, on).await,
        StarTarget::Artist(a) => tx.star_artist(user, a, on).await,
    })
    .await?;
    Ok(StarOut { target: one_ref(state, target.target()).await?, starred: on, changed })
}

/// Star an album (a release group, or any release of it) or an artist.
#[utoipa::path(put, path = "/api/stars/{kind}/{id}", tag = "personal",
    params(("kind" = StarKind, Path), ("id" = String, Path, description = "the uuid of a release group, release or artist")),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = StarOut), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"),
        (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn star(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    uri: Uri,
    Path(path): Path<(StarKind, String)>,
) -> Result<Json<StarOut>, ApiError> {
    set_star(&state, me(&auth), &uri, path, true).await.map(Json)
}

/// Take a star away.
#[utoipa::path(delete, path = "/api/stars/{kind}/{id}", tag = "personal",
    params(("kind" = StarKind, Path), ("id" = String, Path, description = "the uuid of a release group, release or artist")),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = StarOut), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"),
        (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn unstar(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    uri: Uri,
    Path(path): Path<(StarKind, String)>,
) -> Result<Json<StarOut>, ApiError> {
    set_star(&state, me(&auth), &uri, path, false).await.map(Json)
}

/// The caller's ratings, oldest first.
#[utoipa::path(get, path = "/api/ratings", tag = "personal",
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = [RatingDto]), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn ratings(auth: Authed<PlaylistsScope>, State(state): State<Arc<ApiState>>) -> Result<Json<Vec<RatingDto>>, ApiError> {
    let rows = state.store.ratings(me(&auth)).await.map_err(store_err)?;
    let targets: Vec<Target> = rows.iter().map(|(t, _)| *t).collect();
    let names = refs(&state, &targets).await?;
    Ok(Json(rows.into_iter().filter_map(|(t, stars)| Some(RatingDto { target: *names.get(&t)?, stars })).collect()))
}

async fn set_rating(
    state: &ApiState,
    user: UserId,
    uri: &Uri,
    (kind, id): (TargetKind, String),
    stars: Option<Stars>,
) -> Result<RatingOut, ApiError> {
    let target = target_of(state, uri, kind, &id).await?;
    let changed = write(state, async |tx| tx.set_rating(user, target, stars).await).await?;
    Ok(RatingOut { target: one_ref(state, target).await?, stars, changed })
}

/// Rate a recording, an album (a release group, or any release of it) or an artist, 1 to 5.
#[utoipa::path(put, path = "/api/ratings/{kind}/{id}", tag = "personal", request_body = RatingIn,
    params(("kind" = TargetKind, Path), ("id" = String, Path, description = "the uuid of a recording, release group, release or artist")),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = RatingOut), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"),
        (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn rate(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    uri: Uri,
    Path(path): Path<(TargetKind, String)>,
    Json(body): Json<RatingIn>,
) -> Result<Json<RatingOut>, ApiError> {
    set_rating(&state, me(&auth), &uri, path, Some(body.stars)).await.map(Json)
}

/// Clear a rating.
#[utoipa::path(delete, path = "/api/ratings/{kind}/{id}", tag = "personal",
    params(("kind" = TargetKind, Path), ("id" = String, Path, description = "the uuid of a recording, release group, release or artist")),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = RatingOut), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"),
        (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn unrate(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    uri: Uri,
    Path(path): Path<(TargetKind, String)>,
) -> Result<Json<RatingOut>, ApiError> {
    set_rating(&state, me(&auth), &uri, path, None).await.map(Json)
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ScopeQuery {
    /// Which exclusion list (default `shuffle_radio`, today's only one; listing without it
    /// lists every scope).
    pub scope: Option<ExclusionScope>,
}

/// What the caller keeps out of shuffle and radio.
#[utoipa::path(get, path = "/api/exclusions", tag = "personal", params(ScopeQuery),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = [ExclusionDto]), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn exclusions(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<ScopeQuery>,
) -> Result<Json<Vec<ExclusionDto>>, ApiError> {
    let scopes = q.scope.map_or_else(|| ExclusionScope::ALL.to_vec(), |s| vec![s]);
    let mut rows = Vec::new();
    for scope in scopes {
        let targets = state.store.exclusions(me(&auth), scope).await.map_err(store_err)?;
        rows.extend(targets.into_iter().map(|t| (scope, t)));
    }
    let targets: Vec<Target> = rows.iter().map(|(_, t)| *t).collect();
    let names = refs(&state, &targets).await?;
    Ok(Json(rows.into_iter().filter_map(|(scope, t)| Some(ExclusionDto { scope, target: *names.get(&t)? })).collect()))
}

async fn set_exclusion(
    state: &ApiState,
    user: UserId,
    uri: &Uri,
    (kind, id): (TargetKind, String),
    scope: ExclusionScope,
    on: bool,
) -> Result<ExclusionOut, ApiError> {
    let target = target_of(state, uri, kind, &id).await?;
    let changed = write(state, async |tx| tx.set_exclusion(user, scope, target, on).await).await?;
    Ok(ExclusionOut { scope, target: one_ref(state, target).await?, excluded: on, changed })
}

/// Keep a recording, an album (a release group, or any release of it) or an artist out of
/// shuffle and radio. It still plays when picked on purpose.
#[utoipa::path(put, path = "/api/exclusions/{kind}/{id}", tag = "personal",
    params(("kind" = TargetKind, Path), ("id" = String, Path, description = "the uuid of a recording, release group, release or artist"), ScopeQuery),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = ExclusionOut), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"),
        (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn exclude(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    uri: Uri,
    Path(path): Path<(TargetKind, String)>,
    Query(q): Query<ScopeQuery>,
) -> Result<Json<ExclusionOut>, ApiError> {
    let scope = q.scope.unwrap_or(ExclusionScope::ShuffleRadio);
    set_exclusion(&state, me(&auth), &uri, path, scope, true).await.map(Json)
}

/// Let shuffle and radio pick it again.
#[utoipa::path(delete, path = "/api/exclusions/{kind}/{id}", tag = "personal",
    params(("kind" = TargetKind, Path), ("id" = String, Path, description = "the uuid of a recording, release group, release or artist"), ScopeQuery),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = ExclusionOut), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"),
        (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn include(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    uri: Uri,
    Path(path): Path<(TargetKind, String)>,
    Query(q): Query<ScopeQuery>,
) -> Result<Json<ExclusionOut>, ApiError> {
    let scope = q.scope.unwrap_or(ExclusionScope::ShuffleRadio);
    set_exclusion(&state, me(&auth), &uri, path, scope, false).await.map(Json)
}
