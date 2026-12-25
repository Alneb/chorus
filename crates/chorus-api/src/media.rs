//! Streams and pictures behind signed URLs: making the URLs, checking them, and answering them
//! (API.md, "Signed URLs"). No headers are needed, so any player can fetch them.

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chorus_auth::{Signer, SignerTag, picture_expiry, signed_path, verify_signature};
use chorus_domain::entity::{Playlist, Release};
use chorus_domain::id::{CopyUid, PlaylistUid, ReleaseUid, TrackUid, Uid, UserId};
use chorus_domain::scope::{Scope, StreamScope};
use chorus_domain::time::UnixMs;
use chorus_services::art::marks::Shows;
use chorus_services::playback::{self, PlaybackError, StreamWish};
use chorus_services::stream_status::{Phase, Viewer};
use chorus_wire::streams::{StreamActivityDto, StreamPhaseDto, StreamsDto};
use serde::Deserialize;
use tracing::warn;
use utoipa::IntoParams;

use crate::extract::{Json, Path, Query};
use crate::found::{self, live};
use crate::guests;
use crate::library::store_err;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody, Open, Principal, now_ms};
use chorus_services::model::UserRow;

/// Stream URLs live this long. Long enough for a queue of albums, short enough that a leaked URL
/// (a shared link, a log) stops working soon.
pub const URL_TTL_MS: i64 = 6 * 3600 * 1000;

/// What a signed URL gives: its path prefix and its lifetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SignedKind {
    Stream,
    CopyStream,
    Cover,
    PlaylistCover,
    ArtistImage,
}

impl SignedKind {
    pub(crate) const fn prefix(self) -> &'static str {
        match self {
            Self::Stream => "stream",
            Self::CopyStream => "stream/copies",
            Self::Cover => "cover",
            Self::PlaylistCover => "cover/playlist",
            Self::ArtistImage => "artist-image",
        }
    }

    /// The signed resource: the URL's path without its leading `/`.
    pub(crate) fn resource(self, id: impl std::fmt::Display) -> String {
        format!("{}/{id}", self.prefix())
    }

    /// When a URL signed `now` expires. Streams: exactly [`URL_TTL_MS`] on. Pictures: [`picture_expiry`].
    pub(crate) const fn expiry(self, now: UnixMs) -> UnixMs {
        match self {
            Self::Stream | Self::CopyStream => UnixMs(now.0 + URL_TTL_MS),
            Self::Cover | Self::PlaylistCover | Self::ArtistImage => picture_expiry(now),
        }
    }
}

/// Signs URLs for one caller.
pub(crate) struct Urls {
    signer: Option<Signer>,
    guest: Option<UserId>,
    now: UnixMs,
}

impl Urls {
    /// Reached by an operation the caller's account is open to ([`crate::Authed`], or [`crate::Open`] for
    /// guests), so only the credential's `stream` is asked.
    pub(crate) fn for_principal(p: &Principal) -> Self {
        let signer = p.holds(Scope::Stream).then(|| match p {
            Principal::Device(d) => Signer::device(d),
            Principal::Session(u) | Principal::Proxy(u) => Signer::user(u),
        });
        Self { signer, guest: guests::guest(p), now: UnixMs(now_ms()) }
    }

    /// The caller, when they are a guest: shown only what they reached ([`guests::tracks_for`]).
    pub(crate) const fn guest(&self) -> Option<UserId> {
        self.guest
    }

    /// `None` as well for what a guest may not open ([`check_signed`] refuses it too), and for the cover of an
    /// edition that has none. A cover's `v` is another one when the picture is.
    pub(crate) fn signed<T>(&self, state: &ApiState, kind: SignedKind, id: Uid<T>) -> Option<String> {
        if self.guest.is_some() && !matches!(kind, SignedKind::Stream) {
            return None;
        }
        let signer = self.signer.as_ref()?;
        let shows = if kind == SignedKind::Cover { state.art.shows(id.cast()) } else { Shows::Unknown };
        let mark = match shows {
            Shows::Nothing => return None,
            Shows::Unknown => String::new(),
            Shows::Picture(mark) => format!("&v={mark}"),
        };
        Some(signed_path(&state.key, &kind.resource(id), signer, kind.expiry(self.now)) + &mark)
    }
}

