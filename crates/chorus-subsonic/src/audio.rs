//! A song's audio: `stream` (the original or a transcode) and `download` (the original, or a ZIP of several).

use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chorus_domain::copy_rule::Network;
use chorus_domain::entity::Track;
use chorus_domain::id::{DeviceId, Id, UserId};
use chorus_services::model::DeviceRow;
use chorus_services::playback::{self, Media, PlaybackError, StreamWish};
use tracing::warn;

use crate::ids::SubsonicId;
use crate::response::{ErrorCode, SubsonicError};
use crate::{Params, SubsonicState, internal, need_device, playlists};

/// `download` of a song is `stream`'s original; of an album or a playlist, its originals in one ZIP archive.
pub async fn download(
    app: &SubsonicState,
    p: &Params,
    req: Request,
    device: Option<&DeviceRow>,
) -> Result<Response, SubsonicError> {
    let who = device.map(who);
    let user = need_device(device, "a download belongs to a user")?.user.id;
    let archive = match SubsonicId::find(app.svc(), p.require("id")?).await.map_err(|e| internal(&e))? {
        Some(SubsonicId::Album(album)) => app.svc().library().archive(user, album).await,
        Some(SubsonicId::Playlist(list)) => app.svc().playlists().archive(user, list).await,
        _ => return stream(app, p, req, true, who).await,
    };
    let archive = archive.map_err(playlists::refused)?;
    Ok(archive.ok_or_else(|| SubsonicError::not_found("file"))?.answer())
}

/// Whose copy pins, copy rules and stream quality count.
pub type Who = (UserId, DeviceId);

pub fn who(d: &DeviceRow) -> Who {
    (d.user.id, d.id)
}

/// What a Subsonic request says about delivery by itself. These apps don't say which network they are on:
/// the rules for every network, and the mobile preset of the stream quality unless the device overrides it
/// (owner, session 010: a phone app is the usual Subsonic client, so data-saving is the safe guess).
pub fn wish(who: Option<Who>) -> StreamWish<'static> {
    StreamWish {
        network: Network::Any,
        preset_network: Network::Mobile,
        device: who.map(|w| w.1),
        ..StreamWish::default()
    }
}

/// `stream` (original or transcode, per [`decide`]) and `download` (always the original).
/// `user`'s copy pin, if any, chooses the copy (the native stream's rule).
pub async fn stream(
    app: &SubsonicState,
    p: &Params,
    req: Request,
    download: bool,
    who: Option<Who>,
) -> Result<Response, SubsonicError> {
    let Some(SubsonicId::Track(id)) = SubsonicId::find(app.svc(), p.require("id")?).await.map_err(|e| internal(&e))?
    else {
        return Err(SubsonicError::not_found("song"));
    };
    // `download` is always the original file (spec); `stream` may transcode.
    let wish = StreamWish {
        format: p.get("format"),
        max_kbps: p.get("maxBitRate").and_then(|v| v.parse().ok()),
        offset_secs: p.get("timeOffset").and_then(|v| v.parse().ok()),
        original_only: download,
        ..wish(who)
    };
    send(app, id, who, wish, req).await
}

/// The song's audio, as `wish` says.
pub async fn send(
    app: &SubsonicState,
    id: Id<Track>,
    who: Option<Who>,
    wish: StreamWish<'_>,
    req: Request,
) -> Result<Response, SubsonicError> {
    match app
        .svc()
        .library()
        .plan_stream(Media { transcoder: &app.transcoder, discover: &app.discover }, id, who.map(|w| w.0), wish)
        .await
    {
        Ok(planned) => Ok(playback::http::respond(planned, req).await),
        Err(PlaybackError::NotFound) => Err(SubsonicError::not_found("file")),
        Err(e) => {
            warn!(error = %e, "stream failed");
            if let Some(wait) = e.again_after() {
                // An audio player reads the status, not a Subsonic error in a 200.
                let wait = [(axum::http::header::RETRY_AFTER, wait.as_secs().max(1).to_string())];
                let why = "the service this song streams from can't give it now";
                return Ok((StatusCode::SERVICE_UNAVAILABLE, wait, why).into_response());
            }
            Err(SubsonicError::new(ErrorCode::Generic, "streaming failed; see the server log"))
        }
    }
}
