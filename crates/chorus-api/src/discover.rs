//! Discovery routes (docs/design/DISCOVERY.md §15). Phase B1: searching the stream providers
//! (`GET /api/discover/search`, the JSON variant that answers at the deadline; the SSE variant
//! comes with B5's merged search) and their health (`GET /api/discover/providers`, G-189).
//!
//! The server makes every provider call but one: an app may get a stream by itself
//! (docs/design/CLIENT-LOOKUPS.md; owner, 2026-12-15).
//! Scope `library`, like every read.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::Request;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use chorus_auth::ServerKey;
use chorus_domain::scope::{AdminScope, LibraryScope, StreamScope};
use chorus_domain::secret::Secret;
use chorus_domain::stream::ExtractorHealth;
use chorus_domain::time::UnixMs;
use chorus_services::discover::cookies::{CookieError, MOST_BYTES};
use chorus_services::discover::cover::{Picture, fetch_found, found_path, open_found};
use chorus_services::discover::hits::{hit_cover, sign_hit};
use chorus_services::discover::once::once;
use chorus_services::discover::{
    Discover, EnvName, ExtractorStatus, HoldChange, Kinds, ProviderHealth, ProviderState, ProvidersReport, RemoteHit,
    SearchAnswer, SearchStatus, UpdateAlert, UpdateStatus, Wait, set_hold,
};
use chorus_services::model::RowSource;
use chorus_services::playback::{self, http::Keep};
use chorus_wire::alerts::{AlertDto, ExtractorUpdateEvent};
use chorus_wire::discover::{
    AlsoAt, DiscoverSearch, ExtractorAdmin, ExtractorStatusDto, ExtractorVersionsDto, Materialise, Materialised,
    ProviderSearchStatus, ProviderStateKind, ProviderStatusDto, ProvidersStatus, RemoteHitDto, SearchOutcome,
    SetExtractorHold, UpdateHoldDto, UpdateStepDto, YoutubeCookies,
};
use chorus_wire::library::LOOKS_UP_HEADER;
use serde::Deserialize;
use utoipa::IntoParams;

use crate::extract::Json;
use crate::guests;
use crate::library::track_dto;
use crate::media::Urls;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody, Open, Principal};

/// What to search for.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DiscoverQuery {
    /// The words to search for (1–300 characters).
    pub q: String,
    /// Rows per provider and kind; default 20, at most 50.
    pub limit: Option<u8>,
    /// Which kinds: `tracks`, `albums`, `artists`, comma-separated; default all three.
    pub kinds: Option<String>,
    /// How long to wait for the providers, in milliseconds: default 1500, at most 10000. A
    /// provider still running at the deadline is reported `late`; repeating the search a moment
    /// later shows its rows.
    pub wait_ms: Option<u32>,
    /// How many providers the caller has the answer of already (all that weren't `late`). Then the reply comes as soon
    /// as one more has answered, not at the deadline: rows can be shown as they arrive. Left out, all are waited for.
    pub answered: Option<u8>,
}

/// `tracks,albums,artists` (any subset; unknown words refused).
fn kinds(s: Option<&str>) -> Result<Kinds, ApiError> {
    let Some(s) = s.filter(|s| !s.trim().is_empty()) else { return Ok(Kinds::ALL) };
    let mut k = Kinds { tracks: false, albums: false, artists: false };
    for word in s.split(',').map(str::trim) {
        match word {
            "tracks" => k.tracks = true,
            "albums" => k.albums = true,
            "artists" => k.artists = true,
            other => return Err(ApiError::Invalid(format!("unknown kind `{other}` (tracks, albums, artists)"))),
        }
    }
    Ok(k)
}

/// Whether the app asking gets YouTube's streams by itself: none is resolved ahead for it.
pub(crate) fn looks_up(headers: &HeaderMap) -> bool {
    headers.contains_key(LOOKS_UP_HEADER)
}

/// Search the stream providers, each song, album and artist once with who else has it. Every configured provider is
/// listed in `providers` with how it did; one that failed or is paused never fails the search.
#[utoipa::path(get, path = "/api/discover/search", tag = "discover", operation_id = "discover_search",
    params(DiscoverQuery),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = DiscoverSearch), (status = 400, body = ErrorBody)))]