/// The signature part of a signed URL, plus optional transcode wishes. Without `format` and
/// `max_kbps`, the listener's stream quality decides (SETTINGS.md §Playback quality). Clients don't build
/// these: they use `stream_url` / `cover_url` as given and may append the wishes.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct Signed {
    /// Signer (`d<device>` or `u<user>`).
    s: String,
    /// Expiry, Unix ms.
    exp: i64,
    sig: String,
    /// Transcode to this format (`opus` default when transcoding, `mp3` on request).
    format: Option<String>,
    max_kbps: Option<u32>,
    /// Start this many seconds in (transcodes only).
    offset: Option<u32>,
    /// The network the client is on (`wifi`, `mobile`): which of the user's copy rules apply.
    /// Left out: `any`, only the rules for every network.
    network: Option<chorus_domain::copy_rule::Network>,
    /// Covers only: a thumbnail whose longest side is at least this many pixels (rounded up to
    /// 64, 128, 256, 512 or 1024; larger, or left out: the original).
    pub(crate) size: Option<u32>,
}

/// Whom a signed URL was signed for.
pub(crate) struct SignedFor {
    /// Themselves, or the device's owner.
    user: UserId,
    device: Option<chorus_domain::id::DeviceId>,
    guest: bool,
}

/// Who the signed address `uri` says it was signed for, unchecked. `None`: it is none.
pub(crate) async fn signer_of(state: &ApiState, uri: &axum::http::Uri) -> Result<Option<UserId>, ApiError> {
    if uri.path().starts_with("/api/") {
        return Ok(None);
    }
    let tag = uri.query().into_iter().flat_map(|q| q.split('&')).find_map(|p| p.strip_prefix("s="));
    Ok(match tag.and_then(SignerTag::parse) {
        Some(SignerTag::User(user)) => Some(user),
        Some(SignerTag::Device(id)) => {
            state.svc().accounts().device(id).await.map_err(|e| store_err(&e))?.map(|d| d.user.id)
        }
        None => None,
    })
}

/// Check a signed URL against the store's *current* state of its signer: a revoked device, one
/// that lost the `stream` scope, or a user logged out everywhere is refused even before expiry.
pub(crate) async fn check_signed(
    state: &ApiState,
    kind: SignedKind,
    id: impl std::fmt::Display,
    q: &Signed,
) -> Result<SignedFor, ApiError> {
    let resource = &kind.resource(id);
    // A guest hears streams, and is shown only the provider's pictures (design/GUESTS.md).
    let closed_to = |u: &UserRow| u.standing.is_guest() && !matches!(kind, SignedKind::Stream);
    let (signer, device, user, guest) = match SignerTag::parse(&q.s).ok_or(ApiError::Unauthenticated)? {
        SignerTag::Device(id) => {
            let d =
                state.svc().accounts().device(id).await.map_err(|e| store_err(&e))?.ok_or(ApiError::Unauthenticated)?;
            if !d.carries(Scope::Stream) || d.user.disabled || closed_to(&d.user) {
                return Err(ApiError::Unauthenticated);
            }
            let (user, guest) = (d.user.id, d.user.standing.is_guest());
            (Signer::device(&d), Some(d), user, guest)
        }
        SignerTag::User(id) => {
            // The user's current generation: "log out everywhere" (or deleting the user) kills it.
            let u = state
                .svc()
                .accounts()
                .user_by_id(id)
                .await
                .map_err(|e| store_err(&e))?
                .ok_or(ApiError::Unauthenticated)?;
            if u.disabled || closed_to(&u) {
                return Err(ApiError::Unauthenticated);
            }
            (Signer::user(&u), None, u.id, u.standing.is_guest())
        }
    };
    if !verify_signature(&state.key, resource, &signer, UnixMs(q.exp), &q.sig, UnixMs(now_ms())) {
        return Err(ApiError::Unauthenticated);
    }
    // A Cast receiver or car playing a device's URL is that device in use.
    let device_id = device.as_ref().map(|d| d.id);
    if let Some(d) = device {
        state.svc().accounts().note_device_seen(&d).await;
    }
    Ok(SignedFor { user, device: device_id, guest })
}

