//! The rest of ListenBrainz's API that chorus has an answer to: new releases of the caller's artists,
//! where their listens go, and small questions about the server.

use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use chorus_domain::entity::ReleaseGroup;
use chorus_domain::id::Mbid;
use chorus_domain::time::UnixMs;
use chorus_services::scrobble::now;
use chorus_services::suggestions::AlbumToTry;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::charts::failed;
use crate::listenbrainz::{LbError, Own, OwnLibrary, Scrobbler, number};
use crate::{LbState, to_secs};

pub(crate) fn router() -> Router<Arc<LbState>> {
    Router::new()
        .route("/1/user/{user}/fresh_releases", get(fresh))
        .route("/1/user/{user}/services", get(services))
        .route("/1/playing-now/delete", post(stop_playing))
        .route("/1/search/users", get(users))
        .route("/1/search/users/", get(users))
        .route("/1/latest-import", get(latest_import).post(keep_import))
        .route("/1/status/service-status", get(service_status))
        .route("/1/status/playlist-status", get(playlist_status))
}

/// LB's days of fresh releases, and the most of them.
const DAYS: i64 = 14;
const MAX_DAYS: i64 = 90;
const DAY_MS: i64 = 86_400_000;

#[derive(Debug, Deserialize)]
struct FreshQuery {
    sort: Option<String>,
    past: Option<String>,
    future: Option<String>,
    days: Option<String>,
}

fn is_on(v: Option<&str>) -> bool {
    !v.is_some_and(|v| v.eq_ignore_ascii_case("false"))
}

/// `GET /1/user/{user}/fresh_releases`: the new and announced releases chorus found of the caller's
/// artists. It only reads the kept list; an edition's id isn't in it.
async fn fresh(
    State(state): State<Arc<LbState>>,
    OwnLibrary(d): OwnLibrary,
    Query(q): Query<FreshQuery>,
) -> Result<Response, LbError> {
    let days = number(q.days.as_deref(), "days")?.unwrap_or(DAYS);
    if !(1..=MAX_DAYS).contains(&days) {
        return Err(LbError::bad(format!("days must be between 1 and {MAX_DAYS}.")));
    }
    let (now, svc) = (now(), state.svc().recommend());
    let mut found: Vec<AlbumToTry> = Vec::new();
    if is_on(q.past.as_deref()) {
        found.extend(svc.new_releases(d.user.id, now, usize::MAX).await.map_err(|e| failed(&e))?);
    }
    if is_on(q.future.as_deref()) {
        found.extend(svc.coming_releases(d.user.id, now, usize::MAX).await.map_err(|e| failed(&e))?);
    }
    let (first, last) = (UnixMs(now.0 - days * DAY_MS).date(), UnixMs(now.0 + days * DAY_MS).date());
    found.retain(|a| a.date.as_ref().is_some_and(|on| (&first..=&last).contains(&on)));
    match q.sort.as_deref().unwrap_or("release_date") {
        // How sure LB is: chorus's own order has the artists liked most first.
        "confidence" => {}
        "release_date" => found.sort_by(|a, b| a.date.cmp(&b.date)),
        "artist_credit_name" => found.sort_by_cached_key(|a| a.artist.to_lowercase()),
        "release_name" => found.sort_by_cached_key(|a| a.title.to_lowercase()),
        other => return Err(LbError::bad(format!("Invalid sort: {other}"))),
    }
    let releases: Vec<Value> = found.iter().map(release).collect();
    Ok(axum::Json(json!({ "payload": { "releases": releases, "user_id": d.user.name } })).into_response())
}

fn release(a: &AlbumToTry) -> Value {
    let group = a.at.strip_prefix("musicbrainz:").and_then(|id| Mbid::<ReleaseGroup>::parse(id).ok());
    json!({
        "artist_credit_name": a.artist,
        "artist_mbids": [],
        "release_name": a.title,
        "release_date": a.date,
        "release_group_mbid": group.map(|m| m.to_string()),
        "release_mbid": null,
    })
}

/// `GET /1/user/{user}/services`: where the caller's listens are sent on to.
async fn services(State(state): State<Arc<LbState>>, Own(d): Own) -> Result<Response, LbError> {
    let sinks = state.svc().sinks().user_sink_summaries(d.user.id).await.map_err(|e| failed(&e))?;
    let mut names: Vec<&str> = sinks.iter().filter(|s| s.enabled).map(|s| s.account.protocol.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    Ok(axum::Json(json!({ "user_name": d.user.name, "services": names })).into_response())
}

#[derive(Debug, Default, Deserialize)]
struct StopBody {
    client: Option<String>,
}

/// `POST /1/playing-now/delete`: nothing plays any more, for the named client or for all.
async fn stop_playing(
    State(state): State<Arc<LbState>>,
    Scrobbler(d): Scrobbler,
    body: Bytes,
) -> Result<Response, LbError> {
    let b: StopBody = if body.trim_ascii().is_empty() {
        StopBody::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| LbError::bad("Invalid JSON document submitted."))?
    };
    let client = b.client.as_deref().map(str::trim).filter(|c| !c.is_empty());
    if !state.scrobbles.clear_now_playing(d.user.id, client) {
        return Err(LbError::none("What is playing now was not submitted by this client."));
    }
    Ok(axum::Json(json!({ "status": "ok" })).into_response())
}

#[derive(Debug, Deserialize)]
struct UsersQuery {
    search_term: Option<String>,
}

/// `GET /1/search/users/`: only the caller. Who else is here is nobody's business.
async fn users(Scrobbler(d): Scrobbler, Query(q): Query<UsersQuery>) -> Response {
    let term = q.search_term.unwrap_or_default().trim().to_lowercase();
    let found = !term.is_empty() && d.user.name.to_lowercase().contains(&term);
    let users: Vec<Value> = found.then(|| json!({ "user_name": d.user.name })).into_iter().collect();
    axum::Json(json!({ "users": users })).into_response()
}

#[derive(Debug, Deserialize)]
struct ImportQuery {
    user_name: Option<String>,
}

/// `GET /1/latest-import`: 0, LB's word for "never": chorus's own imports know by themselves what they
/// have.
async fn latest_import(Scrobbler(d): Scrobbler, Query(q): Query<ImportQuery>) -> Result<Response, LbError> {
    if let Some(user) = q.user_name.filter(|u| !u.eq_ignore_ascii_case(&d.user.name)) {
        return Err(LbError::not_found(&user));
    }
    Ok(axum::Json(json!({ "musicbrainz_id": d.user.name, "latest_import": 0 })).into_response())
}

/// `POST /1/latest-import`: refused, so that no importer goes on from a time chorus forgot.
async fn keep_import(Scrobbler(_): Scrobbler) -> LbError {
    LbError::not_offered("chorus keeps no time of the latest import; a listen sent twice is kept once.")
}

/// `GET /1/status/service-status`: a listen is stored as it comes and statistics are counted when asked,
/// so nothing waits and nothing is old. There are no dumps.
async fn service_status(Scrobbler(_): Scrobbler) -> Response {
    let body = json!({
        "dump_age": null,
        "incoming_listen_count": 0,
        "stats": [],
        "stats_age": 0,
        "time": to_secs(now()),
    });
    axum::Json(body).into_response()
}

/// `GET /1/status/playlist-status`: chorus makes none of LB's playlists.
async fn playlist_status(Scrobbler(_): Scrobbler) -> Response {
    axum::Json(json!({ "playlists": [], "time": to_secs(now()) })).into_response()
}
