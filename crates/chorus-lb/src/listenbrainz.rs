//! The ListenBrainz API (`/1/`), as clients use it. The contract is LB's core API and JSON docs
//! (listenbrainz.readthedocs.io, `users/api/core` and `users/json`), reimplemented; no code was
//! copied. What chorus matches, and why (SCROBBLES.md §Ingress):
//! * success is `{"status": "ok"}` (Web Scrobbler accepts only that), errors are
//!   `{"code": <status>, "error": "<message>"}` with 400 or 401;
//! * `Authorization: Token <key>`; `validate-token` also takes `?token=` and answers 200 with
//!   `valid: false` for a bad token, like LB;
//! * limits: 1,000 listens per request, 10,240 bytes per listen, `listened_at` ≥ 1033430400;
//! * a whole request is validated before anything is stored: one bad listen refuses the batch.
//!
//! Deliberately lenient where LB is strict (clients differ): numbers may arrive as strings, a
//! `listened_at` on `playing_now` is ignored, malformed MBIDs/ISRCs in `additional_info` are
//! dropped rather than refusing the listen, and the body is read whatever its `Content-Type`.
//!
//! Deliberately stricter: `user/{u}/listens`, `listen-count` and `playing-now` are public on LB; here
//! they need a key of that user (a listening history is private data).

use std::collections::HashMap;
use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, FromRequestParts, Query, RawPathParams, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use chorus_domain::entity::{Artist, Recording, Release};
use chorus_domain::id::{Isrc, Mbid, RecordingId};
use chorus_domain::like::{Feeling, LikeTarget};
use chorus_domain::listen::{ListenOrigin, ListenText, MessyKey, NewListen};
use chorus_domain::time::{DurationMs, UnixMs};
use chorus_services::model::{DeviceRow, ListenRange, SongIds, StoredListen};
use chorus_services::scrobble::{NowPlaying, now};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tracing::warn;

use crate::{KeyRefusal, LbState, MAX_FUTURE_MS, from_secs, scrobbler, to_secs};

/// LB's `MAX_LISTENS_PER_REQUEST`.
pub const MAX_LISTENS_PER_REQUEST: usize = 1_000;
/// LB's `MAX_LISTEN_SIZE` (bytes of one listen's JSON).
pub const MAX_LISTEN_SIZE: usize = 10_240;
/// LB's `MAX_LISTEN_PAYLOAD_SIZE`.
pub const MAX_PAYLOAD_SIZE: usize = 10_240_000;
/// LB's `LISTEN_MINIMUM_TS` (2002-10-01): older timestamps are refused.
pub const LISTEN_MINIMUM_TS: i64 = 1_033_430_400;
/// LB's `DEFAULT_ITEMS_PER_GET` and `MAX_ITEMS_PER_GET`.
pub(crate) const DEFAULT_COUNT: u32 = 25;
pub(crate) const MAX_COUNT: u32 = 1_000;

pub(crate) fn router() -> Router<Arc<LbState>> {
    // Web Scrobbler is given the full `…/1/submit-listens` URL; Pano a base URL. Both spellings,
    // with and without a trailing slash, reach the same handlers.
    Router::new()
        .route("/1/submit-listens", post(submit))
        .route("/1/submit-listens/", post(submit))
        .route("/1/validate-token", get(validate))
        .route("/1/validate-token/", get(validate))
        .route("/1/user/{user}/playing-now", get(playing_now))
        .route("/1/user/{user}/listens", get(listens))
        .route("/1/user/{user}/listen-count", get(listen_count))
        .route("/1/feedback/recording-feedback", post(feedback))
        .route("/1/feedback/user/{user}/get-feedback", get(get_feedback))
        .route("/1/delete-listen", post(delete_listen))
        .route("/1/user/{user}/following", get(following))
        .route("/1/user/{user}/followers", get(followers))
        .layer(DefaultBodyLimit::max(MAX_PAYLOAD_SIZE + 4096))
}

/// An error in LB's shape.
#[derive(Debug)]
pub struct LbError {
    status: StatusCode,
    message: String,
}