/// `GET /stream/{track}?s&exp&sig[&format&max_kbps&offset]`: no headers needed.
#[utoipa::path(get, path = "/stream/{id}", tag = "media", params(("id" = TrackUid, Path), Signed), security(()),
    responses((status = 200, description = "the audio (original or transcoded); `Range` supported", content_type = "audio/*"),
        (status = 206, description = "a byte range"), (status = 401, body = ErrorBody, description = "bad, expired or revoked signature")))]
pub async fn stream(
    State(state): State<Arc<ApiState>>,
    Path(uid): Path<TrackUid>,
    Query(q): Query<Signed>,
    mut req: Request,
) -> Response {
    let SignedFor { user, device, guest } = match check_signed(&state, SignedKind::Stream, uid, &q).await {
        Ok(who) => who,
        Err(e) => return e.into_response(),
    };
    // Signed for this uuid: a merge since then plays the survivor.
    let track = match live(&state, uid).await {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    let (library, wish) = (state.svc().library(), q.wish(device));
    if !guest {
        return respond(library.plan_stream(state.media(), track, Some(user), wish).await, "track", req).await;
    }
    let planned = library.plan_for_guest(state.media(), track, user, wish).await;
    // When the bytes came here, or that they were here already, is about the library, or somebody else's listening.
    for asks in [header::IF_MODIFIED_SINCE, header::IF_UNMODIFIED_SINCE, header::IF_NONE_MATCH, header::IF_MATCH] {
        req.headers_mut().remove(asks);
    }
    let mut answer = respond(planned, "track", req).await;
    for tells in [header::LAST_MODIFIED, header::ETAG] {
        answer.headers_mut().remove(tells);
    }
    // Past the end, a file and a stream say so in different headers.
    if answer.status() == StatusCode::RANGE_NOT_SATISFIABLE {
        for tells in [header::CONTENT_TYPE, header::ACCEPT_RANGES] {
            answer.headers_mut().remove(tells);
        }
    }
    // Nor does a browser keep the song.
    answer.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    answer
}

/// `GET /api/streams`: what the caller's streams are doing now — resolving at their provider,
/// fetching their bytes, or why they failed. An administrator sees everybody's, their own first.
/// The event socket pushes the same to the listener as it changes.
#[utoipa::path(get, path = "/api/streams", tag = "media", operation_id = "streams",
    security(("device_key" = ["stream"]), ("session" = [])),
    responses((status = 200, body = StreamsDto), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn streams(
    auth: Open<StreamScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<StreamsDto>, ApiError> {
    let me = auth.principal.user().id;
    let viewer = if auth.principal.allows(Scope::Admin) { Viewer::Admin(me) } else { Viewer::User(me) };
    Ok(Json(StreamsDto { items: stream_activities(&state, viewer).await? }))
}

/// `GET /api/library/albums/{id}/archive`: the original files of an album in one ZIP, made while it is sent
/// (no `Range`, no length). Songs that only stream are left out.
#[utoipa::path(get, path = "/api/library/albums/{id}/archive", tag = "media", params(("id" = ReleaseUid, Path)),
    security(("device_key" = ["stream"]), ("session" = [])),
    responses((status = 200, description = "the archive", content_type = "application/zip"),
        (status = 404, body = ErrorBody, description = "no such album, or no file of it is here")))]
pub async fn album_archive(
    auth: Authed<StreamScope>,
    State(state): State<Arc<ApiState>>,
    Path(uid): Path<ReleaseUid>,
) -> Result<Response, ApiError> {
    let id = live::<Release>(&state, uid).await?;
    let user = auth.principal.user().id;
    let archive = state.svc().library().archive(&state.transcoder, user, id).await.map_err(service_err)?;
    Ok(archive.ok_or(ApiError::NotFound("file"))?.answer())
}

/// `GET /api/playlists/{id}/archive`: as for an album, the songs numbered in the playlist's order.
#[utoipa::path(get, path = "/api/playlists/{id}/archive", tag = "media", params(("id" = PlaylistUid, Path)),
    security(("device_key" = ["stream"]), ("session" = [])),
    responses((status = 200, description = "the archive", content_type = "application/zip"),
        (status = 404, body = ErrorBody, description = "no such playlist, or no file of it is here")))]
