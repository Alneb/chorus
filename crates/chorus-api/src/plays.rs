//! Scrobbles over the native API (docs/design/SCROBBLES.md): our own clients post raw play
//! events, and read their listens back.
//!
//! * `POST /api/plays`: a batch of events, possibly of many plays (an offline client flushing a
//!   week). Each play is judged by the server (`chorus_domain::listen::judge`); the answer says
//!   what each play is worth so far and which listens this batch created. Resending a batch is
//!   harmless: events are keyed by (play, seq).
//! * `GET /api/listens`: the user's listens, newest first, paged by time.
//!
//! Play events need a **device key**: the device is part of every event (and of the listen's
//! origin). A browser session has no device yet; the web player (M6) will register one.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use chorus_domain::id::{DeviceId, ListenId, RecordingId, TrackId};
use chorus_domain::listen::{EventSeq, OriginKind, PlayEvent, PlayEventKind, PlayId, check_listen_time};
use chorus_domain::scope::ScrobbleScope;
use chorus_domain::time::UnixMs;
use chorus_services::scrobble::ScrobbleError;
use chorus_store::ListenRange;
use serde::{Deserialize, Serialize};
use tracing::warn;
use utoipa::{IntoParams, ToSchema};

use crate::{ApiError, ApiState, Authed, ErrorBody, Principal};

/// Most events one request may carry.
pub const MAX_EVENTS: usize = 10_000;

/// One raw event of one play.
#[derive(Debug, Deserialize, ToSchema)]
pub struct PlayEventIn {
    /// The play (one playthrough of one track), a UUID the client mints when the track starts.
    pub play: String,
    /// The track being played; the same for every event of a play.
    pub track: TrackId,
    /// The client's counter within the play, from 0. Events are ordered by it.
    pub seq: u32,
    /// When it happened, by the client's clock (Unix ms).
    pub at: UnixMs,
    pub event: PlayEventKind,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PlayEventsIn {
    pub events: Vec<PlayEventIn>,
}

/// What one play is worth after this batch.
#[derive(Debug, Serialize, ToSchema)]
pub struct PlayOut {
    pub play: String,
    /// Time actually heard (seeks and pauses excluded, capped by wall time).
    pub heard_ms: u64,
    pub ended: bool,
    /// Listens this play has produced in all (more than one for a looped track).
    pub listens_total: u32,
    /// Listens this batch created.
    pub new_listens: Vec<ListenId>,
    /// Events that were new (the rest had been sent before).
    pub new_events: u32,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PlayEventsOut {
    pub plays: Vec<PlayOut>,
}

fn internal(e: &ScrobbleError) -> ApiError {
    warn!(error = %e, "play events failed");
    ApiError::Internal
}

/// The device a play event must come from.
fn device_of(p: &Principal) -> Result<DeviceId, ApiError> {
    match p {
        Principal::Device(d) => Ok(d.id),
        Principal::Session(_) | Principal::Proxy(_) => Err(ApiError::BadRequest(
            "play events need a device key (`Authorization: Bearer chk_…`), not a browser session",
        )),
    }
}

/// Post raw play events; chorus counts the listens.
#[utoipa::path(post, path = "/api/plays", tag = "scrobbles", request_body = PlayEventsIn,
    security(("device_key" = ["scrobble"])),
    responses((status = 200, body = PlayEventsOut), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody),
              (status = 409, body = ErrorBody)))]
pub async fn post_events(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<PlayEventsIn>,
) -> Result<Json<PlayEventsOut>, ApiError> {
    let device = device_of(&auth.principal)?;
    let user = auth.principal.user().id;
    if body.events.len() > MAX_EVENTS {
        return Err(ApiError::Invalid(format!("at most {MAX_EVENTS} events per request")));
    }
    // Group by play; a play names one track.
    let now = chorus_services::scrobble::now();
    let mut plays: BTreeMap<PlayId, (TrackId, Vec<PlayEvent>)> = BTreeMap::new();
    for e in body.events {
        let play = PlayId::parse(&e.play)
            .ok_or_else(|| ApiError::Invalid(format!("`{}` is not a play id (a UUID)", e.play)))?;
        // A clock can't say 1970 or next year: such a play would make listens dated then.
        check_listen_time(e.at, now)
            .map_err(|why| ApiError::Invalid(format!("event {} of play {}: `at` is {why}", e.seq, e.play)))?;
        let entry = plays.entry(play).or_insert_with(|| (e.track, Vec::new()));
        if entry.0 != e.track {
            return Err(ApiError::Invalid(format!("play {} names two tracks", e.play)));
        }
        entry.1.push(PlayEvent { device, play, seq: EventSeq(e.seq), at: e.at, kind: e.event });
    }
    let mut out = Vec::with_capacity(plays.len());
    for (play, (track, events)) in plays {
        let r = match state.scrobbles.play_events(user, device, play, track, &events).await {
            Ok(r) => r,
            Err(ScrobbleError::UnknownTrack(t)) => {
                return Err(ApiError::Invalid(format!("track {t} is not in the library")));
            }
            Err(ScrobbleError::Refused(why)) => return Err(ApiError::Conflict(why.to_owned())),
            Err(e) => return Err(internal(&e)),
        };
        out.push(PlayOut {
            play: play.uuid().hyphenated().to_string(),
            heard_ms: r.heard,
            ended: r.ended,
            listens_total: r.listens_total,
            new_listens: r.new_listens,
            new_events: r.new_events,
        });
    }
    Ok(Json(PlayEventsOut { plays: out }))
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct ListensQuery {
    /// Only listens strictly before this time (Unix ms); the next page starts at the last `at`.
    pub before: Option<i64>,
    /// At most this many (default 50, at most 1000).
    pub limit: Option<u32>,
}

/// One listen as clients see it.
#[derive(Debug, Serialize, ToSchema)]
pub struct ListenDto {
    pub id: ListenId,
    pub at: UnixMs,
    pub artist: String,
    pub title: String,
    pub release: Option<String>,
    pub origin: OriginKind,
    /// The library recording its text is linked to, if any.
    pub recording: Option<RecordingId>,
    /// Its text key: every listen with this key follows one link (`/api/listens/links/{key}`).
    pub key: String,
}

/// The user's listens, newest first.
#[utoipa::path(get, path = "/api/listens", tag = "scrobbles", params(ListensQuery),
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = [ListenDto]), (status = 403, body = ErrorBody)))]
pub async fn listens(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<ListensQuery>,
) -> Result<Json<Vec<ListenDto>>, ApiError> {
    let range = q.before.map_or(ListenRange::Latest, |b| ListenRange::Before(UnixMs(b)));
    let limit = q.limit.unwrap_or(50).min(1_000);
    let rows = state.store.recent_listens(auth.principal.user().id, range, limit).await.map_err(|e| {
        warn!(error = %e, "reading listens failed");
        ApiError::Internal
    })?;
    Ok(Json(
        rows.into_iter()
            .map(|l| ListenDto {
                id: l.id,
                at: l.at,
                artist: l.text.artist().to_owned(),
                title: l.text.title().to_owned(),
                release: l.text.release().map(str::to_owned),
                origin: l.origin.kind(),
                recording: l.recording,
                key: l.key.as_str().to_owned(),
            })
            .collect(),
    ))
}