pub async fn search(
    _open: Open<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<DiscoverQuery>,
) -> Result<Json<DiscoverSearch>, ApiError> {
    let kinds = kinds(q.kinds.as_deref())?;
    let wait = Duration::from_millis(u64::from(q.wait_ms.unwrap_or(1500).clamp(100, 10_000)));
    let wait = Wait { at_most: wait, answered: q.answered.map(usize::from) };
    let limit = q.limit.unwrap_or(20);
    let answer = state.discover.search(&q.q, kinds, limit, wait).await.map_err(service_err)?;
    let now = UnixMs(crate::now_ms());
    Ok(Json(search_dto(answer, &state.key, now)))
}

fn search_dto(a: SearchAnswer, key: &ServerKey, now: UnixMs) -> DiscoverSearch {
    DiscoverSearch {
        query: a.query.clone(),
        hits: once(&a.query, a.hits)
            .iter()
            .map(|o| {
                let also = o.also.iter().map(|h| {
                    let RemoteHitDto { hit, provider, provider_ref, web_url, .. } = hit_dto(h, key, now);
                    AlsoAt { hit, provider, provider_ref, web_url }
                });
                RemoteHitDto { also: also.collect(), ..hit_dto(&o.hit, key, now) }
            })
            .collect(),
        providers: a
            .providers
            .into_iter()
            .map(|p| {
                let hits = u32::try_from(p.hits).unwrap_or(u32::MAX);
                let (outcome, took_ms, message, retry_at) = match p.status {
                    SearchStatus::Ok { took, .. } => {
                        (SearchOutcome::Ok, Some(u32::try_from(took.as_millis()).unwrap_or(u32::MAX)), None, None)
                    }
                    SearchStatus::Late => (SearchOutcome::Late, None, None, None),
                    SearchStatus::Paused { until, reason } => (SearchOutcome::Paused, None, Some(reason), Some(until)),
                    SearchStatus::Failed { reason } => (SearchOutcome::Failed, None, Some(reason), None),
                };
                ProviderSearchStatus { provider: p.provider, outcome, hits, took_ms, message, retry_at }
            })
            .collect(),
    }
}

/// Give a search row a place in the library, so it can be queued, loved or put in a playlist like
/// any song [G-165]. Asking twice gives the same track. The song stays out of the library's lists
/// until somebody keeps it.
#[utoipa::path(post, path = "/api/discover/materialise", tag = "discover", operation_id = "discover_materialise",
    request_body = Materialise,
    security(("device_key" = ["stream"]), ("session" = [])),
    responses((status = 200, body = Materialised), (status = 400, body = ErrorBody, description = "not a hit of this server, or expired")))]
pub async fn materialise(
    Open { principal, .. }: Open<StreamScope>,
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Json(body): Json<Materialise>,
) -> Result<Json<Materialised>, ApiError> {
    let now = UnixMs(crate::now_ms());
    let looks_up = looks_up(&headers);
    if guests::guest(&principal).is_some() {
        return materialise_for_guest(&state, &principal, &body.hit, now, looks_up).await.map(Json);
    }
    let m = state
        .svc()
        .library()
        .materialise(&state.discover, &state.key, &body.hit, now, looks_up)
        .await
        .map_err(service_err)?;
    let row = state.svc().library().track(m.track).await.map_err(service_err)?.ok_or(ApiError::NotFound("track"))?;
    if let Some(metadata) = &state.ports.metadata {
        metadata.learn_soon(row.album_id);
    }
    if let Some(cover) = hit_cover(&state.key, &body.hit, now) {
        state.svc().library().keep_cover(&state.art, row.album_id, cover).await;
    }
    Ok(Json(Materialised {
        owned_song: matches!(row.source, RowSource::File { .. }),
        track: track_dto(&state, &Urls::for_principal(&principal), &row),
    }))
}

