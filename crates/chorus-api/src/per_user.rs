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
use crate::extract::{Path, Query};
use axum::extract::State;
use axum::http::Uri;
use chorus_domain::entity::{Artist, Recording, Release, ReleaseGroup};
use chorus_domain::id::{ArtistId, EventUid, ReleaseGroupId, Uid, UserId};
use chorus_domain::rating::{ExclusionScope, StarKind, Stars, Target, TargetKind};
use chorus_domain::scope::PlaylistsScope;
use chorus_services::model::{Mark, MarkEvent, Resolved};
use chorus_services::scrobble::ScrobbleError;
use chorus_wire::per_user::{
    ExclusionDto, ExclusionOut, MarkDto, MarkEventDto, MarkPage, RatingDto, RatingIn, RatingOut, StarDto, StarOut,
    TargetRef,
};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::found::{follow, uid_map};
use crate::guests::{guest, within_reach};
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody, Open, Principal};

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
            match state.svc().per_user().release_target(release).await.map_err(service_err)? {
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
pub async fn stars(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<StarDto>>, ApiError> {
    let rows = state.svc().per_user().stars(me(&auth)).await.map_err(service_err)?;
    let targets: Vec<Target> = rows.iter().map(|(t, _)| *t).collect();
    let names = refs(&state, &targets).await?;
    Ok(Json(rows.into_iter().filter_map(|(t, at)| Some(StarDto { target: *names.get(&t)?, starred_at: at })).collect()))
}

async fn set_star(
    state: &ApiState,
    user: UserId,
    uri: &Uri,
    (kind, id): (StarKind, String),
    on: bool,
) -> Result<StarOut, ApiError> {
    let target = group_of(state, uri, kind, &id).await?;
    let per_user = state.svc().per_user();
    let changed = match target {
        StarTarget::Group(g) => per_user.star_release_group(user, g, on).await,
        StarTarget::Artist(a) => per_user.star_artist(user, a, on).await,
    }
    .map_err(service_err)?;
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

/// The caller's ratings, oldest first (by when each was last set).
#[utoipa::path(get, path = "/api/ratings", tag = "personal",
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = [RatingDto]), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn ratings(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<RatingDto>>, ApiError> {
    let rows = state.svc().per_user().ratings(me(&auth)).await.map_err(service_err)?;
    let targets: Vec<Target> = rows.iter().map(|(t, ..)| *t).collect();
    let names = refs(&state, &targets).await?;
    Ok(Json(
        rows.into_iter()
            .filter_map(|(t, stars, rated_at)| Some(RatingDto { target: *names.get(&t)?, stars, rated_at }))
            .collect(),
    ))
}

async fn set_rating(
    state: &ApiState,
    user: UserId,
    uri: &Uri,
    (kind, id): (TargetKind, String),
    stars: Option<Stars>,
) -> Result<RatingOut, ApiError> {
    let target = target_of(state, uri, kind, &id).await?;
    let changed = match target {
        // A song's rating also sets or clears love/hate (the rating wins, owner 2026-12-11): the
        // same service call as Subsonic `setRating`, so the two APIs can't disagree.
        Target::Recording(r) => match state.scrobbles.rate_recording(user, r, stars).await {
            Ok(res) => res.rating_changed,
            Err(ScrobbleError::UnknownRecording(_)) => return Err(ApiError::NotFound("recording")),
            Err(e) => return Err(crate::service_call::internal("rating a recording")(&e)),
        },
        _ => state.svc().per_user().set_rating(user, target, stars).await.map_err(service_err)?,
    };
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
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<ScopeQuery>,
) -> Result<Json<Vec<ExclusionDto>>, ApiError> {
    let user = auth.principal.user().id;
    let scopes = q.scope.map_or_else(|| ExclusionScope::ALL.to_vec(), |s| vec![s]);
    let mut rows = Vec::new();
    for scope in scopes {
        let targets = state.svc().per_user().exclusions(user, scope).await.map_err(service_err)?;
        rows.extend(targets.into_iter().map(|t| (scope, t)));
    }
    if guest(&auth.principal).is_some() {
        // Of what they hid as a member, only what they reached since.
        let mut theirs = Vec::with_capacity(rows.len());
        for row in rows {
            if reached(&state, &auth.principal, row.1).await? {
                theirs.push(row);
            }
        }
        rows = theirs;
    }
    let targets: Vec<Target> = rows.iter().map(|(_, t)| *t).collect();
    let names = refs(&state, &targets).await?;
    Ok(Json(rows.into_iter().filter_map(|(scope, t)| Some(ExclusionDto { scope, target: *names.get(&t)? })).collect()))
}

/// Whether a guest reached what `target` names.
async fn reached(state: &ApiState, caller: &Principal, target: Target) -> Result<bool, ApiError> {
    match target {
        Target::Recording(r) => match within_reach(state, caller, &[r]).await {
            Ok(()) => Ok(true),
            Err(ApiError::NotFound(_)) => Ok(false),
            Err(e) => Err(e),
        },
        Target::Artist(a) => state.svc().radio().guest_met(caller.user().id, a).await.map_err(service_err),
        Target::ReleaseGroup(_) => Ok(false),
    }
}

async fn set_exclusion(
    state: &Arc<ApiState>,
    caller: &Principal,
    uri: &Uri,
    (kind, id): (TargetKind, String),
    scope: ExclusionScope,
    on: bool,
) -> Result<ExclusionOut, ApiError> {
    let user = caller.user().id;
    let target = match target_of(state, uri, kind, &id).await {
        // That it was merged is no news for a guest.
        Err(ApiError::Moved { .. }) if guest(caller).is_some() => return Err(ApiError::NotFound("item")),
        found => found?,
    };
    // An answer would say what the library has.
    if guest(caller).is_some() && !reached(state, caller, target).await? {
        return Err(ApiError::NotFound("item"));
    }
    let changed = state.svc().per_user().set_exclusion(user, scope, target, on).await.map_err(service_err)?;
    if changed {
        crate::radio::follow(state, user);
    }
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
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    uri: Uri,
    Path(path): Path<(TargetKind, String)>,
    Query(q): Query<ScopeQuery>,
) -> Result<Json<ExclusionOut>, ApiError> {
    let scope = q.scope.unwrap_or(ExclusionScope::ShuffleRadio);
    set_exclusion(&state, &auth.principal, &uri, path, scope, true).await.map(Json)
}

/// Let shuffle and radio pick it again.
#[utoipa::path(delete, path = "/api/exclusions/{kind}/{id}", tag = "personal",
    params(("kind" = TargetKind, Path), ("id" = String, Path, description = "the uuid of a recording, release group, release or artist"), ScopeQuery),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = ExclusionOut), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"),
        (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn include(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    uri: Uri,
    Path(path): Path<(TargetKind, String)>,
    Query(q): Query<ScopeQuery>,
) -> Result<Json<ExclusionOut>, ApiError> {
    let scope = q.scope.unwrap_or(ExclusionScope::ShuffleRadio);
    set_exclusion(&state, &auth.principal, &uri, path, scope, false).await.map(Json)
}

// ───────────────────────────── the caller's own journal ─────────────────────────────

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct JournalQuery {
    /// Older than this event (the previous page's `next`).
    pub before: Option<EventUid>,
    /// At most this many (default 50, at most 200).
    pub limit: Option<u32>,
}

/// A journaled mark as the caller sees it (`None`: its target is gone from the library).
async fn mark_dto(state: &ApiState, mark: Mark) -> Result<Option<MarkDto>, ApiError> {
    Ok(match mark {
        Mark::Like { recording, before, after } => uid_map(state, &[recording])
            .await?
            .get(&recording)
            .map(|&recording| MarkDto::Like { recording, before, after }),
        Mark::Star { target, on } => {
            refs(state, &[target]).await?.get(&target).map(|&target| MarkDto::Star { target, on })
        }
        Mark::Rating { target, before, after } => {
            refs(state, &[target]).await?.get(&target).map(|&target| MarkDto::Rating { target, before, after })
        }
        Mark::Exclusion { scope, target, on } => {
            refs(state, &[target]).await?.get(&target).map(|&target| MarkDto::Exclusion { scope, target, on })
        }
    })
}

fn event_uid(text: &str) -> Result<EventUid, ApiError> {
    Uid::parse(text).map_err(|_| ApiError::Internal)
}

async fn mark_event_dto(state: &ApiState, e: MarkEvent) -> Result<MarkEventDto, ApiError> {
    Ok(MarkEventDto {
        id: event_uid(&e.uuid)?,
        at: e.at,
        mark: mark_dto(state, e.mark).await?,
        undoes: e.undoes.as_deref().map(event_uid).transpose()?,
        undone_by: e.undone_by.as_deref().map(event_uid).transpose()?,
    })
}

/// The caller's own changes to their likes, stars, ratings and exclusions, newest first.
/// Private: no one else (curators included) sees them.
#[utoipa::path(get, path = "/api/me/journal", tag = "personal", operation_id = "my_journal", params(JournalQuery),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = MarkPage), (status = 403, body = ErrorBody)))]
pub async fn journal(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<JournalQuery>,
) -> Result<Json<MarkPage>, ApiError> {
    let before = match q.before {
        Some(uid) => Some(event_row(&state, me(&auth), uid).await?),
        None => None,
    };
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let rows = state.svc().per_user().marks(me(&auth), before, limit + 1).await.map_err(service_err)?;
    let more = rows.len() > limit as usize;
    let mut items = Vec::with_capacity(rows.len());
    for e in rows.into_iter().take(limit as usize) {
        items.push(mark_event_dto(&state, e).await?);
    }
    let next = if more { items.last().map(|e| e.id) } else { None };
    Ok(Json(MarkPage { items, next }))
}

/// The row of one of the caller's own journal events (anyone else's: not found).
async fn event_row(state: &ApiState, user: UserId, uid: EventUid) -> Result<i64, ApiError> {
    let id = match state.svc().ids().resolve(uid).await.map_err(service_err)? {
        Resolved::Live(id) | Resolved::Moved { id, .. } => id.raw(),
        Resolved::Unknown => return Err(ApiError::NotFound("event")),
    };
    state.svc().per_user().own_mark(user, id).await.map_err(service_err)?;
    Ok(id)
}

/// Take back one of the caller's own changes: the mark gets its earlier value again (a like's
/// sinks hear about it). Refused once undone, or when the mark has changed since. The answer is
/// the new journal entry, itself undoable.
#[utoipa::path(post, path = "/api/me/journal/{id}/undo", tag = "personal", operation_id = "undo_my_change",
    params(("id" = EventUid, Path)), security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = MarkEventDto), (status = 400, body = ErrorBody, description = "already undone, or changed since"),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn undo_journal(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Path(uid): Path<EventUid>,
) -> Result<Json<MarkEventDto>, ApiError> {
    let user = me(&auth);
    let event = event_row(&state, user, uid).await?;
    let new = match state.scrobbles.undo_mark(user, event).await {
        Ok(new) => new,
        Err(ScrobbleError::Store(e)) => return Err(service_err(e.into())),
        Err(e) => {
            tracing::warn!(error = %e, "undo of an own mark");
            return Err(ApiError::Internal);
        }
    };
    let entry = state.svc().per_user().marks(user, Some(new + 1), 1).await.map_err(service_err)?;
    let entry = entry.into_iter().next().ok_or(ApiError::Internal)?;
    Ok(Json(mark_event_dto(&state, entry).await?))
}
