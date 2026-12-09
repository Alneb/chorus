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
//! * `POST /api/listens/resolve`: run the library resolver now and wake the MusicBrainz sweep.
//!
//! Every change is logged (`Change::Listen` per listen, `Change::Like` for likes that moved), so
//! clients see it through `/api/sync`.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use chorus_domain::id::RecordingId;
use chorus_domain::link::LinkMethod;
use chorus_domain::listen::MessyKey;
use chorus_domain::matching::Quality;
use chorus_domain::scope::ScrobbleScope;
use chorus_domain::time::UnixMs;
use chorus_services::scrobble::ScrobbleError;
use chorus_services::scrobble::links::SUSPICIOUS_BELOW;
use chorus_store::{MbCached, Relinked};
use serde::{Deserialize, Serialize};
use tracing::warn;
use utoipa::{IntoParams, ToSchema};

use crate::{ApiError, ApiState, Authed, ErrorBody};

fn internal(e: &ScrobbleError) -> ApiError {
    warn!(error = %e, "link management failed");
    ApiError::Internal
}

fn key(s: &str) -> Result<MessyKey, ApiError> {
    MessyKey::from_stored(s).ok_or(ApiError::BadRequest("a text key is 32 lowercase hex digits"))
}

/// A listen's text as submitted (the newest one with this key).
#[derive(Debug, Serialize, ToSchema)]
pub struct TextDto {
    pub artist: String,
    pub title: String,
    pub release: Option<String>,
    /// Milliseconds, if the client sent a length.
    pub duration_ms: Option<u64>,
}

fn text_dto(t: &chorus_domain::listen::ListenText) -> TextDto {
    TextDto {
        artist: t.artist().to_owned(),
        title: t.title().to_owned(),
        release: t.release().map(str::to_owned),
        duration_ms: t.duration.map(|d| d.0),
    }
}

/// What MusicBrainz said about a text (only when the server's MusicBrainz lookups are on).
#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum MusicBrainzDto {
    /// MusicBrainz knows the recording; the library doesn't have it (yet).
    Matched { recording_mbid: String, artist: String, title: String, score: f64, why: String },
    /// Nothing good enough; asked again after `check_again_at`.
    NoMatch { check_again_at: UnixMs },
}

/// An unlinked text and its listens.
#[derive(Debug, Serialize, ToSchema)]
pub struct UnlinkedDto {
    /// The text key (what `PUT /api/listens/links/{key}` takes).
    pub key: String,
    pub text: TextDto,
    pub listens: u64,
    pub first_at: UnixMs,
    pub last_at: UnixMs,
    /// A person unlinked it on purpose: the resolver leaves it alone.
    pub kept_unlinked: bool,
    pub musicbrainz: Option<MusicBrainzDto>,
}

/// A page of unlinked texts.
#[derive(Debug, Serialize, ToSchema)]
pub struct UnlinkedPage {
    pub total: u64,
    pub items: Vec<UnlinkedDto>,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct PageQuery {
    /// At most this many (default 100, at most 1,000).
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

/// The user's unlinked texts, most listened first.
#[utoipa::path(get, path = "/api/listens/unlinked", tag = "scrobbles", params(PageQuery),
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = UnlinkedPage), (status = 403, body = ErrorBody)))]
pub async fn unlinked(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<PageQuery>,
) -> Result<Json<UnlinkedPage>, ApiError> {
    let (limit, offset) = (q.limit.unwrap_or(100).min(1_000), q.offset.unwrap_or(0));
    let (groups, total) =
        state.scrobbles.unlinked(auth.principal.user().id, limit, offset).await.map_err(|e| internal(&e))?;
    let items = groups
        .into_iter()
        .map(|g| UnlinkedDto {
            key: g.key.as_str().to_owned(),
            text: text_dto(&g.text),
            listens: g.listens,
            first_at: g.first_at,
            last_at: g.last_at,
            kept_unlinked: g.kept_unlinked,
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
    Ok(Json(UnlinkedPage { total, items }))
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct SuspiciousQuery {
    /// List links scoring below this (0..1, default 0.9).
    pub below: Option<f64>,
    /// At most this many (default 100, at most 1,000).
    pub limit: Option<usize>,
}

/// A link that may be wrong.
#[derive(Debug, Serialize, ToSchema)]
pub struct SuspectDto {
    pub key: String,
    pub text: TextDto,
    pub listens: u64,
    pub recording: RecordingId,
    /// The recording's credit and first title, as the library has them.
    pub recording_artist: String,
    pub recording_title: String,
    pub method: LinkMethod,
    /// The link's stored confidence and reason.
    pub confidence: f64,
    pub why: String,
    /// How the text scores against the recording now (0..1), and why.
    pub score: f64,
    pub quality: Option<Quality>,
    pub score_why: String,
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
    Ok(Json(
        list.into_iter()
            .map(|s| SuspectDto {
                key: s.link.key.as_str().to_owned(),
                text: text_dto(&s.link.text),
                listens: s.link.listens,
                recording: s.link.recording,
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

#[derive(Debug, Deserialize, ToSchema)]
pub struct LinkIn {
    pub recording: RecordingId,
}

/// What a link or unlink changed.
#[derive(Debug, Serialize, ToSchema)]
pub struct LinkOut {
    pub key: String,
    /// The recording now (`null`: unlinked).
    pub recording: Option<RecordingId>,
    pub before: Option<RecordingId>,
    /// Listens with the key (each synced as changed).
    pub listens: u64,
    /// Likes that moved with the key.
    pub likes: u64,
}

fn link_out(key: &MessyKey, recording: Option<RecordingId>, r: Relinked) -> LinkOut {
    LinkOut { key: key.as_str().to_owned(), recording, before: r.before, listens: r.listens, likes: r.likes }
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
    match state.scrobbles.link_key(user.id, &k, body.recording, &who).await {
        Ok(Some(r)) => Ok(Json(link_out(&k, Some(body.recording), r))),
        Ok(None) => Err(ApiError::NotFound("listen text")),
        Err(ScrobbleError::UnknownRecording(_)) => Err(ApiError::NotFound("recording")),
        Err(e) => Err(internal(&e)),
    }
}

#[derive(Debug, Deserialize, IntoParams)]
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
        Ok(Some(r)) => Ok(Json(link_out(&k, None, r))),
        Ok(None) => Err(ApiError::NotFound("listen text")),
        Err(e) => Err(internal(&e)),
    }
}

/// What "resolve now" did.
#[derive(Debug, Serialize, ToSchema)]
pub struct ResolveOut {
    /// Texts and likes the library resolver linked now.
    pub linked: u32,
    /// Whether the MusicBrainz sweep was started too (only when the server has it on; it
    /// works in the background, one request a second).
    pub musicbrainz: bool,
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
