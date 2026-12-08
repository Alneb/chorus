//! chorus-subsonic: the OpenSubsonic adapter for third-party players (Symfonium, Feishin, Tempus…).
//!
//! Subsonic 1.16.1 + OpenSubsonic. **M1 scope** (the owner chose "OpenSubsonic first"): browse
//! (`getArtists`, `getArtist`, `getAlbum`, `getSong`, `getAlbumList2`, `getMusicFolders`),
//! `search3` (ranked by chorus-search), `stream` (original with HTTP Range, or a cached ffmpeg transcode for
//! `maxBitRate`/`format`, `timeOffset` supported), `download` (always the original), `getCoverArt`
//! (the album folder's cover image), `ping`, `getLicense`, `getOpenSubsonicExtensions`, and
//! `scrobble` (M2: `submission=true` stores a listen counted by the app, `submission=false` sets
//! "now playing"; docs/design/SCROBBLES.md). Later: playlists,
//! stars, lyrics, `getSimilarSongs2`, the `chorus` extension (tiers, why, requests).
//!
//! One route, `/rest/{method}` (with or without `.view`), dispatches on a [`Method`] enum: an
//! unknown method is a clear error, and adding one means adding a variant and its match arm.
//! The adapter only *reads* the store and the library (the owner: strictly read-only in M1).

mod ids;
mod payload;
pub mod response;

use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, Query, Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::any;
use chorus_domain::path::LibRoot;
use chorus_services::playback::{self, PlaybackError, StreamWish};
use chorus_services::transcode::Transcoder;
use chorus_store::{AlbumOrder, DeviceRow, Store};
use tracing::warn;

use crate::ids::SubsonicId;
use crate::response::{ErrorCode, Format, SubsonicError, ok, to_value};
use chorus_auth::{Authenticator, Refusal, SubsonicParams};
use chorus_domain::scope::Scope;

/// What the adapter needs.
#[derive(Debug)]
pub struct SubsonicState {
    pub store: Store,
    /// Ranked search (chorus-services `search`).
    pub search: chorus_services::search::Search,
    pub root: LibRoot,
    /// Devices, API keys and derived app passwords (chorus-auth).
    pub auth: Authenticator,
    pub transcoder: Transcoder,
    /// Listens and "now playing" (chorus-services `scrobble`).
    pub scrobbles: chorus_services::scrobble::Scrobbles,
}

/// The `/rest` router.
pub fn router(state: Arc<SubsonicState>) -> Router {
    Router::new().route("/rest/{method}", any(handle)).with_state(state)
}

/// The methods chorus answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Method {
    Ping,
    GetLicense,
    GetOpenSubsonicExtensions,
    GetMusicFolders,
    GetArtists,
    GetArtist,
    GetAlbum,
    GetSong,
    GetAlbumList2,
    Search3,
    Stream,
    Download,
    GetCoverArt,
    Scrobble,
}

impl Method {
    fn parse(name: &str) -> Option<Self> {
        Some(match name.strip_suffix(".view").unwrap_or(name) {
            "ping" => Self::Ping,
            "getLicense" => Self::GetLicense,
            "getOpenSubsonicExtensions" => Self::GetOpenSubsonicExtensions,
            "getMusicFolders" => Self::GetMusicFolders,
            "getArtists" => Self::GetArtists,
            "getArtist" => Self::GetArtist,
            "getAlbum" => Self::GetAlbum,
            "getSong" => Self::GetSong,
            "getAlbumList2" => Self::GetAlbumList2,
            "search3" => Self::Search3,
            "stream" => Self::Stream,
            "download" => Self::Download,
            "getCoverArt" => Self::GetCoverArt,
            "scrobble" => Self::Scrobble,
            _ => return None,
        })
    }

    /// What a request must prove. Exhaustive: a new method has to decide.
    const fn access(self) -> Access {
        match self {
            // OpenSubsonic: extensions are listed without authentication.
            Self::GetOpenSubsonicExtensions => Access::Public,
            Self::Ping | Self::GetLicense => Access::AnyDevice,
            Self::GetMusicFolders
            | Self::GetArtists
            | Self::GetArtist
            | Self::GetAlbum
            | Self::GetSong
            | Self::GetAlbumList2
            | Self::Search3 => Access::Scope(Scope::Library),
            Self::Stream | Self::Download | Self::GetCoverArt => Access::Scope(Scope::Stream),
            Self::Scrobble => Access::Scope(Scope::Scrobble),
        }
    }
}