impl LbError {
    pub(crate) fn bad(message: impl Into<String>) -> Self {
        Self { status: StatusCode::BAD_REQUEST, message: message.into() }
    }
    fn unauthorized(message: impl Into<String>) -> Self {
        Self { status: StatusCode::UNAUTHORIZED, message: message.into() }
    }
    fn not_found(user: &str) -> Self {
        Self { status: StatusCode::NOT_FOUND, message: format!("Cannot find user: {user}") }
    }
    /// What was asked for isn't there.
    pub(crate) fn none(message: impl Into<String>) -> Self {
        Self { status: StatusCode::NOT_FOUND, message: message.into() }
    }
    pub(crate) fn internal() -> Self {
        Self { status: StatusCode::INTERNAL_SERVER_ERROR, message: "internal error; see the chorus log".into() }
    }
}

impl IntoResponse for LbError {
    fn into_response(self) -> Response {
        (self.status, axum::Json(json!({ "code": self.status.as_u16(), "error": self.message }))).into_response()
    }
}

/// The key from `Authorization: Token <key>` (or `Bearer`, which some scripts send).
fn header_token(headers: &HeaderMap) -> Option<&str> {
    let v = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    let (scheme, key) = v.split_once(' ')?;
    (scheme.eq_ignore_ascii_case("token") || scheme.eq_ignore_ascii_case("bearer")).then(|| key.trim())
}

/// The calling device, or LB's 401.
async fn authorised(state: &LbState, headers: &HeaderMap) -> Result<DeviceRow, LbError> {
    let Some(key) = header_token(headers) else {
        return Err(LbError::unauthorized("You need to provide an Authorization header."));
    };
    match scrobbler(state, key).await {
        Ok(d) => Ok(d),
        Err(KeyRefusal::Unknown) => Err(LbError::unauthorized("Invalid authorization token.")),
        Err(KeyRefusal::NoScope) => {
            Err(LbError::unauthorized("This token may not submit listens (no `scrobble` scope)."))
        }
        Err(KeyRefusal::Internal) => Err(LbError::internal()),
    }
}

#[derive(Debug, Deserialize)]
struct Submission {
    listen_type: Option<String>,
    payload: Option<Vec<Value>>,
}

/// `listen_type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListenType {
    Single,
    PlayingNow,
    Import,
}

impl ListenType {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "single" => Some(Self::Single),
            "playing_now" => Some(Self::PlayingNow),
            "import" => Some(Self::Import),
            _ => None,
        }
    }
}

#[derive(Debug, Deserialize)]
struct SubmitQuery {
    return_msid: Option<String>,
}

