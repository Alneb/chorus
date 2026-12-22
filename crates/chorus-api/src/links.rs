//! Link management over the native API (docs/design/SCROBBLES.md §Link management): Alistral's
//! `unlinked` and `wrong-mapping` tools, and a person's fixes. Scope `scrobble`, like the listens.
//!
//! * `GET /api/listens/unlinked`: texts with no recording, most listened first.
//! * `GET /api/listens/suspicious`: automatic links whose text doesn't read like the recording,
//!   worst first, each with the matcher's score and reason.
//! * `PUT /api/listens/links/{key}` (`{"recording": id}`): link by hand (never overwritten by the
//!   resolver; linking a suspicious key to the recording it has confirms it).
//! * `DELETE /api/listens/links/{key}?keep=true`: unlink; `keep` (the default) stops the
//!   resolver from linking it again.
//! * `POST /api/listens/links/{key}/find`: find the text's song at the stream providers now.
//! * `POST /api/listens/resolve`: run the library resolver now and wake the MusicBrainz sweep.
//!
//! Every change is logged (`Change::Listen` per listen, `Change::Like` for likes that moved), so
//! clients see it through `/api/sync`.

use std::sync::Arc;

use crate::extract::Json;
use crate::extract::{Path, Query};
use axum::extract::State;
use chorus_domain::entity::Recording;
use chorus_domain::id::Id;
use chorus_domain::link::TextState;
use chorus_domain::listen::MessyKey;
use chorus_domain::scope::ScrobbleScope;
use chorus_domain::time::UnixMs;
use chorus_services::model::{MbCached, Relinked};
use chorus_services::playlists::Finder;
use chorus_services::scrobble::ScrobbleError;
use chorus_services::scrobble::links::SUSPICIOUS_BELOW;
use chorus_wire::links::{
    LinkIn, LinkOut, MusicBrainzDto, ResolveOut, SuspectDto, TextDto, TextProgressDto, UnlinkedDto, UnlinkedPage,
};
use chorus_wire::playlists::EntryFound;
use serde::Deserialize;
use tracing::warn;
use utoipa::IntoParams;

use crate::found::{live, uid_map};
use crate::media::Urls;
use crate::playlists::entry_found;
use crate::service_call::service_err;
use crate::song::Songs;
use crate::{ApiError, ApiState, Authed, ErrorBody};

fn internal(e: &ScrobbleError) -> ApiError {
    warn!(error = %e, "link management failed");
    ApiError::Internal
}

fn key(s: &str) -> Result<MessyKey, ApiError> {
    MessyKey::from_stored(s).ok_or(ApiError::BadRequest("a text key is 32 lowercase hex digits"))
}

fn text_dto(t: &chorus_domain::listen::ListenText) -> TextDto {
    TextDto {
        artist: t.artist().to_owned(),
        title: t.title().to_owned(),
        release: t.release().map(str::to_owned),
        duration_ms: t.duration.map(|d| d.0),
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct UnlinkedQuery {
    /// Only texts in this state (default: every text without a song).
    pub state: Option<TextState>,
    /// At most this many (default 100, at most 1,000).
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

/// The user's unlinked texts, most listened first, and how far chorus is with all of them.
#[utoipa::path(get, path = "/api/listens/unlinked", tag = "scrobbles", params(UnlinkedQuery),
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = UnlinkedPage), (status = 403, body = ErrorBody)))]
pub async fn unlinked(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<UnlinkedQuery>,
) -> Result<Json<UnlinkedPage>, ApiError> {
    let (limit, offset) = (q.limit.unwrap_or(100).min(1_000), q.offset.unwrap_or(0));
    let (groups, progress) =
        state.scrobbles.unlinked(auth.principal.user().id, q.state, limit, offset).await.map_err(|e| internal(&e))?;
    let user = auth.principal.user().id;
    let keys: Vec<_> = groups.iter().map(|g| &g.key).collect();
    let guesses = state.svc().per_user().text_guesses(user, &keys).await.map_err(service_err)?;
    let urls = Urls::for_principal(&auth.principal);
    let songs = Songs::of(&state, &urls, guesses.values().map(|g| g.recording)).await?;
    let items = groups
        .into_iter()
        .map(|g| UnlinkedDto {
            song: songs.is(None, guesses.get(g.key.as_str()), g.streams),
            key: g.key.as_str().to_owned(),
            text: text_dto(&g.text),
            listens: g.listens,
            first_at: g.first_at,
            last_at: g.last_at,
            kept_unlinked: g.kept_unlinked,
            state: g.state(),
            streams: g.streams,
            musicbrainz: g.musicbrainz.map(|m| match m {
                MbCached::Matched { hit, score, why } => MusicBrainzDto::Matched {
                    recording_mbid: hit.mbid.to_string(),
                    artist: hit.artist,
                    title: hit.title,
                    score,
                    why,
                },
                MbCached::NoMatch { check_again_at, .. } => MusicBrainzDto::NoMatch { check_again_at },
            }),
        })
        .collect();
    let total = q.state.map_or_else(|| progress.unlinked(), |s| progress.of(s));
    let progress = TextProgressDto {
        linked: progress.of(TextState::Linked),
        waiting: progress.of(TextState::Waiting),
        guessed: progress.of(TextState::Guessed),
        not_found: progress.of(TextState::NotFound),
        failed: progress.of(TextState::Failed),
        kept: progress.of(TextState::Kept),
    };
    Ok(Json(UnlinkedPage { total, progress, items }))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SuspiciousQuery {
    /// List links scoring below this (0..1, default 0.9).
    pub below: Option<f64>,
    /// At most this many (default 100, at most 1,000).
    pub limit: Option<usize>,
}

/// Automatic links whose text doesn't read like their recording, worst first.
#[utoipa::path(get, path = "/api/listens/suspicious", tag = "scrobbles", params(SuspiciousQuery),
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = [SuspectDto]), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn suspicious(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<SuspiciousQuery>,
) -> Result<Json<Vec<SuspectDto>>, ApiError> {
    let below = q.below.unwrap_or(SUSPICIOUS_BELOW);
    if !(0.0..=1.0).contains(&below) {
        return Err(ApiError::BadRequest("`below` is a score between 0 and 1"));
    }
    let limit = q.limit.unwrap_or(100).min(1_000);
    let list = state.scrobbles.suspicious(auth.principal.user().id, below, limit).await.map_err(|e| internal(&e))?;
    let recordings: Vec<Id<Recording>> = list.iter().map(|s| s.link.recording).collect();
    let uids = uid_map(&state, &recordings).await?;
    let songs = Songs::of(&state, &Urls::for_principal(&auth.principal), recordings).await?;
    Ok(Json(
        list.into_iter()
            .filter_map(|s| Some((uids.get(&s.link.recording).copied()?, s)))
            .map(|(recording, s)| SuspectDto {
                track: songs.track(s.link.recording).cloned().map(Box::new),
                key: s.link.key.as_str().to_owned(),
                text: text_dto(&s.link.text),
                listens: s.link.listens,
                recording,
                recording_artist: s.recording.names.artist,
                recording_title: s.recording.names.titles.into_iter().next().unwrap_or_default(),
                method: s.link.method,
                confidence: s.link.confidence,
                why: s.link.why,
                score: s.score.value,
                quality: s.score.quality,
                score_why: s.score.why,
            })
            .collect(),
    ))
}