/// A guest's song: the rows it got may be the library's own, so it is shown as their lists show it.
async fn materialise_for_guest(
    state: &ApiState,
    principal: &Principal,
    hit: &str,
    now: UnixMs,
    looks_up: bool,
) -> Result<Materialised, ApiError> {
    let placed = state
        .svc()
        .library()
        .materialise_for_guest(&state.discover, &state.key, hit, now, looks_up, principal.user().id)
        .await
        .map_err(service_err)?;
    let mut tracks = guests::tracks_for(state, &Urls::for_principal(principal), &[placed.recording]).await?;
    let track = tracks.remove(&placed.recording).ok_or(ApiError::NotFound("track"))?;
    Ok(Materialised { owned_song: false, track })
}

pub(crate) fn hit_dto(h: &RemoteHit, key: &ServerKey, now: UnixMs) -> RemoteHitDto {
    use chorus_domain::stream::RemoteRef;
    RemoteHitDto {
        hit: sign_hit(key, h, now),
        provider: h.provider(),
        kind: h.target.kind(),
        provider_ref: h.target.key(),
        title: h.title.clone(),
        artists: h.artists.clone(),
        album: h.album.clone(),
        duration_ms: h.duration_ms,
        year: h.year,
        cover_url: h.thumbnail.as_deref().and_then(|p| found_path(key, &Picture::provider(h.provider(), p))),
        explicit: h.explicit,
        version: h.version,
        album_type: h.album_type.clone(),
        web_url: match &h.target {
            RemoteRef::Track { stream, .. } => stream.web_url(),
            RemoteRef::Album(_) | RemoteRef::Artist(_) => None,
        },
        also: Vec::new(),
    }
}

/// How large a found picture is wanted.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct FoundSize {
    /// Its side in pixels, rounded up to the next thumbnail size.
    pub size: Option<u32>,
}

/// The picture of a search row (`RemoteHitDto::cover_url`), or of an album or artist the library
/// doesn't have (the Cover Art Archive's, Wikidata's, fanart.tv's, the catalogue file's), fetched
/// once and kept by chorusd: clients talk to chorusd only. The signed address is the permission, as
/// for `/cover/{id}`. 404: nobody has a picture (remembered, not asked again at once).
#[utoipa::path(get, path = "/cover/found/{token}", tag = "media", operation_id = "found_cover",
    params(("token" = String, Path), FoundSize), security(()),
    responses((status = 200, description = "the picture", content_type = "image/*"),
        (status = 400, body = ErrorBody), (status = 404, body = ErrorBody), (status = 502, body = ErrorBody)))]
pub async fn found_cover(
    State(state): State<Arc<ApiState>>,
    Path(token): Path<String>,
    Query(q): Query<FoundSize>,
    req: Request,
) -> Result<Response, ApiError> {
    let picture = open_found(&state.key, &token).map_err(service_err)?;
    let metadata = state.ports.metadata.as_ref();
    match fetch_found(&state.art, metadata, &picture, q.size).await.map_err(ApiError::Upstream)? {
        Some(path) => Ok(playback::http::cover(path, req, Keep::Shared(PICTURE_KEPT)).await),
        None => Ok(crate::media::no_picture("picture")),
    }
}

/// How long a browser keeps a picture whose address names it: a week.
const PICTURE_KEPT: Duration = Duration::from_secs(7 * 24 * 3600);

/// Each stream provider's state (ok, degraded, paused after failures, broken) and the extractor
/// sidecar's health and versions.
#[utoipa::path(get, path = "/api/discover/providers", tag = "discover", operation_id = "discover_providers",
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = ProvidersStatus)))]
pub async fn providers(_auth: Authed<LibraryScope>, State(state): State<Arc<ApiState>>) -> Json<ProvidersStatus> {
    Json(providers_dto(state.discover.providers().await))
}

fn provider_dto(h: ProviderHealth) -> ProviderStatusDto {
    let (state, reason, until) = match h.state {
        ProviderState::Ok => (ProviderStateKind::Ok, None, None),
        ProviderState::Degraded { reason } => (ProviderStateKind::Degraded, Some(reason), None),
        ProviderState::Paused { until, reason } => (ProviderStateKind::Paused, Some(reason), Some(until)),
        ProviderState::Broken { reason } => (ProviderStateKind::Broken, Some(reason), None),
    };
    ProviderStatusDto { provider: h.provider, state, reason, until }
}

pub(crate) fn providers_dto(r: ProvidersReport) -> ProvidersStatus {
    ProvidersStatus {
        providers: r.providers.into_iter().map(provider_dto).collect(),
        extractor: r.extractor.map(extractor_dto),
    }
}