/// The authorisation a method requires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Access {
    Public,
    /// Any live device of any kind (connection checks).
    AnyDevice,
    Scope(Scope),
}

/// Query parameters, kept as a list (Subsonic repeats some, like `id`).
#[derive(Debug)]
struct Params(Vec<(String, String)>);

impl Params {
    fn get(&self, k: &str) -> Option<&str> {
        self.0.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str())
    }
    /// Every value of a repeated parameter, in order.
    fn all(&self, k: &str) -> Vec<&str> {
        self.0.iter().filter(|(key, _)| key == k).map(|(_, v)| v.as_str()).collect()
    }
    fn require(&self, k: &str) -> Result<&str, SubsonicError> {
        self.get(k).ok_or_else(|| SubsonicError::missing(k))
    }
    fn number(&self, k: &str, default: u32, max: u32) -> u32 {
        self.get(k).and_then(|v| v.parse().ok()).unwrap_or(default).min(max)
    }
}

async fn handle(
    State(app): State<Arc<SubsonicState>>,
    Path(method): Path<String>,
    Query(params): Query<Vec<(String, String)>>,
    req: Request,
) -> Response {
    let p = Params(params);
    let format = Format::from_param(p.get("f"));
    let Some(m) = Method::parse(&method) else {
        let err = SubsonicError::new(ErrorCode::Generic, format!("`{method}` is not implemented by chorus yet"));
        let mut resp = response::error(format, &err);
        *resp.status_mut() = StatusCode::NOT_FOUND;
        return resp;
    };
    let device = match authorise(&app, m.access(), &p).await {
        Ok(d) => d,
        Err(e) => return response::error(format, &e),
    };
    match dispatch(&app, m, &p, format, req, device.as_ref()).await {
        Ok(r) => r,
        Err(e) => response::error(format, &e),
    }
}

/// Check the request's credentials and the device's scope for this method. Returns the device
/// (`None` only for public methods).
async fn authorise(app: &SubsonicState, access: Access, p: &Params) -> Result<Option<DeviceRow>, SubsonicError> {
    if access == Access::Public {
        return Ok(None);
    }
    let creds = SubsonicParams {
        user: p.get("u"),
        password: p.get("p"),
        token: p.get("t"),
        salt: p.get("s"),
        api_key: p.get("apiKey"),
    };
    let device = match app.auth.subsonic(&creds).await {
        Ok(Ok(d)) => d,
        Ok(Err(Refusal::Malformed)) => {
            return Err(SubsonicError::new(ErrorCode::ConflictingAuth, "send exactly one of: apiKey, u+t+s, or u+p"));
        }
        Ok(Err(Refusal::WrongCredentials)) => {
            return Err(SubsonicError::new(ErrorCode::WrongCredentials, "wrong username or app password"));
        }
        Ok(Err(Refusal::InvalidApiKey)) => return Err(SubsonicError::new(ErrorCode::InvalidApiKey, "invalid API key")),
        Err(e) => {
            warn!(error = %e, "authentication failed internally");
            return Err(SubsonicError::new(ErrorCode::Generic, "internal error; see the server log"));
        }
    };
    match access {
        Access::Scope(scope) if !device.allows(scope) => Err(SubsonicError::new(
            ErrorCode::NotAuthorized,
            format!("device `{}` lacks the `{scope}` scope", device.name),
        )),
        _ => Ok(Some(device)),
    }
}

fn internal(e: &chorus_store::StoreError) -> SubsonicError {
    warn!(error = %e, "store error while answering a Subsonic request");
    SubsonicError::new(ErrorCode::Generic, "internal error; see the server log")
}

