//! Scrobbles over the native API (docs/design/SCROBBLES.md): our own clients post raw play
//! events, and read their listens back.
//!
//! * `POST /api/plays`: a batch of events, possibly of many plays (an offline client flushing a
//!   week). Each play is judged by the server (`chorus_domain::listen::judge`); the answer says
//!   what each play is worth so far and which listens this batch created. Resending a batch is
//!   harmless: events are keyed by (play, seq).
//! * `GET /api/listens`: the user's listens, newest first, paged by time; or all of them in another order.
//!
//! The device is part of every event (and of the listen's origin): the key's device, or for a
//! browser session the user's one "Web browser" device.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::extract::Json;
use crate::extract::Query;
use axum::extract::State;
use chorus_domain::id::{DeviceId, TrackUid};
use chorus_domain::listen::{EventSeq, PlayEvent, PlayEventKind, PlayId, check_listen_time};
use chorus_domain::scope::ScrobbleScope;
use chorus_domain::time::UnixMs;
use chorus_services::model::{ListenOrder, ListenRange};
use chorus_services::scrobble::{NowPlaying, ScrobbleError};
use chorus_wire::plays::{
    ListenDelivery, ListenDto, NowOut, PlayEventsIn, PlayEventsOut, PlayOut, PlayedFrom, PlayingNow,
};
use chorus_wire::song::SongIs;
use serde::Deserialize;
use tracing::warn;
use utoipa::{IntoParams, ToSchema};

use crate::found::{resolve, uid_map};
use crate::library::track_dto;
use crate::media::Urls;
use crate::service_call::service_err;
use crate::song::Songs;
use crate::{ApiError, ApiState, Authed, ErrorBody, Principal};

/// Most events one request may carry.
pub const MAX_EVENTS: usize = 10_000;

fn internal(e: &ScrobbleError) -> ApiError {
    warn!(error = %e, "play events failed");
    ApiError::Internal
}

/// The device the events count under.
async fn device_of(state: &ApiState, p: &Principal) -> Result<DeviceId, ApiError> {
    match p {
        Principal::Device(d) => Ok(d.id),
        Principal::Session(_) | Principal::Proxy(_) => {
            state.svc().accounts().browser_device(p.user().id).await.map_err(crate::service_call::service_err)
        }
    }
}

/// A client's clock this close to ours is right: the way here takes time too.
const CLOCK_SLACK_MS: i64 = 60_000;

/// How far ahead of ours a client's clock is; 0 when it is right.
const fn clock_off(theirs: UnixMs, ours: UnixMs) -> i64 {
    let off = theirs.0.saturating_sub(ours.0);
    if off.saturating_abs() > CLOCK_SLACK_MS { off } else { 0 }
}

/// A play that began this long ago at most is playing now, not a phone's telling of its day without the server.
const JUST_BEGUN_MS: i64 = 10 * 60 * 1000;

fn just_begun(events: &[PlayEvent], now: UnixMs) -> bool {
    let begins = |e: &PlayEvent| matches!(e.kind, PlayEventKind::Started { .. });
    events.iter().any(|e| begins(e) && now.0.saturating_sub(e.at.0) < JUST_BEGUN_MS)
}

/// Have the album of a song that begins looked up, if it is due. Some apps fetch their streams themselves, and a radio's
/// songs come from no search, so this is where the server hears of them, whatever plays them.
async fn learn(state: &ApiState, track: chorus_domain::id::TrackId) {
    let Some(metadata) = &state.ports.metadata else { return };
    match state.svc().library().track(track).await {
        Ok(Some(row)) => metadata.learn_soon(row.album_id),
        Ok(None) => {}
        Err(e) => warn!(error = %e, "the album of what plays couldn't be read"),
    }
}

/// Post raw play events; chorus counts the listens.
#[utoipa::path(post, path = "/api/plays", tag = "scrobbles", request_body = PlayEventsIn,
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = PlayEventsOut), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody),
              (status = 409, body = ErrorBody)))]