async fn link_out(
    state: &ApiState,
    key: &MessyKey,
    recording: Option<Id<Recording>>,
    r: Relinked,
) -> Result<LinkOut, ApiError> {
    let ids: Vec<_> = recording.into_iter().chain(r.before).collect();
    let uids = uid_map(state, &ids).await?;
    let uid = |id: Option<Id<Recording>>| id.and_then(|i| uids.get(&i).copied());
    Ok(LinkOut {
        key: key.as_str().to_owned(),
        recording: uid(recording),
        before: uid(r.before),
        listens: r.listens,
        likes: r.likes,
    })
}

/// Link every listen and like with this text to a library recording, by hand.
#[utoipa::path(put, path = "/api/listens/links/{key}", tag = "scrobbles", request_body = LinkIn,
    params(("key" = String, Path, description = "The text key (32 hex digits)")),
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = LinkOut), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody)))]
pub async fn link(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
    Path(k): Path<String>,
    Json(body): Json<LinkIn>,
) -> Result<Json<LinkOut>, ApiError> {
    let k = key(&k)?;
    let user = auth.principal.user();
    let who = user.name.clone();
    // A merged-away uuid in a body can't be redirected: it links to the survivor.
    let recording = live(&state, body.recording).await?;
    match state.scrobbles.link_key(user.id, &k, recording, &who).await {
        Ok(Some(r)) => Ok(Json(link_out(&state, &k, Some(recording), r).await?)),
        Ok(None) => Err(ApiError::NotFound("listen text")),
        Err(ScrobbleError::UnknownRecording(_)) => Err(ApiError::NotFound("recording")),
        Err(e) => Err(internal(&e)),
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct UnlinkQuery {
    /// Keep it unlinked: the resolver won't link it again (default `true`).
    pub keep: Option<bool>,
}

/// Remove a text's link.
#[utoipa::path(delete, path = "/api/listens/links/{key}", tag = "scrobbles", params(
        ("key" = String, Path, description = "The text key (32 hex digits)"), UnlinkQuery),
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = LinkOut), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody)))]
pub async fn unlink(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
    Path(k): Path<String>,
    Query(q): Query<UnlinkQuery>,
) -> Result<Json<LinkOut>, ApiError> {
    let k = key(&k)?;
    match state.scrobbles.unlink_key(auth.principal.user().id, &k, q.keep.unwrap_or(true)).await {
        Ok(Some(r)) => Ok(Json(link_out(&state, &k, None, r).await?)),
        Ok(None) => Err(ApiError::NotFound("listen text")),
        Err(e) => Err(internal(&e)),
    }
}

/// Find an unlinked text's song at the stream providers now. A sure one is kept: every listen with
/// the text is linked to it. The server does this by itself too, the most listened first.
#[utoipa::path(post, path = "/api/listens/links/{key}/find", tag = "scrobbles", operation_id = "find_listen",
    params(("key" = String, Path, description = "The text key (32 hex digits)")),
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = EntryFound), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody)))]
pub async fn find(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
    Path(k): Path<String>,
) -> Result<Json<EntryFound>, ApiError> {
    let k = key(&k)?;
    let with = Finder { discover: &state.discover, key: &state.key, art: &state.art, now: UnixMs(crate::now_ms()) };
    let found = state.scrobbles.find_stream(auth.principal.user().id, &k, with).await.map_err(service_err)?;
    let found = found.ok_or(ApiError::NotFound("listen text"))?;
    Ok(Json(entry_found(&state, &auth.principal, found, with.now).await?))
}

/// Run the library resolver over the user's unlinked texts and likes now.
#[utoipa::path(post, path = "/api/listens/resolve", tag = "scrobbles",
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = ResolveOut), (status = 403, body = ErrorBody)))]
pub async fn resolve(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<ResolveOut>, ApiError> {
    let r = state.scrobbles.resolve_now(auth.principal.user().id).await.map_err(|e| internal(&e))?;
    Ok(Json(ResolveOut { linked: r.linked, musicbrainz: r.musicbrainz }))
}