pub async fn playlist_archive(
    auth: Authed<StreamScope>,
    State(state): State<Arc<ApiState>>,
    Path(uid): Path<PlaylistUid>,
) -> Result<Response, ApiError> {
    let id = live::<Playlist>(&state, uid).await?;
    let user = auth.principal.user().id;
    let archive = state.svc().playlists().archive(&state.transcoder, user, id).await.map_err(service_err)?;
    Ok(archive.ok_or(ApiError::NotFound("file"))?.answer())
}

/// The streams `viewer` may see, as sent.
pub(crate) async fn stream_activities(state: &ApiState, viewer: Viewer) -> Result<Vec<StreamActivityDto>, ApiError> {
    let activities = state.discover.streams_board().snapshot(viewer);
    if activities.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<_> = activities.iter().map(|a| a.track).collect();
    let uids = found::uid_map(state, &ids).await?;
    let sent = activities.into_iter().filter_map(|a| {
        let track = *uids.get(&a.track)?;
        let phase = match a.phase {
            Phase::Resolving => StreamPhaseDto::Resolving,
            Phase::Fetching => StreamPhaseDto::Fetching,
            Phase::Failed => StreamPhaseDto::Failed,
        };
        Some(StreamActivityDto { track, phase, bytes: a.bytes, total: a.total, reason: a.reason })
    });
    Ok(sent.collect())
}

/// `GET /stream/copies/{copy}?s&exp&sig[&format&max_kbps&offset]`: one chosen copy (the format
/// selector's `stream_url`), with the same wishes, Range support and signature rules as `/stream`.
#[utoipa::path(get, path = "/stream/copies/{id}", tag = "media", operation_id = "stream_copy",
    params(("id" = CopyUid, Path), Signed), security(()),
    responses((status = 200, description = "the copy's audio (original or transcoded); `Range` supported", content_type = "audio/*"),
        (status = 206, description = "a byte range"), (status = 401, body = ErrorBody, description = "bad, expired or revoked signature"),
        (status = 404, body = ErrorBody, description = "no such copy, or one that can't be streamed (missing, a part of a stream)"),
        (status = 502, body = ErrorBody, description = "the provider didn't give the stream")))]
pub async fn stream_copy(
    State(state): State<Arc<ApiState>>,
    Path(uid): Path<CopyUid>,
    Query(q): Query<Signed>,
    req: Request,
) -> Response {
    let SignedFor { user, device, .. } = match check_signed(&state, SignedKind::CopyStream, uid, &q).await {
        Ok(who) => who,
        Err(e) => return e.into_response(),
    };
    let copy = match live(&state, uid).await {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    let planned = state.svc().library().plan_copy(state.media(), copy, Some(user), q.wish(device)).await;
    respond(planned, "copy", req).await
}

impl Signed {
    /// A picture behind this URL may be kept until the URL expires.
    pub(crate) fn keep(&self) -> playback::http::Keep {
        let left = u64::try_from(self.exp.saturating_sub(now_ms())).unwrap_or(0);
        playback::http::Keep::Until(std::time::Duration::from_millis(left))
    }

    fn wish(&self, device: Option<chorus_domain::id::DeviceId>) -> StreamWish<'_> {
        StreamWish {
            format: self.format.as_deref(),
            max_kbps: self.max_kbps,
            offset_secs: self.offset,
            original_only: false,
            network: self.network.unwrap_or_default(),
            // The web player doesn't say either, and keeps Wi-Fi's preset.
            preset_network: self.network.unwrap_or_default(),
            device,
        }
    }
}

async fn respond(planned: Result<playback::Planned, PlaybackError>, what: &'static str, req: Request) -> Response {
    match planned {
        Ok(planned) => playback::http::respond(planned, req).await,
        Err(PlaybackError::NotFound) => ApiError::NotFound(what).into_response(),
        Err(e @ (PlaybackError::Stream(_) | PlaybackError::NoAnswer(..))) => {
            warn!("no stream from the provider: {e}");
            ApiError::Upstream(e.said()).into_response()
        }
        Err(e @ PlaybackError::Transcode(_)) => {
            warn!(error = %e, "a song can't be converted");
            ApiError::Rejected { status: StatusCode::INTERNAL_SERVER_ERROR, why: e.said() }.into_response()
        }
        Err(e) => {
            warn!(error = %e, "stream failed");
            ApiError::Internal.into_response()
        }
    }
}