pub async fn post_events(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<PlayEventsIn>,
) -> Result<Json<PlayEventsOut>, ApiError> {
    let device = device_of(&state, &auth.principal).await?;
    let user = auth.principal.user().id;
    if body.events.len() > MAX_EVENTS {
        return Err(ApiError::Invalid(format!("at most {MAX_EVENTS} events per request")));
    }
    // Group by play; a play names one track.
    let now = chorus_services::scrobble::now();
    let mut plays: BTreeMap<PlayId, (TrackUid, Vec<PlayEvent>)> = BTreeMap::new();
    let off = body.sent_at.map_or(0, |theirs| clock_off(theirs, now));
    for mut e in body.events {
        e.at.0 = e.at.0.saturating_sub(off);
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
    for (play, (uid, events)) in plays {
        // A track merged since the client queued it counts for the survivor.
        let Some(track) = resolve(&state, uid).await?.id() else {
            return Err(ApiError::Invalid(format!("track {uid} is not in the library")));
        };
        let r = match state.scrobbles.play_events(user, device, play, track, &events).await {
            Ok(r) => r,
            Err(ScrobbleError::UnknownTrack(_)) => {
                return Err(ApiError::Invalid(format!("track {uid} is not in the library")));
            }
            Err(ScrobbleError::Refused(why)) => return Err(ApiError::Conflict(why.to_owned())),
            Err(e) => return Err(internal(&e)),
        };
        if r.new_events > 0 && just_begun(&events, now) {
            learn(&state, track).await;
        }
        let mut new_listens = Vec::with_capacity(r.new_listens.len());
        for id in r.new_listens {
            new_listens.push(
                state
                    .svc()
                    .ids()
                    .uid_of(id)
                    .await
                    .map_err(crate::service_call::service_err)?
                    .ok_or(ApiError::Internal)?,
            );
        }
        out.push(PlayOut {
            play: play.uuid().hyphenated().to_string(),
            heard_ms: r.heard,
            ended: r.ended,
            listens_total: r.listens_total,
            new_listens,
            new_events: r.new_events,
        });
    }
    if out.iter().any(|p| p.ended && p.new_events > 0) {
        crate::radio::follow(&state, user, chorus_services::radio::Look::Happened);
    }
    Ok(Json(PlayEventsOut { plays: out }))
}

/// What all the listens can be sorted by.
#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ListenSort {
    /// The newest first.
    Time,
    Title,
    Artist,
    Album,
    /// The shortest first.
    Length,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListensQuery {
    /// Only those whose title, artist or album has every one of these words, whatever their case and
    /// accents; words in "quotes" stand together. Excludes `order`.
    pub q: Option<String>,
    /// Only listens strictly before this time (Unix ms); the next page starts at the last `at`.
    pub before: Option<i64>,
    /// At most this many (default 50, at most 1000).
    pub limit: Option<u32>,
    /// All of them in this order, page by page with `offset`; excludes `before`.
    #[param(inline)]
    pub order: Option<ListenSort>,
    /// The order turned round.
    #[serde(default)]
    pub reversed: bool,
    #[serde(default)]
    pub offset: u32,
}

/// What the user is playing now, on whichever client reports it.
#[utoipa::path(get, path = "/api/listens/now", tag = "scrobbles",
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = NowOut), (status = 403, body = ErrorBody)))]
pub async fn playing_now(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<NowOut>, ApiError> {
    let user = auth.principal.user().id;
    let Some(np) = state.scrobbles.now_playing(user, chorus_services::scrobble::now()) else {
        return Ok(Json(NowOut::default()));
    };
    // An app that says it is paused, or stopped, plays nothing now, whatever it last started.
    let apps = state.scrobbles.apps(user);
    if apps.iter().any(|a| a.device == np.device && a.paused && Some(a.track) == np.track) {
        return Ok(Json(NowOut::default()));
    }
    let devices = state.svc().accounts().devices_of(user).await.map_err(crate::service_call::service_err)?;
    let song = song_playing(&state, &auth.principal, &np).await?;
    Ok(Json(NowOut {
        playing: Some(PlayingNow {
            song,
            artist: np.text.artist().to_owned(),
            title: np.text.title().to_owned(),
            release: np.text.release().map(str::to_owned),
            since: np.since,
            device: devices.into_iter().find(|d| d.id == np.device).map(|d| d.name),
        }),
    }))
}

/// Which song a report of what plays is: the track it named, else what its text is known as, as for a listen.
async fn song_playing(state: &ApiState, caller: &Principal, np: &NowPlaying) -> Result<SongIs, ApiError> {
    let urls = Urls::for_principal(caller);
    if let Some(id) = np.track
        && let Some(t) = state.svc().library().track(id).await.map_err(service_err)?
    {
        return Ok(SongIs::Sure { track: Box::new(track_dto(state, &urls, &t)) });
    }
    let (user, key) = (caller.user().id, np.text.key());
    let keys = [&key];
    let svc = state.svc();
    let linked = svc.per_user().text_links(user, &keys).await.map_err(service_err)?.remove(key.as_str());
    let guess = svc.per_user().text_guesses(user, &keys).await.map_err(service_err)?.remove(key.as_str());
    let lookup = svc.per_user().text_lookups(user, &keys).await.map_err(service_err)?.remove(key.as_str());
    let songs = Songs::of(state, &urls, linked.into_iter().chain(guess.as_ref().map(|g| g.recording))).await?;
    Ok(songs.is(linked, guess.as_ref(), lookup))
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
    let (user, limit) = (auth.principal.user().id, q.limit.unwrap_or(50).min(1_000));
    let words = q.q.as_deref().map(str::trim).filter(|w| !w.is_empty());
    let rows = match (q.order, q.before, words) {
        (Some(_), _, Some(_)) => {
            return Err(ApiError::BadRequest("`q` answers the newest first, without `order`"));
        }
        (Some(_), Some(_), None) => return Err(ApiError::BadRequest("`order` pages with `offset`, not with `before`")),
        (Some(order), None, None) => {
            let order = match order {
                ListenSort::Time => ListenOrder::Time,
                ListenSort::Title => ListenOrder::Title,
                ListenSort::Artist => ListenOrder::Artist,
                ListenSort::Album => ListenOrder::Album,
                ListenSort::Length => ListenOrder::Length,
            };
            state.svc().per_user().listens_by(user, (order, q.reversed), q.offset, limit).await
        }
        (None, before, Some(words)) => {
            state.svc().per_user().listens_found(user, words, before.map(UnixMs), limit).await
        }
        (None, before, None) => {
            let range = before.map_or(ListenRange::Latest, |b| ListenRange::Before(UnixMs(b)));
            state.svc().per_user().recent_listens(user, range, limit).await
        }
    }
    .map_err(|e| {
        warn!(error = %e, "reading listens failed");
        ApiError::Internal
    })?;
    let ids: Vec<_> = rows.iter().map(|l| l.id).collect();
    let mut sent: HashMap<_, Vec<ListenDelivery>> = HashMap::new();
    for d in state.svc().per_user().listen_deliveries(&ids).await.map_err(crate::service_call::service_err)? {
        let dto = ListenDelivery { service: d.protocol, state: d.state, next_at: d.next_at, reason: d.reason };
        sent.entry(d.listen).or_default().push(dto);
    }
    let recordings: Vec<_> = rows.iter().filter_map(|l| l.recording).collect();
    let uids = uid_map(&state, &recordings).await?;
    let open: Vec<_> = rows.iter().filter(|l| l.recording.is_none()).map(|l| &l.key).collect();
    let lookups = state.svc().per_user().text_lookups(user, &open).await.map_err(service_err)?;
    let guesses = state.svc().per_user().text_guesses(user, &open).await.map_err(service_err)?;
    let urls = Urls::for_principal(&auth.principal);
    let songs =
        Songs::of(&state, &urls, recordings.iter().copied().chain(guesses.values().map(|g| g.recording))).await?;
    Ok(Json(
        rows.into_iter()
            .map(|l| ListenDto {
                song: songs.is(l.recording, guesses.get(l.key.as_str()), lookups.get(l.key.as_str()).copied()),
                id: l.uid,
                at: l.at,
                artist: l.text.artist().to_owned(),
                title: l.text.title().to_owned(),
                release: l.text.release().map(str::to_owned),
                origin: l.origin.kind(),
                recording: l.recording.and_then(|r| uids.get(&r).copied()),
                key: l.key.as_str().to_owned(),
                deliveries: sent.remove(&l.id).unwrap_or_default(),
                device: l.device,
                ended: l.play.and_then(|p| p.ended),
                heard_ms: l.play.map(|p| p.heard.0),
                played_from: l.play.and_then(|p| p.from).map(|streamed| PlayedFrom { streamed }),
                page: l.text.page,
                service: l.text.service,
            })
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use chorus_domain::time::Position;

    use super::*;

    #[test]
    fn only_a_play_that_begins_now_has_its_album_looked_up() {
        let now = UnixMs(1_800_000_000_000);
        let event = |ago: i64, kind| PlayEvent {
            device: DeviceId::from_raw(1),
            play: PlayId::parse("0b0e7a4e-1f6e-4b0c-9a53-0d3f5c1f2a77").unwrap(),
            seq: EventSeq(0),
            at: UnixMs(now.0 - ago),
            kind,
        };
        let started = PlayEventKind::Started { at: Position(0) };
        assert!(just_begun(&[event(3_000, started)], now));
        assert!(!just_begun(&[event(JUST_BEGUN_MS, started)], now), "told of later, by a phone that was away");
        assert!(!just_begun(&[event(0, PlayEventKind::Paused { at: Position(9) })], now));
    }
}