fn extractor_dto(s: ExtractorStatus) -> ExtractorStatusDto {
    ExtractorStatusDto {
        health: s.health,
        versions: s.versions.map(|v| ExtractorVersionsDto {
            python: v.python,
            yt_dlp: v.yt_dlp,
            ytmusicapi: v.ytmusicapi,
            yt_dlp_ejs: v.yt_dlp_ejs,
            js_runtimes: v.js_runtimes,
        }),
        sandbox: s.sandbox.to_owned(),
        answers: s.counters.answers,
        failures: s.counters.failures,
        degraded: s.counters.degraded,
        restarts: s.counters.restarts,
        last_error: s.last_error,
    }
}

/// The extractor, its environments and its update history [G-161]. Admins only.
#[utoipa::path(get, operation_id = "admin_extractor", path = "/api/admin/extractor", tag = "admin",
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = ExtractorAdmin), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn admin_extractor(State(state): State<Arc<ApiState>>, _: Authed<AdminScope>) -> Json<ExtractorAdmin> {
    Json(admin_dto(&state.discover).await)
}

async fn admin_dto(d: &Discover) -> ExtractorAdmin {
    let extractor = d.extractor().map(|x| extractor_dto(x.status()));
    let youtube_cookies = d.youtube_cookies().map(|c| YoutubeCookies { uploaded_at: c.at, accepted: c.accepted });
    let Some(u) = d.updater() else {
        return ExtractorAdmin {
            extractor,
            updates: false,
            active: None,
            previous: None,
            watching: None,
            hold: None,
            failed: Vec::new(),
            history: Vec::new(),
            youtube_cookies,
        };
    };
    let st: UpdateStatus = u.status().await;
    let name = |n: EnvName| n.to_string();
    ExtractorAdmin {
        extractor,
        updates: true,
        active: st.active.map(name),
        previous: st.previous.map(name),
        watching: st.watching.map(name),
        hold: st.hold.map(|h| UpdateHoldDto { since: h.at, by: h.by, reason: h.reason }),
        failed: st.failed.into_iter().map(name).collect(),
        history: st
            .history
            .into_iter()
            .map(|s| UpdateStepDto { at: s.at, stage: s.stage, env: s.env.map(name), ok: s.ok, detail: s.detail })
            .collect(),
        youtube_cookies,
    }
}

/// Upload a cookies.txt (Netscape format) of a YouTube account, in place of any there was: the body is the
/// file. Only its youtube.com and google.com lines are kept, and nothing gives them back. It is used only for
/// what people play and download, when YouTube refuses this server without it.
#[utoipa::path(put, operation_id = "admin_extractor_set_cookies", path = "/api/admin/extractor/cookies", tag = "admin",
    request_body(content = String, content_type = "text/plain"),
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = ExtractorAdmin),
        (status = 400, body = ErrorBody, description = "no cookies.txt with a line for youtube.com or google.com"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "this server runs no extractor"),
        (status = 413, body = ErrorBody, description = "over 1 MiB")))]
pub async fn admin_extractor_set_cookies(
    State(state): State<Arc<ApiState>>,
    _: Authed<AdminScope>,
    req: Request,
) -> Result<Json<ExtractorAdmin>, ApiError> {
    let bytes = axum::body::to_bytes(req.into_body(), MOST_BYTES)
        .await
        .map_err(|_| ApiError::TooLarge(u64::try_from(MOST_BYTES).unwrap_or(u64::MAX)))?;
    // The text of the error would have none of it, but the value would.
    let text = String::from_utf8(bytes.into()).map_err(|_| cookie_err(CookieError::NotCookies))?;
    state.discover.upload_youtube_cookies(Secret::new(text)).await.map_err(cookie_err)?;
    Ok(Json(admin_dto(&state.discover).await))
}

/// Remove the uploaded YouTube cookies.
#[utoipa::path(delete, operation_id = "admin_extractor_remove_cookies", path = "/api/admin/extractor/cookies", tag = "admin",
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = ExtractorAdmin), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "this server runs no extractor")))]
pub async fn admin_extractor_remove_cookies(
    State(state): State<Arc<ApiState>>,
    _: Authed<AdminScope>,
) -> Result<Json<ExtractorAdmin>, ApiError> {
    state.discover.remove_youtube_cookies().await.map_err(cookie_err)?;
    Ok(Json(admin_dto(&state.discover).await))
}