/// `POST /1/submit-listens`.
async fn submit(
    State(state): State<Arc<LbState>>,
    Query(q): Query<SubmitQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, LbError> {
    let device = authorised(&state, &headers).await?;
    let sub: Submission =
        serde_json::from_slice(&body).map_err(|_| LbError::bad("Invalid JSON document submitted."))?;
    let kind = sub
        .listen_type
        .as_deref()
        .and_then(ListenType::parse)
        .ok_or_else(|| LbError::bad("JSON document requires a valid listen_type key."))?;
    let payload = sub.payload.ok_or_else(|| LbError::bad("JSON document does not contain a payload."))?;
    match (kind, payload.len()) {
        (_, 0) => return Err(LbError::bad("JSON document does not contain any listens in payload.")),
        (ListenType::Single | ListenType::PlayingNow, n) if n > 1 => {
            return Err(LbError::bad(
                "JSON document contains more than listen for a single/playing_now. It should contain only one.",
            ));
        }
        (ListenType::Import, n) if n > MAX_LISTENS_PER_REQUEST => {
            return Err(LbError::bad(format!(
                "Too many listens. You may not submit more than {MAX_LISTENS_PER_REQUEST} listens at once."
            )));
        }
        _ => {}
    }
    let mut texts = Vec::with_capacity(payload.len());
    for item in &payload {
        texts.push(parse_listen(item, kind)?);
    }
    if kind == ListenType::PlayingNow {
        let (text, _) = texts.swap_remove(0);
        let key = text.key();
        state
            .scrobbles
            .set_now_playing(device.user.id, NowPlaying { text, device: device.id, since: now(), track: None });
        // `return_msid` gives the client an id for the playing track (LB: the MSID).
        let ok = if q.return_msid.as_deref().is_some_and(|v| v.eq_ignore_ascii_case("true")) {
            json!({ "status": "ok", "recording_msid": msid(&key) })
        } else {
            json!({ "status": "ok" })
        };
        return Ok(axum::Json(ok).into_response());
    }
    let listens: Vec<NewListen> = texts
        .into_iter()
        .map(|(text, at)| NewListen {
            user: device.user.id,
            at: at.unwrap_or_else(now),
            text,
            origin: ListenOrigin::External { client: device.id },
            recording: None,
        })
        .collect();
    state.scrobbles.submit(&listens).await.map_err(|e| {
        warn!(error = %e, "storing submitted listens failed");
        LbError::internal()
    })?;
    Ok(axum::Json(json!({ "status": "ok" })).into_response())
}

/// One payload item → its text and start time (none for `playing_now`).
fn parse_listen(item: &Value, kind: ListenType) -> Result<(ListenText, Option<UnixMs>), LbError> {
    let size = serde_json::to_vec(item).map_or(usize::MAX, |b| b.len());
    if size > MAX_LISTEN_SIZE {
        return Err(LbError::bad(format!(
            "JSON document is too large. In aggregate, listens may not be larger than {MAX_LISTEN_SIZE} characters."
        )));
    }
    let obj = item.as_object().ok_or_else(|| LbError::bad("Each listen must be a JSON object."))?;
    let at = match kind {
        ListenType::PlayingNow => None,
        ListenType::Single | ListenType::Import => {
            let ts = obj
                .get("listened_at")
                .and_then(integer)
                .ok_or_else(|| LbError::bad("JSON document must contain the key listened_at at the top level."))?;
            if ts < LISTEN_MINIMUM_TS {
                return Err(LbError::bad(format!(
                    "Value for key listened_at is too low. listened_at timestamp should be greater than {LISTEN_MINIMUM_TS}."
                )));
            }
            let at = from_secs(ts);
            if at.0 > now().0.saturating_add(MAX_FUTURE_MS) {
                return Err(LbError::bad("Value for key listened_at is too far in the future."));
            }
            Some(at)
        }
    };
    let meta = obj
        .get("track_metadata")
        .and_then(Value::as_object)
        .ok_or_else(|| LbError::bad("JSON document does not contain the key track_metadata."))?;
    let s = |k: &str| meta.get(k).and_then(Value::as_str);
    let text = ListenText::new(s("artist_name").unwrap_or(""), s("track_name").unwrap_or(""), s("release_name"))
        .map_err(|e| LbError::bad(format!("{e} (artist_name and track_name are required)")))?;
    let empty = Map::new();
    let info = meta.get("additional_info").and_then(Value::as_object).unwrap_or(&empty);
    Ok((with_additional_info(text, info), at))
}

/// Fill the optional fields from `additional_info`, dropping what doesn't parse.
fn with_additional_info(mut t: ListenText, info: &Map<String, Value>) -> ListenText {
    let s = |k: &str| info.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
    t.recording_mbid = s("recording_mbid").and_then(|v| Mbid::<Recording>::parse(v).ok());
    t.release_mbid = s("release_mbid").and_then(|v| Mbid::<Release>::parse(v).ok());
    t.artist_mbids = info
        .get("artist_mbids")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).filter_map(|v| Mbid::<Artist>::parse(v).ok()).collect())
        .unwrap_or_default();
    t.isrc = s("isrc").and_then(|v| Isrc::parse(v).ok());
    t.track_number = info.get("tracknumber").and_then(integer).and_then(|n| u32::try_from(n).ok());
    t.duration = info
        .get("duration_ms")
        .and_then(integer)
        .or_else(|| info.get("duration").and_then(integer).map(|s| s.saturating_mul(1000)))
        .and_then(|ms| u64::try_from(ms).ok())
        .filter(|ms| *ms > 0)
        .map(DurationMs);
    t.release_artist = chorus_domain::listen::optional("release_artist", s("release_artist_name")).ok().flatten();
    let client = s("submission_client").or_else(|| s("media_player"));
    let version = s("submission_client_version").or_else(|| s("media_player_version"));
    let named = client.map(|c| version.map_or_else(|| c.to_owned(), |v| format!("{c} {v}")));
    t.client = chorus_domain::listen::optional("client", named.as_deref()).ok().flatten();
    t.page = s("origin_url").and_then(chorus_domain::listen::page_url);
    let service = s("music_service_name").or_else(|| s("music_service"));
    t.service = chorus_domain::listen::optional("service", service).ok().flatten();
    t
}