async fn dispatch(
    app: &SubsonicState,
    method: Method,
    p: &Params,
    f: Format,
    req: Request,
    device: Option<&DeviceRow>,
) -> Result<Response, SubsonicError> {
    let store = &app.store;
    Ok(match method {
        Method::Ping => ok(f, None, None),
        Method::Scrobble => {
            let device =
                device.ok_or_else(|| SubsonicError::new(ErrorCode::NotAuthorized, "scrobble needs a device"))?;
            scrobble(app, p, device).await?;
            ok(f, None, None)
        }
        Method::GetLicense => ok(f, Some("license"), Some(serde_json::json!({ "valid": true }))),
        Method::GetOpenSubsonicExtensions => {
            ok(f, Some("openSubsonicExtensions"), Some(to_value(&payload::extensions())?))
        }
        Method::GetMusicFolders => {
            ok(f, Some("musicFolders"), Some(serde_json::json!({ "musicFolder": [{ "id": 1, "name": "Music" }] })))
        }
        Method::GetArtists => {
            let artists = store.artists().await.map_err(|e| internal(&e))?;
            ok(f, Some("artists"), Some(to_value(&payload::artist_index(&artists))?))
        }
        Method::GetArtist => {
            let Some(SubsonicId::Artist(id)) = SubsonicId::parse(p.require("id")?) else {
                return Err(SubsonicError::not_found("artist"));
            };
            let artist =
                store.artist(id).await.map_err(|e| internal(&e))?.ok_or_else(|| SubsonicError::not_found("artist"))?;
            let albums = store.albums_by_artist(id).await.map_err(|e| internal(&e))?;
            ok(f, Some("artist"), Some(to_value(&payload::artist_with_albums(&artist, &albums))?))
        }
        Method::GetAlbum => {
            let Some(SubsonicId::Album(id)) = SubsonicId::parse(p.require("id")?) else {
                return Err(SubsonicError::not_found("album"));
            };
            let album =
                store.album(id).await.map_err(|e| internal(&e))?.ok_or_else(|| SubsonicError::not_found("album"))?;
            let tracks = store.album_tracks(id).await.map_err(|e| internal(&e))?;
            ok(f, Some("album"), Some(to_value(&payload::album_with_songs(&album, &tracks))?))
        }
        Method::GetSong => {
            let Some(SubsonicId::Track(id)) = SubsonicId::parse(p.require("id")?) else {
                return Err(SubsonicError::not_found("song"));
            };
            let t = store.track(id).await.map_err(|e| internal(&e))?.ok_or_else(|| SubsonicError::not_found("song"))?;
            ok(f, Some("song"), Some(to_value(&payload::child(&t))?))
        }
        Method::GetAlbumList2 => {
            let order = match p.require("type")? {
                "newest" | "recent" => AlbumOrder::Newest,
                "alphabeticalByName" => AlbumOrder::AlphabeticalByName,
                "alphabeticalByArtist" => AlbumOrder::AlphabeticalByArtist,
                "random" => AlbumOrder::Random,
                other => {
                    // frequent/highest/starred/byYear/byGenre need listens, ratings and genres (M2+).
                    return Err(SubsonicError::new(
                        ErrorCode::Generic,
                        format!(
                            "album list type `{other}` is not supported yet; use newest, random or alphabeticalByName"
                        ),
                    ));
                }
            };
            let albums = store
                .albums(order, p.number("offset", 0, u32::MAX), p.number("size", 10, 500))
                .await
                .map_err(|e| internal(&e))?;
            ok(f, Some("albumList2"), Some(serde_json::json!({ "album": to_value(&payload::albums(&albums))? })))
        }
        Method::Search3 => search3(&app.search, p, f).await?,
        Method::Stream => stream(app, p, req, false).await?,
        Method::Download => stream(app, p, req, true).await?,
        Method::GetCoverArt => cover(app, p, req).await?,
    })
}

