//! chorus-subsonic: the OpenSubsonic adapter for third-party players (Symfonium, Feishin, Tempus…).
//!
//! Subsonic 1.16.1 + OpenSubsonic. **M1 scope** (the owner chose "OpenSubsonic first"): browse
//! (`getArtists`, `getArtist`, `getAlbum`, `getSong`, `getAlbumList2`, `getMusicFolders`),
//! `search3` (FTS5), `stream` (original with HTTP Range, or a cached ffmpeg transcode for
//! `maxBitRate`/`format`, `timeOffset` supported), `download` (always the original), `getCoverArt`
//! (the album folder's cover image), `ping`, `getLicense`, `getOpenSubsonicExtensions`, and
//! `scrobble` accepted (recorded from M2). Later: playlists,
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
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use chorus_domain::path::{LibPath, LibRoot};
use chorus_services::transcode::{Delivery, SourceKey, TranscodeStream, Transcoder, decide};
use chorus_store::{AlbumOrder, Store};
use tower::ServiceExt;
use tower_http::services::ServeFile;
use tracing::warn;

use crate::ids::SubsonicId;
use crate::response::{ErrorCode, Format, SubsonicError, ok, to_value};
use chorus_auth::{Authenticator, Refusal, SubsonicParams};
use chorus_domain::scope::Scope;

/// What the adapter needs.
#[derive(Debug)]
pub struct SubsonicState {
    pub store: Store,
    pub root: LibRoot,
    /// Devices, API keys and derived app passwords (chorus-auth).
    pub auth: Authenticator,
    pub transcoder: Transcoder,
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
    if let Err(e) = authorise(&app, m.access(), &p).await {
        return response::error(format, &e);
    }
    match dispatch(&app, m, &p, format, req).await {
        Ok(r) => r,
        Err(e) => response::error(format, &e),
    }
}

/// Check the request's credentials and the device's scope for this method.
async fn authorise(app: &SubsonicState, access: Access, p: &Params) -> Result<(), SubsonicError> {
    if access == Access::Public {
        return Ok(());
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
        _ => Ok(()),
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
) -> Result<Response, SubsonicError> {
    let store = &app.store;
    Ok(match method {
        Method::Ping | Method::Scrobble => ok(f, None, None),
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
        Method::Search3 => search3(store, p, f).await?,
        Method::Stream => stream(app, p, req, false).await?,
        Method::Download => stream(app, p, req, true).await?,
        Method::GetCoverArt => cover(app, p, req).await?,
    })
}

/// `stream` (original or transcode, per [`decide`]) and `download` (always the original).
async fn stream(app: &SubsonicState, p: &Params, req: Request, download: bool) -> Result<Response, SubsonicError> {
    let Some(SubsonicId::Track(id)) = SubsonicId::parse(p.require("id")?) else {
        return Err(SubsonicError::not_found("song"));
    };
    let file =
        app.store.best_file(id).await.map_err(|e| internal(&e))?.ok_or_else(|| SubsonicError::not_found("file"))?;
    // `download` is always the original file (spec); `stream` may transcode.
    let delivery = if download {
        Delivery::Original
    } else {
        decide(file.codec, file.bitrate_kbps, p.get("format"), p.get("maxBitRate").and_then(|v| v.parse().ok()))
    };
    Ok(match delivery {
        Delivery::Original => serve(&app.root, &file.path, req).await,
        Delivery::Transcode(profile) => {
            let key =
                SourceKey { path: &file.path.as_path().to_string_lossy(), size: file.size, mtime_ms: file.mtime_ms };
            let offset = p.get("timeOffset").and_then(|v| v.parse().ok());
            let opened = app.transcoder.open(&app.root.join(&file.path), key, profile, offset).await.map_err(|e| {
                warn!(error = %e, "transcode failed to start");
                SubsonicError::new(ErrorCode::Generic, "transcoding is unavailable; see the server log")
            })?;
            let ctype = HeaderValue::from_static(profile.format.content_type());
            match opened {
                TranscodeStream::Cached(path) => {
                    let mut resp = match ServeFile::new(path).oneshot(req).await {
                        Ok(r) => r.into_response(),
                        Err(never) => match never {},
                    };
                    resp.headers_mut().insert(header::CONTENT_TYPE, ctype);
                    resp
                }
                TranscodeStream::Live(rx) => {
                    let body = axum::body::Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(rx));
                    ([(header::CONTENT_TYPE, ctype)], body).into_response()
                }
            }
        }
    })
}

async fn search3(s: &Store, p: &Params, f: Format) -> Result<Response, SubsonicError> {
    // Symfonium and others sync the whole library with an empty query; that is supported.
    // Symfonium and others sync the whole library with an empty query; an empty (or
    // punctuation-only) query therefore lists everything, paged. Otherwise FTS5: every word must
    // match as a prefix, accents ignored (chorus-store `fts_query`).
    let q = p.get("query").unwrap_or("");
    let artists = s
        .search_artists(q, p.number("artistCount", 20, 5000), p.number("artistOffset", 0, u32::MAX))
        .await
        .map_err(|e| internal(&e))?;
    let albums = s
        .search_albums(q, p.number("albumCount", 20, 5000), p.number("albumOffset", 0, u32::MAX))
        .await
        .map_err(|e| internal(&e))?;
    let songs = s
        .search_tracks(q, p.number("songCount", 20, 5000), p.number("songOffset", 0, u32::MAX))
        .await
        .map_err(|e| internal(&e))?;
    Ok(ok(f, Some("searchResult3"), Some(to_value(&payload::search_result(&artists, &albums, &songs))?)))
}

/// Serve a library file with Range support. Only paths from the index reach here, joined to the
/// root by `LibRoot::join`, so a request can't name a file outside the library.
async fn serve(root: &LibRoot, path: &LibPath, req: Request) -> Response {
    match ServeFile::new(root.join(path)).oneshot(req).await {
        Ok(r) => r.into_response(),
        Err(never) => match never {},
    }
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
    let file = app.store.release_folder_file(album).await.map_err(|e| internal(&e))?;
    let Some(folder) = file.as_ref().and_then(|f| f.as_path().parent()) else {
        return Err(SubsonicError::not_found("cover art"));
    };
    for stem in ["cover", "folder", "front"] {
        for ext in ["jpg", "jpeg", "png", "webp"] {
            let Ok(rel) = LibPath::existing(folder.join(format!("{stem}.{ext}"))) else { continue };
            if app.root.join(&rel).is_file() {
                let mut resp = serve(&app.root, &rel, req).await;
                // Art never changes under the same album id until a rescan; let clients cache it.
                resp.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=86400"));
                return Ok(resp);
            }
        }
    }
    Err(SubsonicError::not_found("cover art"))
}