fn cookie_err(e: CookieError) -> ApiError {
    match e {
        CookieError::NotCookies => ApiError::Invalid(e.to_string()),
        CookieError::NoExtractor => ApiError::Conflict(e.to_string()),
        CookieError::Disk(e) => {
            tracing::error!("the YouTube cookies could not be changed on disk: {e}");
            ApiError::Internal
        }
    }
}

/// Pin the active extractor environment (no automatic update while held), or let updates run
/// again [G-161].
#[utoipa::path(post, operation_id = "admin_extractor_hold", path = "/api/admin/extractor/hold", tag = "admin",
    request_body = SetExtractorHold,
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = ExtractorAdmin), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "automatic updates are off on this server")))]
pub async fn admin_extractor_hold(
    State(state): State<Arc<ApiState>>,
    auth: Authed<AdminScope>,
    Json(body): Json<SetExtractorHold>,
) -> Result<Json<ExtractorAdmin>, ApiError> {
    let u = state.discover.updater().ok_or_else(|| ApiError::Conflict("automatic updates are off".into()))?;
    let change = if body.hold { HoldChange::Hold { reason: body.reason } } else { HoldChange::Release };
    let by = auth.principal.user().name.clone();
    set_hold(u.layout(), u.state().as_ref(), &by, change).await.map_err(|e| ApiError::Invalid(e.to_string()))?;
    Ok(Json(admin_dto(&state.discover).await))
}

/// Check for a newer extractor now (the background task runs the update; its steps show in
/// the history) [G-161].
#[utoipa::path(post, operation_id = "admin_extractor_check", path = "/api/admin/extractor/check", tag = "admin",
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 202, description = "the check is on its way"), (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody), (status = 409, body = ErrorBody, description = "automatic updates are off on this server")))]
pub async fn admin_extractor_check(
    State(state): State<Arc<ApiState>>,
    _: Authed<AdminScope>,
) -> Result<axum::http::StatusCode, ApiError> {
    let u = state.discover.updater().ok_or_else(|| ApiError::Conflict("automatic updates are off".into()))?;
    u.check_soon();
    Ok(axum::http::StatusCode::ACCEPTED)
}

/// The extractor alerts every user sees in `/api/alerts`: a broken extractor, then the
/// updater's (a failed canary, a rollback, a hold).
pub(crate) async fn extractor_alerts(d: &Discover) -> Vec<AlertDto> {
    let mut out = Vec::new();
    if let Some(x) = d.extractor() {
        let st = x.status();
        if let ExtractorHealth::Broken { error } = st.health {
            out.push(AlertDto::ExtractorUpdate {
                event: ExtractorUpdateEvent::Broken,
                env: st.versions.and_then(|v| v.yt_dlp).map(|v| format!("yt-dlp {v}")),
                detail: error,
                at: UnixMs(crate::now_ms()),
            });
        }
    }
    let Some(u) = d.updater() else { return out };
    out.extend(u.alerts().await.into_iter().map(update_alert));
    out
}

fn update_alert(a: UpdateAlert) -> AlertDto {
    match a {
        UpdateAlert::CanaryFailed { at, env, failures } => AlertDto::ExtractorUpdate {
            event: ExtractorUpdateEvent::CanaryFailed,
            env: Some(env.to_string()),
            detail: failures.join(" · "),
            at,
        },
        UpdateAlert::RolledBack { at, from, to, reason } => AlertDto::ExtractorUpdate {
            event: ExtractorUpdateEvent::RolledBack,
            env: Some(from.to_string()),
            detail: format!("back on {}: {reason}", to.map_or_else(|| "the baseline".to_owned(), |t| t.to_string())),
            at,
        },
        UpdateAlert::Held { since, by, reason } => AlertDto::ExtractorUpdate {
            event: ExtractorUpdateEvent::Held,
            env: None,
            detail: format!("by {by}{}", reason.map(|r| format!(": {r}")).unwrap_or_default()),
            at: since,
        },
    }
}