/// `scrobble`: `id` (repeatable), `time` (ms, repeatable, matched to the ids by position),
/// `submission` (default true). Submissions are listens the app counted, stamped with `time` or,
/// without it, estimated to have started one track length ago (apps report at the end);
/// `submission=false` is "now playing" only, as on Navidrome.
async fn scrobble(app: &SubsonicState, p: &Params, device: &DeviceRow) -> Result<(), SubsonicError> {
    let ids: Vec<&str> = p.all("id");
    if ids.is_empty() {
        return Err(SubsonicError::missing("id"));
    }
    let times: Vec<Option<i64>> = p.all("time").iter().map(|t| t.parse().ok()).collect();
    let submission = p.get("submission").is_none_or(|v| !v.eq_ignore_ascii_case("false"));
    let fail = |e: &chorus_services::scrobble::ScrobbleError| {
        warn!(error = %e, "scrobble failed");
        SubsonicError::new(ErrorCode::Generic, "scrobble failed; see the server log")
    };
    for (i, raw) in ids.iter().enumerate() {
        let Some(SubsonicId::Track(track)) = SubsonicId::parse(raw) else {
            return Err(SubsonicError::not_found("song"));
        };
        let user = device.user.id;
        if submission {
            let at = times.get(i).copied().flatten().map(chorus_domain::time::UnixMs);
            match app.scrobbles.library_listen(user, device.id, track, at).await {
                Ok(_) => {}
                Err(chorus_services::scrobble::ScrobbleError::UnknownTrack(_)) => {
                    return Err(SubsonicError::not_found("song"));
                }
                Err(e) => return Err(fail(&e)),
            }
        } else {
            let text = match app.scrobbles.track_text(track).await {
                Ok(t) => t,
                Err(chorus_services::scrobble::ScrobbleError::UnknownTrack(_)) => {
                    return Err(SubsonicError::not_found("song"));
                }
                Err(e) => return Err(fail(&e)),
            };
            let since = chorus_services::scrobble::now();
            app.scrobbles
                .set_now_playing(user, chorus_services::scrobble::NowPlaying { text, device: device.id, since });
        }
    }
    Ok(())
}

/// `stream` (original or transcode, per [`decide`]) and `download` (always the original).
async fn stream(app: &SubsonicState, p: &Params, req: Request, download: bool) -> Result<Response, SubsonicError> {
    let Some(SubsonicId::Track(id)) = SubsonicId::parse(p.require("id")?) else {
        return Err(SubsonicError::not_found("song"));
    };
    // `download` is always the original file (spec); `stream` may transcode.
    let wish = StreamWish {
        format: p.get("format"),
        max_kbps: p.get("maxBitRate").and_then(|v| v.parse().ok()),
        offset_secs: p.get("timeOffset").and_then(|v| v.parse().ok()),
        original_only: download,
    };
    match playback::plan(&app.store, &app.root, &app.transcoder, id, wish).await {
        Ok(planned) => Ok(playback::http::respond(planned, req).await),
        Err(PlaybackError::NotFound) => Err(SubsonicError::not_found("file")),
        Err(e) => {
            warn!(error = %e, "stream failed");
            Err(SubsonicError::new(ErrorCode::Generic, "streaming failed; see the server log"))
        }
    }
}

async fn search3(s: &chorus_services::search::Search, p: &Params, f: Format) -> Result<Response, SubsonicError> {
    // Symfonium and others sync the whole library with an empty query; an empty (or
    // punctuation-only) query therefore lists everything, paged. Otherwise every word must match
    // as a prefix, accents ignored, best match first (docs/design/SEARCH.md).
    let q = p.get("query").unwrap_or("");
    let artists = s
        .artists(q, p.number("artistCount", 20, 5000), p.number("artistOffset", 0, u32::MAX))
        .await
        .map_err(|e| internal(&e))?;
    let albums = s
        .albums(q, p.number("albumCount", 20, 5000), p.number("albumOffset", 0, u32::MAX))
        .await
        .map_err(|e| internal(&e))?;
    let songs = s
        .tracks(q, p.number("songCount", 20, 5000), p.number("songOffset", 0, u32::MAX))
        .await
        .map_err(|e| internal(&e))?;
    Ok(ok(f, Some("searchResult3"), Some(to_value(&payload::search_result(&artists, &albums, &songs))?)))
}

/// Cover art: the album's folder image (`cover.*`, `folder.*`, `front.*`). Thumbnails (sizes,
/// AVIF/WebP, embedded art) come with the art pipeline; `size` is ignored for now.
async fn cover(app: &SubsonicState, p: &Params, req: Request) -> Result<Response, SubsonicError> {
    let album = match SubsonicId::parse(p.require("id")?) {
        Some(SubsonicId::Album(id)) => id,
        Some(SubsonicId::Track(t)) => {
            app.store
                .track(t)
                .await
                .map_err(|e| internal(&e))?
                .ok_or_else(|| SubsonicError::not_found("cover art"))?
                .album_id
        }
        _ => return Err(SubsonicError::not_found("cover art")),
    };
    match playback::cover_path(&app.store, &app.root, album).await.map_err(|e| internal(&e))? {
        Some(path) => Ok(playback::http::cover(path, req).await),
        None => Err(SubsonicError::not_found("cover art")),
    }
}