/// "No picture", kept by the browser an hour: the address names the picture, so asking again at
/// every view only repeated the 404 and flashed the letter each time.
pub(crate) fn no_picture(what: &'static str) -> Response {
    let mut answer = ApiError::NotFound(what).into_response();
    let keep = HeaderValue::from_static("private, max-age=3600");
    answer.headers_mut().insert(header::CACHE_CONTROL, keep);
    answer
}

/// `GET /cover/{album}?s&exp&sig`. `v` in the address is only there to make it another one when the picture
/// changes.
#[utoipa::path(get, path = "/cover/{id}", tag = "media", params(("id" = ReleaseUid, Path), Signed), security(()),
    responses((status = 200, description = "the cover image", content_type = "image/*"),
        (status = 401, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn cover(
    State(state): State<Arc<ApiState>>,
    Path(uid): Path<ReleaseUid>,
    Query(q): Query<Signed>,
    req: Request,
) -> Response {
    if let Err(e) = check_signed(&state, SignedKind::Cover, uid, &q).await.map(drop) {
        return e.into_response();
    }
    let id = match live::<Release>(&state, uid).await {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    let found = state.svc().library().cover(&state.art, id, q.size).await;
    picture(found, req, &q).await
}

/// `GET /cover/playlist/{playlist}?s&exp&sig`: its first albums' covers in one picture. `v` in the
/// address is only there to make it another one after a change.
#[utoipa::path(get, path = "/cover/playlist/{id}", tag = "media", operation_id = "playlist_cover",
    params(("id" = PlaylistUid, Path), Signed), security(()),
    responses((status = 200, description = "the picture", content_type = "image/*"),
        (status = 401, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn playlist_cover(
    State(state): State<Arc<ApiState>>,
    Path(uid): Path<PlaylistUid>,
    Query(q): Query<Signed>,
    req: Request,
) -> Response {
    let user = match check_signed(&state, SignedKind::PlaylistCover, uid, &q).await {
        Ok(who) => who.user,
        Err(e) => return e.into_response(),
    };
    let id = match live::<Playlist>(&state, uid).await {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    // It may have stopped being shared since the address was signed.
    match state.svc().playlists().playlist_access(user, id).await {
        Ok(Some(_)) => {}
        Ok(None) => return ApiError::NotFound("playlist").into_response(),
        Err(e) => return store_err(&e).into_response(),
    }
    let found = state.svc().library().playlist_cover(&state.art, id, q.size).await;
    picture(found, req, &q).await
}

/// The answer with a cover's file.
async fn picture<E: std::fmt::Display>(found: Result<Option<PathBuf>, E>, req: Request, q: &Signed) -> Response {
    match found {
        Ok(Some(path)) => playback::http::cover(path, req, q.keep()).await,
        Ok(None) => no_picture("cover"),
        Err(e) => store_err(&e).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every answer within one window gives a picture the same expiry (so the same URL, so the
    /// clients' caches hit), valid at least one window; streams keep their exact six hours.
    #[test]
    fn picture_urls_repeat_within_a_window_and_streams_do_not() {
        let w = chorus_auth::PICTURE_WINDOW_MS;
        let start = UnixMs(100 * w);
        for kind in [SignedKind::Cover, SignedKind::PlaylistCover, SignedKind::ArtistImage] {
            let first = kind.expiry(start);
            assert_eq!(first, UnixMs(102 * w));
            assert_eq!(kind.expiry(UnixMs(start.0 + w - 1)), first, "the same URL all window");
            assert_eq!(kind.expiry(UnixMs(start.0 + w)), UnixMs(103 * w), "the next window, the next URL");
            assert!(kind.expiry(UnixMs(start.0 + w - 1)).0 - (start.0 + w - 1) >= w, "valid a window at least");
        }
        for kind in [SignedKind::Stream, SignedKind::CopyStream] {
            assert_eq!(kind.expiry(start), UnixMs(start.0 + URL_TTL_MS));
            assert_ne!(kind.expiry(start), kind.expiry(UnixMs(start.0 + 1)));
        }
        assert_eq!(SignedKind::CopyStream.resource("x"), "stream/copies/x");
        assert_eq!(SignedKind::ArtistImage.resource("y"), "artist-image/y");
    }
}
