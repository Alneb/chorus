//! Discovery routes (docs/design/DISCOVERY.md §15). Phase B1: searching the stream providers
//! (`GET /api/discover/search`, the JSON variant that answers at the deadline; the SSE variant
//! comes with B5's merged search) and their health (`GET /api/discover/providers`, G-189).
//!
//! The server makes every provider call (owner, 2026-12-11): clients only ever talk to chorusd.
//! Scope `library`, like every read.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Query, State};
use chorus_domain::scope::LibraryScope;
use chorus_services::discover::{
    Kinds, ProviderHealth, ProviderState, ProvidersReport, RemoteHit, SearchAnswer, SearchStatus,
};
use chorus_wire::discover::{
    DiscoverSearch, ExtractorStatusDto, ExtractorVersionsDto, ProviderSearchStatus, ProviderStateKind,
    ProviderStatusDto, ProvidersStatus, RemoteHitDto, SearchOutcome,
};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::extract::Json;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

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

/// Search the stream providers (YouTube Music and YouTube today). Every configured provider is
/// listed in `providers` with how it did; one that failed or is paused never fails the search.
#[utoipa::path(get, path = "/api/discover/search", tag = "discover", operation_id = "discover_search",
    params(DiscoverQuery),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = DiscoverSearch), (status = 400, body = ErrorBody)))]
pub async fn search(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<DiscoverQuery>,
) -> Result<Json<DiscoverSearch>, ApiError> {
    let kinds = kinds(q.kinds.as_deref())?;
    let wait = Duration::from_millis(u64::from(q.wait_ms.unwrap_or(1500).clamp(100, 10_000)));
    let answer = state.discover.search(&q.q, kinds, q.limit.unwrap_or(20), wait).await.map_err(service_err)?;
    Ok(Json(search_dto(answer)))
}

fn search_dto(a: SearchAnswer) -> DiscoverSearch {
    DiscoverSearch {
        query: a.query,
        hits: a.hits.iter().map(hit_dto).collect(),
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

pub(crate) fn hit_dto(h: &RemoteHit) -> RemoteHitDto {
    use chorus_domain::stream::RemoteRef;
    RemoteHitDto {
        provider: h.provider(),
        kind: h.target.kind(),
        provider_ref: h.target.key(),
        title: h.title.clone(),
        artists: h.artists.clone(),
        album: h.album.clone(),
        duration_ms: h.duration_ms,
        year: h.year,
        thumbnail: h.thumbnail.clone(),
        explicit: h.explicit,
        version: h.version,
        album_type: h.album_type.clone(),
        web_url: match &h.target {
            RemoteRef::Track { stream, .. } => stream.web_url(),
            RemoteRef::Album(_) | RemoteRef::Artist(_) => None,
        },
    }
}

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
        extractor: r.extractor.map(|s| ExtractorStatusDto {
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
        }),
    }
}