/// An integer sent as a number or as a string of digits. Clients that divide milliseconds send
/// fractions ("245.3" seconds, `1700000000.0`): the whole part is meant.
fn integer(v: &Value) -> Option<i64> {
    let whole = |f: f64| format!("{:.0}", f.trunc()).parse().ok();
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().and_then(whole)),
        Value::String(s) => s.trim().parse().ok().or_else(|| s.trim().parse().ok().and_then(whole)),
        _ => None,
    }
}

/// A MessyKey spelled like an MSID (a UUID): the same 128 bits, hyphenated.
fn msid(key: &MessyKey) -> String {
    let h = key.as_str();
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

/// The key an MSID chorus handed out stands for (the inverse of [`msid`]).
fn key_of_msid(msid: &str) -> Option<MessyKey> {
    MessyKey::from_stored(&msid.trim().replace('-', "").to_ascii_lowercase())
}

#[derive(Debug, Deserialize)]
struct ValidateQuery {
    token: Option<String>,
}

/// `GET /1/validate-token`: 200 either way; `valid` says which.
async fn validate(
    State(state): State<Arc<LbState>>,
    Query(q): Query<ValidateQuery>,
    headers: HeaderMap,
) -> Result<Response, LbError> {
    let Some(key) = header_token(&headers).map(str::to_owned).or(q.token) else {
        return Err(LbError::bad("You need to provide an Authorization token."));
    };
    Ok(match scrobbler(&state, &key).await {
        Ok(d) => axum::Json(json!({ "code": 200, "message": "Token valid.", "valid": true, "user_name": d.user.name })),
        Err(KeyRefusal::Internal) => return Err(LbError::internal()),
        Err(KeyRefusal::Unknown | KeyRefusal::NoScope) => {
            axum::Json(json!({ "code": 200, "message": "Token invalid.", "valid": false }))
        }
    }
    .into_response())
}

/// The caller, who must be the `{user}` of the address (a key reads only its own user's history).
pub(crate) struct Own(pub(crate) DeviceRow);

impl FromRequestParts<Arc<LbState>> for Own {
    type Rejection = LbError;

    async fn from_request_parts(parts: &mut Parts, state: &Arc<LbState>) -> Result<Self, LbError> {
        let named = RawPathParams::from_request_parts(parts, state).await;
        let named = named.map_err(|_| LbError::bad("the address is not readable"))?;
        let user = named.iter().find(|(name, _)| *name == "user").map(|(_, user)| user.to_owned());
        let user = user.ok_or_else(|| LbError::bad("the address names no user"))?;
        let d = authorised(state, &parts.headers).await?;
        if d.user.name.eq_ignore_ascii_case(&user) { Ok(Self(d)) } else { Err(LbError::not_found(&user)) }
    }
}

/// `GET /1/user/{user}/playing-now`.
async fn playing_now(State(state): State<Arc<LbState>>, Own(d): Own) -> Result<Response, LbError> {
    let mut listens = Vec::new();
    if let Some(np) = state.scrobbles.now_playing(d.user.id, now()) {
        let key = np.text.key();
        let links = state.svc().per_user().text_links(d.user.id, &[&key]).await.map_err(|e| {
            warn!(error = %e, "reading what plays now failed");
            LbError::internal()
        })?;
        let song = links.get(key.as_str()).copied();
        let known = known_songs(&state, song).await?;
        listens.push(json!({
            "playing_now": true,
            "recording_msid": msid(&key),
            "track_metadata": track_metadata(&np.text, song, &known),
        }));
    }
    let body = json!({ "payload": { "count": listens.len(), "user_id": d.user.name, "playing_now": true, "listens": listens } });
    Ok(axum::Json(body).into_response())
}

#[derive(Debug, Deserialize)]
struct ListensQuery {
    count: Option<String>,
    min_ts: Option<String>,
    max_ts: Option<String>,
}

/// The query parameter `name` as a whole number.
pub(crate) fn number(value: Option<&str>, name: &str) -> Result<Option<i64>, LbError> {
    let parsed = value.map(|s| s.trim().parse()).transpose();
    parsed.map_err(|_| LbError::bad(format!("{name} must be an integer")))
}

/// `GET /1/user/{user}/listens`: newest first; `max_ts`/`min_ts` exclusive, not both.
async fn listens(
    State(state): State<Arc<LbState>>,
    Own(d): Own,
    Query(q): Query<ListensQuery>,
) -> Result<Response, LbError> {
    let count = number(q.count.as_deref(), "count")?
        .map_or(DEFAULT_COUNT, |c| u32::try_from(c.max(0)).unwrap_or(MAX_COUNT).min(MAX_COUNT));
    let range = match (number(q.max_ts.as_deref(), "max_ts")?, number(q.min_ts.as_deref(), "min_ts")?) {
        (Some(_), Some(_)) => return Err(LbError::bad("You may only specify max_ts or min_ts, not both.")),
        (Some(max), None) => ListenRange::Before(from_secs(max)),
        // Exclusive in whole seconds: a listen at 10.5 s is not "after 10".
        (None, Some(min)) => ListenRange::After(UnixMs(from_secs(min).0.saturating_add(999))),
        (None, None) => ListenRange::Latest,
    };
    let rows = state.svc().per_user().recent_listens(d.user.id, range, count).await.map_err(|e| {
        warn!(error = %e, "reading listens failed");
        LbError::internal()
    })?;
    // Clients page on until they reach the oldest one.
    let span = state.svc().per_user().listen_span(d.user.id).await.map_err(|e| {
        warn!(error = %e, "reading the first and last listen failed");
        LbError::internal()
    })?;
    let known = known_songs(&state, rows.iter().filter_map(|l| l.recording)).await?;
    let listens: Vec<Value> = rows.iter().map(|l| listen_json(l, &d.user.name, &known)).collect();
    let body = json!({ "payload": {
        "count": listens.len(),
        "user_id": d.user.name,
        "latest_listen_ts": span.map(|(_, last)| to_secs(last)),
        "oldest_listen_ts": span.map(|(first, _)| to_secs(first)),
        "listens": listens,
    } });
    Ok(axum::Json(body).into_response())
}

/// `GET /1/user/{user}/listen-count`.
async fn listen_count(State(state): State<Arc<LbState>>, Own(d): Own) -> Result<Response, LbError> {
    let count = state.svc().per_user().listen_count(d.user.id).await.map_err(|e| {
        warn!(error = %e, "counting listens failed");
        LbError::internal()
    })?;
    Ok(axum::Json(json!({ "payload": { "count": count } })).into_response())
}

/// `GET /1/user/{user}/following`: nobody. Accounts here don't follow each other.
async fn following(Own(d): Own) -> Response {
    axum::Json(json!({ "following": [], "user": d.user.name })).into_response()
}

/// `GET /1/user/{user}/followers`: nobody either.
async fn followers(Own(d): Own) -> Response {
    axum::Json(json!({ "followers": [], "user": d.user.name })).into_response()
}

type Known = HashMap<RecordingId, SongIds>;

/// The MusicBrainz ids of all the songs of an answer, in one read.
async fn known_songs(state: &LbState, songs: impl IntoIterator<Item = RecordingId>) -> Result<Known, LbError> {
    let songs: Vec<RecordingId> = songs.into_iter().collect();
    if songs.is_empty() {
        return Ok(Known::new());
    }
    state.svc().ids().song_ids(&songs).await.map_err(|e| {
        warn!(error = %e, "reading the songs' MusicBrainz ids failed");
        LbError::internal()
    })
}

/// LB's read-only `mbid_mapping`: the ids the listen came with, else those of the song it is linked
/// to. Clients make the cover's address of `release_mbid`. `None` when nothing is known.
fn mbid_mapping(t: &ListenText, song: Option<RecordingId>, known: &Known) -> Option<Value> {
    let ids = song.and_then(|s| known.get(&s));
    let release = ids.and_then(|i| i.release(t.release()));
    let mut m = Map::new();
    if let Some(id) = t.recording_mbid.or_else(|| ids?.recording) {
        m.insert("recording_mbid".to_owned(), json!(id.to_string()));
    }
    if let Some(id) = t.release_mbid.or_else(|| release.map(|r| r.mbid)) {
        m.insert("release_mbid".to_owned(), json!(id.to_string()));
        if let Some(group) = release.filter(|r| r.mbid == id).and_then(|r| r.group) {
            m.insert("release_group_mbid".to_owned(), json!(group.to_string()));
        }
    }
    let artists = match ids {
        Some(ids) if t.artist_mbids.is_empty() => &ids.artists,
        _ => &t.artist_mbids,
    };
    if !artists.is_empty() {
        m.insert("artist_mbids".to_owned(), json!(artists.iter().map(ToString::to_string).collect::<Vec<_>>()));
    }
    // chorus's own, beside LB's: which song of the library it is.
    if let Some(song) = song {
        m.insert("chorus_recording_id".to_owned(), json!(song.raw()));
    }
    (!m.is_empty()).then_some(Value::Object(m))
}

fn listen_json(l: &StoredListen, user: &str, known: &Known) -> Value {
    json!({
        "listened_at": to_secs(l.at),
        "inserted_at": to_secs(l.inserted_at),
        "recording_msid": msid(&l.key),
        "user_name": user,
        "track_metadata": track_metadata(&l.text, l.recording, known),
    })
}

fn track_metadata(t: &ListenText, song: Option<RecordingId>, known: &Known) -> Value {
    let mut info = Map::new();
    let mut put = |k: &str, v: Value| {
        info.insert(k.to_owned(), v);
    };
    if let Some(m) = t.recording_mbid {
        put("recording_mbid", json!(m.to_string()));
    }
    if let Some(m) = t.release_mbid {
        put("release_mbid", json!(m.to_string()));
    }
    if !t.artist_mbids.is_empty() {
        put("artist_mbids", json!(t.artist_mbids.iter().map(ToString::to_string).collect::<Vec<_>>()));
    }
    if let Some(i) = &t.isrc {
        put("isrc", json!(i.as_str()));
    }
    if let Some(n) = t.track_number {
        put("tracknumber", json!(n.to_string()));
    }
    if let Some(d) = t.duration {
        put("duration_ms", json!(d.0));
    }
    if let Some(a) = &t.release_artist {
        put("release_artist_name", json!(a));
    }
    if let Some(c) = &t.client {
        put("submission_client", json!(c));
    }
    if let Some(p) = &t.page {
        put("origin_url", json!(p));
    }
    if let Some(s) = &t.service {
        put("music_service_name", json!(s));
    }
    let mut meta = json!({ "artist_name": t.artist(), "track_name": t.title(), "additional_info": info });
    if let Some(r) = t.release() {
        meta["release_name"] = json!(r);
    }
    if let Some(mapping) = mbid_mapping(t, song, known) {
        meta["mbid_mapping"] = mapping;
    }
    meta
}

// ───────────────────────────── feedback and deletes ─────────────────────────────

#[derive(Debug, Deserialize)]
struct FeedbackBody {
    recording_mbid: Option<String>,
    recording_msid: Option<String>,
    score: Option<Value>,
}

fn internal_from(e: &chorus_services::scrobble::ScrobbleError) -> LbError {
    warn!(error = %e, "ListenBrainz feedback/delete failed");
    LbError::internal()
}

/// `POST /1/feedback/recording-feedback`: `score` 1 love, -1 hate, 0 remove, for a
/// `recording_mbid` or a `recording_msid` (one chorus gave out: a listen's or `playing_now`'s
/// key). Stored as a like and mirrored to the user's ListenBrainz and Last.fm.
async fn feedback(State(state): State<Arc<LbState>>, headers: HeaderMap, body: Bytes) -> Result<Response, LbError> {
    let device = authorised(&state, &headers).await?;
    let b: FeedbackBody =
        serde_json::from_slice(&body).map_err(|_| LbError::bad("Invalid JSON document submitted."))?;
    let score = b.score.as_ref().and_then(integer).ok_or_else(|| LbError::bad("JSON document requires a score."))?;
    let wish = Feeling::from_lb_score(score).map_err(|e| LbError::bad(e.to_string()))?;
    let user = device.user.id;
    let target = if let Some(m) = b.recording_mbid.as_deref().filter(|m| !m.trim().is_empty()) {
        LikeTarget::Mbid(Mbid::parse(m.trim()).map_err(|_| LbError::bad("recording_mbid is not a valid UUID."))?)
    } else if let Some(m) = b.recording_msid.as_deref() {
        let key = key_of_msid(m).ok_or_else(|| LbError::bad("recording_msid is not a valid UUID."))?;
        let text = state.scrobbles.text_for_key(user, &key).await.map_err(|e| internal_from(&e))?;
        LikeTarget::Text(Box::new(text.ok_or_else(|| {
            LbError::bad("chorus knows no listen with this recording_msid; send the recording_mbid instead.")
        })?))
    } else {
        return Err(LbError::bad("JSON document must contain either recording_msid or recording_mbid."));
    };
    state.scrobbles.set_like(user, target, wish).await.map_err(|e| internal_from(&e))?;
    Ok(axum::Json(json!({ "status": "ok" })).into_response())
}

#[derive(Debug, Deserialize)]
struct GetFeedbackQuery {
    score: Option<String>,
    count: Option<String>,
    offset: Option<String>,
    /// `true`: each with its `track_metadata`.
    metadata: Option<String>,
}

/// `GET /1/feedback/user/{user}/get-feedback`: the user's likes, newest first (LB's shape;
/// a key of that user only, like the listens).
async fn get_feedback(
    State(state): State<Arc<LbState>>,
    Own(d): Own,
    Query(q): Query<GetFeedbackQuery>,
) -> Result<Response, LbError> {
    let only = number(q.score.as_deref(), "score")?
        .map(|s| Feeling::from_lb_score(s).map_err(|e| LbError::bad(e.to_string())))
        .transpose()?
        .flatten();
    let count = usize::try_from(
        number(q.count.as_deref(), "count")?.unwrap_or(i64::from(DEFAULT_COUNT)).clamp(0, i64::from(MAX_COUNT)),
    )
    .unwrap_or(0);
    let offset = usize::try_from(number(q.offset.as_deref(), "offset")?.unwrap_or(0).max(0)).unwrap_or(0);
    let likes = state.svc().per_user().likes(d.user.id, 100_000).await.map_err(|e| {
        warn!(error = %e, "reading likes failed");
        LbError::internal()
    })?;
    let matching: Vec<_> = likes.into_iter().filter(|l| only.is_none_or(|f| l.feeling == f)).collect();
    let shown = matching.iter().skip(offset).take(count);
    let known = known_songs(&state, shown.clone().filter_map(|l| l.recording)).await?;
    let with_names = q.metadata.as_deref().is_some_and(|v| v.eq_ignore_ascii_case("true"));
    let page: Vec<Value> = shown
        .map(|l| {
            let names = l.artist.as_deref().zip(l.title.as_deref());
            let key = names.map(|(a, t)| MessyKey::of(a, t, l.release.as_deref()));
            let mbid = l.recording_mbid.or_else(|| known.get(&l.recording?)?.recording);
            let mut item = json!({
                "created": to_secs(l.updated_at),
                "recording_mbid": mbid.map(|m| m.to_string()),
                "recording_msid": key.as_ref().map(msid),
                "score": Feeling::lb_score(Some(l.feeling)),
                "user_id": d.user.name,
            });
            // LB's shape: null for one loved by its id alone, whose names nobody here knows.
            if with_names {
                let text = names.and_then(|(a, t)| ListenText::new(a, t, l.release.as_deref()).ok());
                item["track_metadata"] = text.map_or(Value::Null, |mut text| {
                    text.recording_mbid = mbid;
                    track_metadata(&text, l.recording, &known)
                });
            }
            item
        })
        .collect();
    Ok(axum::Json(json!({ "feedback": page, "count": page.len(), "offset": offset, "total_count": matching.len() }))
        .into_response())
}

#[derive(Debug, Deserialize)]
struct DeleteBody {
    listened_at: Option<Value>,
    recording_msid: Option<String>,
}

/// `POST /1/delete-listen`: `listened_at` (seconds) and `recording_msid` (the key chorus gave
/// out). Deleted here at once; ListenBrainz is asked too if it had the listen. Answers ok when
/// there is no such listen (LB doesn't check either), so a retried delete is harmless.
async fn delete_listen(
    State(state): State<Arc<LbState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, LbError> {
    let device = authorised(&state, &headers).await?;
    let b: DeleteBody = serde_json::from_slice(&body).map_err(|_| LbError::bad("Invalid JSON document submitted."))?;
    let at = b.listened_at.as_ref().and_then(integer).ok_or_else(|| LbError::bad("listened_at is required."))?;
    let key = b
        .recording_msid
        .as_deref()
        .and_then(key_of_msid)
        .ok_or_else(|| LbError::bad("recording_msid is required and must be a UUID."))?;
    let user = device.user.id;
    let found = state.svc().per_user().listen_at_second(user, at, &key).await.map_err(|e| {
        warn!(error = %e, "finding the listen to delete failed");
        LbError::internal()
    })?;
    if let Some(id) = found {
        state.scrobbles.delete_listen(user, id).await.map_err(|e| internal_from(&e))?;
    }
    Ok(axum::Json(json!({ "status": "ok" })).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_may_be_strings_and_msids_look_like_uuids() {
        assert_eq!(integer(&json!("1700000000")), Some(1_700_000_000));
        assert_eq!(integer(&json!(12)), Some(12));
        assert_eq!(integer(&json!("x")), None);
        assert_eq!(integer(&json!(1_700_000_000.0)), Some(1_700_000_000));
        assert_eq!((integer(&json!(245.9)), integer(&json!("245.9"))), (Some(245), Some(245)));
        assert_eq!((integer(&json!(1e30)), integer(&json!("inf"))), (None, None));
        let k = MessyKey::of("a", "b", None);
        let m = msid(&k);
        assert_eq!((m.len(), m.matches('-').count()), (36, 4));
        assert_eq!(m.replace('-', ""), k.as_str());
    }

    #[test]
    fn additional_info_is_taken_leniently() {
        let info = json!({
            "recording_mbid": "not-a-uuid", "release_mbid": "f5093c06-23e3-404f-aeaa-40f72885ee3a",
            "isrc": "GB-AYE-06-01498", "tracknumber": "3", "duration": 245, "submission_client": "Web Scrobbler",
            "submission_client_version": "3.9", "release_artist_name": "Burial",
            "origin_url": "https://www.youtube.com/watch?v=4IJI6soiQhI", "music_service": "youtube.com"
        });
        let t = with_additional_info(ListenText::new("Burial", "Archangel", None).unwrap(), info.as_object().unwrap());
        assert_eq!(t.recording_mbid, None);
        assert!(t.release_mbid.is_some());
        assert_eq!(t.isrc.as_ref().map(Isrc::as_str), Some("GBAYE0601498"));
        assert_eq!((t.track_number, t.duration), (Some(3), Some(DurationMs(245_000))));
        assert_eq!(t.client.as_deref(), Some("Web Scrobbler 3.9"));
        assert_eq!(t.release_artist.as_deref(), Some("Burial"));
        assert_eq!(t.page.as_deref(), Some("https://www.youtube.com/watch?v=4IJI6soiQhI"));
        assert_eq!(t.service.as_deref(), Some("youtube.com"));
    }
}
