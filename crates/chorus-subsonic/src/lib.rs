//! chorus-subsonic: the OpenSubsonic adapter for third-party players (Symfonium, Feishin, Tempus…).
//!
//! Subsonic 1.16.1 + OpenSubsonic. **M1 scope** (the owner chose "OpenSubsonic first"): browse
//! (`getArtists`, `getArtist`, `getAlbum`, `getSong`, `getAlbumList2`, `getMusicFolders`),
//! `search3` (ranked by chorus-search; the older `getAlbumList`, `search2` and `search` are the
//! same reads in the non-ID3 shapes, albums as directories), `getIndexes` and `getMusicDirectory`
//! ([`folders`]), `getRandomSongs` (the user's shuffler), `getGenres`, `getSongsByGenre` ([`genres`]), `getArtistInfo(2)` and `getAlbumInfo(2)` ([`info`]), `stream` (original with HTTP Range, or a cached ffmpeg transcode for
//! `maxBitRate`/`format`, `timeOffset` supported), `download` (always the original), `getCoverArt`
//! (embedded art, else the folder image; `size` thumbnails), `ping`, `getLicense`,
//! `getOpenSubsonicExtensions`, and `scrobble` (M2: `submission=true` stores a listen counted by
//! the app, `submission=false` sets "now playing"; docs/design/SCROBBLES.md), `star`/`unstar` (songs → likes mirrored to
//! ListenBrainz/Last.fm; albums and artists kept as stars), `getStarred2`/`getStarred`, and a
//! `starred` date on every song, album and artist listed, `setRating` (A4: songs rate their
//! recording, albums their release group) with a `userRating` on everything listed; playlists
//! (A6: `getPlaylists`, `getPlaylist`, `createPlaylist`, `updatePlaylist`, `deletePlaylist`,
//! [`playlists`]); lyrics (`getLyricsBySongId` with the `songLyrics` extension, `getLyrics`;
//! [`lyrics`]), `getSimilarSongs(2)` and `getTopSongs` ([`similar`]). Later: the `chorus` extension (tiers, why, requests).
//!
//! One route, `/rest/{method}` (with or without `.view`), dispatches on a [`Method`] enum: an
//! unknown method is a clear error, and adding one means adding a variant and its match arm.
//! The adapter writes only the caller's own data (likes, stars, ratings, playlists), never the
//! library itself: no curation over Subsonic (owner, session 006). `startScan` re-reads the files,
//! and needs the `curate` scope no Subsonic app has by default.

mod folders;
mod genres;
mod ids;
mod info;
mod lyrics;
mod payload;
mod playlists;
mod queue;
pub mod response;
mod scans;
mod similar;
mod user;

use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, Query, Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::any;
use chorus_domain::id::UserId;
use chorus_domain::rating::{Stars, Target};
use chorus_domain::time::UnixMs;
use chorus_services::model::{
    AlbumOrder, AlbumRow, ArtistRow, DeviceRow, Editions, HeardOrder, HeardQuery, Personal, TrackRow, Years,
};
use chorus_services::playback::{self, PlaybackError, StreamWish};
use chorus_services::transcode::Transcoder;
use chorus_services::{Services, Store};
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
    /// Devices, API keys and derived app passwords (chorus-auth).
    pub auth: Authenticator,
    pub transcoder: Transcoder,
    /// The stream providers: a kept stream plays in Subsonic apps too (G-007).
    pub discover: Discover,
    /// Cover art copies and thumbnails (chorus-services `art`).
    pub art: chorus_services::art::ArtCache,
    /// Listens and "now playing" (chorus-services `scrobble`).
    pub scrobbles: chorus_services::scrobble::Scrobbles,
    /// Each user's stars, loves and ratings, cached until one of them (or the library) changes.
    pub personal: chorus_services::per_user::PersonalCache,
    /// The server's one scan handle, shared with the native API.
    pub scans: chorus_services::scans::Scans,
}

use chorus_services::discover::Discover;
use chorus_services::playback::Media;

impl SubsonicState {
    /// The state over these parts, with an empty per-user marks cache.
    pub fn new(
        store: Store,
        search: chorus_services::search::Search,
        auth: Authenticator,
        media: (Transcoder, chorus_services::art::ArtCache, Discover),
        scrobbles: chorus_services::scrobble::Scrobbles,
        scans: chorus_services::scans::Scans,
    ) -> Self {
        let (transcoder, art, discover) = media;
        let personal = chorus_services::per_user::PersonalCache::default();
        Self { store, search, auth, transcoder, discover, art, scrobbles, personal, scans }
    }

    /// The use cases. Every read and write goes through here: this is the only place in the
    /// adapter that touches the store field (`tests/layers.rs` checks; docs/REFACTOR-services.md).
    pub const fn svc(&self) -> Services<'_> {
        Services::new(&self.store)
    }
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
    GetIndexes,
    GetMusicDirectory,
    GetAlbum,
    GetSong,
    /// The album lists and searches, ID3 and older forms.
    List(Listing),
    GetRandomSongs,
    GetGenres,
    GetSongsByGenre,
    GetSimilarSongs,
    GetSimilarSongs2,
    GetTopSongs,
    GetArtistInfo,
    GetArtistInfo2,
    GetAlbumInfo,
    Stream,
    Download,
    GetCoverArt,
    Scrobble,
    Star,
    Unstar,
    SetRating,
    GetStarred,
    GetStarred2,
    GetPlaylists,
    GetPlaylist,
    CreatePlaylist,
    UpdatePlaylist,
    DeletePlaylist,
    GetLyrics,
    GetLyricsBySongId,
    TokenInfo,
    GetUser,
    GetUsers,
    StartScan,
    GetScanStatus,
    /// The play queue, flattened (`by_index`: OpenSubsonic's `indexBasedQueue` forms) [G-153].
    GetPlayQueue {
        by_index: bool,
    },
    SavePlayQueue {
        by_index: bool,
    },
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
            "getIndexes" => Self::GetIndexes,
            "getMusicDirectory" => Self::GetMusicDirectory,
            "getAlbum" => Self::GetAlbum,
            "getSong" => Self::GetSong,
            "getAlbumList" => Self::List(Listing::AlbumList),
            "getAlbumList2" => Self::List(Listing::AlbumList2),
            "search" => Self::List(Listing::Search),
            "search2" => Self::List(Listing::Search2),
            "search3" => Self::List(Listing::Search3),
            "getRandomSongs" => Self::GetRandomSongs,
            "getGenres" => Self::GetGenres,
            "getSongsByGenre" => Self::GetSongsByGenre,
            "getSimilarSongs" => Self::GetSimilarSongs,
            "getSimilarSongs2" => Self::GetSimilarSongs2,
            "getTopSongs" => Self::GetTopSongs,
            "getArtistInfo" => Self::GetArtistInfo,
            "getArtistInfo2" => Self::GetArtistInfo2,
            "getAlbumInfo" | "getAlbumInfo2" => Self::GetAlbumInfo,
            "stream" => Self::Stream,
            "download" => Self::Download,
            "getCoverArt" => Self::GetCoverArt,
            "scrobble" => Self::Scrobble,
            "star" => Self::Star,
            "unstar" => Self::Unstar,
            "setRating" => Self::SetRating,
            "getStarred" => Self::GetStarred,
            "getStarred2" => Self::GetStarred2,
            "getPlaylists" => Self::GetPlaylists,
            "getPlaylist" => Self::GetPlaylist,
            "createPlaylist" => Self::CreatePlaylist,
            "updatePlaylist" => Self::UpdatePlaylist,
            "deletePlaylist" => Self::DeletePlaylist,
            "getLyrics" => Self::GetLyrics,
            "getLyricsBySongId" => Self::GetLyricsBySongId,
            "tokenInfo" => Self::TokenInfo,
            "getUser" => Self::GetUser,
            "getUsers" => Self::GetUsers,
            "startScan" => Self::StartScan,
            "getScanStatus" => Self::GetScanStatus,
            "getPlayQueue" => Self::GetPlayQueue { by_index: false },
            "getPlayQueueByIndex" => Self::GetPlayQueue { by_index: true },
            "savePlayQueue" => Self::SavePlayQueue { by_index: false },
            "savePlayQueueByIndex" => Self::SavePlayQueue { by_index: true },
            _ => return None,
        })
    }

    /// What kind of method this is. The one exhaustive list: a new method has to decide, and
    /// both what it must prove and whether it lists media follow from the kind.
    const fn kind(self) -> Kind {
        match self {
            Self::GetOpenSubsonicExtensions => Kind::Public,
            Self::Ping | Self::GetLicense | Self::TokenInfo | Self::GetUser | Self::GetUsers => Kind::Connection,
            Self::GetArtists
            | Self::GetArtist
            | Self::GetIndexes
            | Self::GetMusicDirectory
            | Self::GetAlbum
            | Self::GetSong
            | Self::List(_)
            | Self::GetRandomSongs
            | Self::GetSongsByGenre
            | Self::GetSimilarSongs
            | Self::GetSimilarSongs2
            | Self::GetTopSongs
            | Self::GetStarred
            | Self::GetStarred2 => Kind::Browse,
            Self::GetMusicFolders
            | Self::GetArtistInfo
            | Self::GetArtistInfo2
            | Self::GetAlbumInfo
            | Self::GetGenres
            | Self::GetLyrics
            | Self::GetLyricsBySongId => Kind::LibraryFacts,
            Self::Star
            | Self::Unstar
            | Self::SetRating
            | Self::GetPlaylists
            | Self::UpdatePlaylist
            | Self::DeletePlaylist
            | Self::SavePlayQueue { .. } => Kind::Personal,
            Self::GetPlaylist | Self::CreatePlaylist | Self::GetPlayQueue { .. } => Kind::PersonalSongs,
            Self::Stream | Self::Download | Self::GetCoverArt => Kind::Media,
            Self::Scrobble => Kind::Scrobble,
            Self::StartScan | Self::GetScanStatus => Kind::Scans,
        }
    }

    /// What a request must prove.
    const fn access(self) -> Access {
        match self.kind() {
            // OpenSubsonic: extensions are listed without authentication.
            Kind::Public => Access::Public,
            Kind::Connection => Access::AnyDevice,
            Kind::Browse | Kind::LibraryFacts => Access::Scope(Scope::Library),
            // Likes and ratings are personal library data, like playlists (`Scope::Playlists` covers them).
            Kind::Personal | Kind::PersonalSongs => Access::Scope(Scope::Playlists),
            Kind::Media => Access::Scope(Scope::Stream),
            Kind::Scrobble => Access::Scope(Scope::Scrobble),
            Kind::Scans => Access::Scope(Scope::Curate),
        }
    }

    /// Whether the answer lists songs, albums or artists (and so needs the user's stars).
    const fn lists_media(self) -> bool {
        matches!(self.kind(), Kind::Browse | Kind::PersonalSongs)
    }
}

/// The album lists and searches: each answered by one read, in its ID3 shape or the older one
/// (albums as directories).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Listing {
    AlbumList,
    AlbumList2,
    Search,
    Search2,
    Search3,
}

/// The kinds of [`Method`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Answered without credentials.
    Public,
    /// Connection checks and the caller's own account.
    Connection,
    /// Lists of songs, albums or artists.
    Browse,
    /// Library reads that list no media (folders, lyrics).
    LibraryFacts,
    /// The caller's own likes, ratings and playlists, answered without a song list.
    Personal,
    /// A playlist with its songs.
    PersonalSongs,
    /// Audio and pictures.
    Media,
    Scrobble,
    /// Library scans (as on the native API, `curate`).
    Scans,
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

fn internal(e: &dyn std::fmt::Display) -> SubsonicError {
    warn!(error = %e, "store error while answering a Subsonic request");
    SubsonicError::new(ErrorCode::Generic, "internal error; see the server log")
}

/// The calling device, for methods that act as a user (every one past the public ones).
fn need_device<'d>(device: Option<&'d DeviceRow>, why: &'static str) -> Result<&'d DeviceRow, SubsonicError> {
    device.ok_or_else(|| SubsonicError::new(ErrorCode::NotAuthorized, why))
}

fn year(p: &Params, name: &'static str) -> Result<i32, SubsonicError> {
    p.require(name)?.parse().map_err(|_| SubsonicError::new(ErrorCode::Generic, format!("`{name}` is not a year")))
}

/// The albums `getAlbumList2` and `getAlbumList` list: one page in the order `type` names
/// (`starred` is the user's starred albums).
async fn album_page(
    svc: Services<'_>,
    p: &Params,
    st: &Personal,
    user: Option<UserId>,
) -> Result<Vec<AlbumRow>, SubsonicError> {
    let (offset, size) = (p.number("offset", 0, u32::MAX), p.number("size", 10, 500));
    let order = match p.require("type")? {
        "starred" => return starred_albums(svc, st, offset, size).await,
        "recent" => return heard_albums(svc, user, HeardOrder::Recent, offset, size).await,
        "frequent" => return heard_albums(svc, user, HeardOrder::Most, offset, size).await,
        "newest" => AlbumOrder::Newest,
        "alphabeticalByName" => AlbumOrder::AlphabeticalByName,
        "alphabeticalByArtist" => AlbumOrder::AlphabeticalByArtist,
        "random" => AlbumOrder::Random,
        "byGenre" => return genres::albums(svc, p, offset, size).await,
        "byYear" => {
            let years = (year(p, "fromYear")?, year(p, "toYear")?);
            return svc.library().albums_of_years(years, Editions::Every, offset, size).await.map_err(|e| internal(&e));
        }
        other => {
            // `highest` is left out.
            return Err(SubsonicError::new(
                ErrorCode::Generic,
                format!(
                    "album list type `{other}` is not supported yet; use newest, recent, frequent, random, starred, byGenre, byYear or alphabeticalByName"
                ),
            ));
        }
    };
    svc.library().albums(order, Editions::Every, offset, size).await.map_err(|e| internal(&e))
}

async fn dispatch(
    app: &SubsonicState,
    method: Method,
    p: &Params,
    f: Format,
    req: Request,
    device: Option<&DeviceRow>,
) -> Result<Response, SubsonicError> {
    let svc = app.svc();
    // Per-user `starred` dates for whatever is listed (empty for public methods).
    let st = match device {
        Some(d) if method.lists_media() => app.personal.get(svc, d.user.id).await.map_err(|e| internal(&e))?,
        _ => std::sync::Arc::default(),
    };
    Ok(match method {
        Method::Ping => ok(f, None, None),
        Method::Scrobble => {
            scrobble(app, p, need_device(device, "scrobble needs a device")?).await?;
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
            let artists = svc.library().artists().await.map_err(|e| internal(&e))?;
            ok(f, Some("artists"), Some(to_value(&payload::artist_index(&artists, &st))?))
        }
        Method::GetArtist => {
            let Some(SubsonicId::Artist(id)) =
                SubsonicId::find(svc, p.require("id")?).await.map_err(|e| internal(&e))?
            else {
                return Err(SubsonicError::not_found("artist"));
            };
            let mut artist = svc
                .library()
                .artist(id)
                .await
                .map_err(|e| internal(&e))?
                .ok_or_else(|| SubsonicError::not_found("artist"))?;
            let albums = svc.library().albums_by_artist(id, Editions::Every).await.map_err(|e| internal(&e))?;
            // These players list every edition as an album of its own.
            artist.album_count = u32::try_from(albums.len()).unwrap_or(u32::MAX);
            ok(f, Some("artist"), Some(to_value(&payload::artist_with_albums(&artist, &albums, &st))?))
        }
        Method::GetIndexes => folders::indexes(svc, p, f, &st).await?,
        Method::GetMusicDirectory => folders::directory(svc, p, f, &st).await?,
        Method::GetAlbum => album(svc, p, f, &st).await?,
        Method::GetSong => song(svc, p, f, &st).await?,
        Method::List(list) => lists(app, list, p, f, &st, device.map(|d| d.user.id)).await?,
        Method::GetGenres => genres::list(svc, f).await?,
        Method::GetSongsByGenre => genres::songs(svc, p, f, &st).await?,
        Method::GetSimilarSongs => {
            similar::songs(svc, p, f, "similarSongs", need_device(device, "a mix needs a user")?, &st).await?
        }
        Method::GetSimilarSongs2 => {
            similar::songs(svc, p, f, "similarSongs2", need_device(device, "a mix needs a user")?, &st).await?
        }
        Method::GetTopSongs => similar::top(svc, p, f, need_device(device, "plays need a user")?, &st).await?,
        Method::GetArtistInfo => info::artist(svc, p, f, "artistInfo").await?,
        Method::GetArtistInfo2 => info::artist(svc, p, f, "artistInfo2").await?,
        Method::GetAlbumInfo => info::album(svc, p, f).await?,
        Method::GetRandomSongs => random_songs(app, p, f, need_device(device, "a mix needs a user")?, &st).await?,
        Method::Star | Method::Unstar => {
            star(app, p, need_device(device, "star needs a device")?, method == Method::Star).await?;
            ok(f, None, None)
        }
        Method::SetRating => {
            set_rating(app, p, need_device(device, "setRating needs a device")?).await?;
            ok(f, None, None)
        }
        Method::GetStarred | Method::GetStarred2 => {
            starred(svc, f, &st, if method == Method::GetStarred2 { "starred2" } else { "starred" }).await?
        }
        Method::GetPlaylists
        | Method::GetPlaylist
        | Method::CreatePlaylist
        | Method::UpdatePlaylist
        | Method::DeletePlaylist => {
            playlists::answer(svc, method, p, f, need_device(device, "playlists need a device")?, &st).await?
        }
        Method::Stream => stream(app, p, req, false, device.map(|d| (d.user.id, d.id))).await?,
        Method::Download => stream(app, p, req, true, device.map(|d| (d.user.id, d.id))).await?,
        Method::GetCoverArt => cover(app, p, device.map(|d| d.user.id), req).await?,
        Method::GetLyricsBySongId => lyrics::by_song_id(svc, p, f).await?,
        Method::GetLyrics => lyrics::by_name(svc, &app.search, p, f).await?,
        Method::TokenInfo => user::token_info(need_device(device, "tokenInfo needs credentials")?, f)?,
        Method::GetUser => user::get_user(svc, need_device(device, "getUser needs credentials")?, p, f).await?,
        Method::GetUsers => user::get_users(svc, need_device(device, "getUsers needs credentials")?, f).await?,
        Method::StartScan | Method::GetScanStatus => scans::answer(app, method == Method::StartScan, f).await?,
        Method::GetPlayQueue { .. } | Method::SavePlayQueue { .. } => {
            queue::answer(svc, method, p, f, need_device(device, "the play queue is a user's")?, &st).await?
        }
    })
}

/// An album with its songs.
async fn album(svc: Services<'_>, p: &Params, f: Format, st: &Personal) -> Result<Response, SubsonicError> {
    let Some(SubsonicId::Album(id)) = SubsonicId::find(svc, p.require("id")?).await.map_err(|e| internal(&e))? else {
        return Err(SubsonicError::not_found("album"));
    };
    let album =
        svc.library().album(id).await.map_err(|e| internal(&e))?.ok_or_else(|| SubsonicError::not_found("album"))?;
    let tracks = svc.library().album_tracks(id).await.map_err(|e| internal(&e))?;
    Ok(ok(f, Some("album"), Some(to_value(&payload::album_with_songs(&album, &tracks, st))?)))
}

/// One song.
async fn song(svc: Services<'_>, p: &Params, f: Format, st: &Personal) -> Result<Response, SubsonicError> {
    let Some(SubsonicId::Track(id)) = SubsonicId::find(svc, p.require("id")?).await.map_err(|e| internal(&e))? else {
        return Err(SubsonicError::not_found("song"));
    };
    let t = svc.library().track(id).await.map_err(|e| internal(&e))?.ok_or_else(|| SubsonicError::not_found("song"))?;
    Ok(ok(f, Some("song"), Some(to_value(&payload::child(&t, st))?)))
}

/// The album lists and searches, each in its ID3 form and the older one (albums as directories).
async fn lists(
    app: &SubsonicState,
    list: Listing,
    p: &Params,
    f: Format,
    st: &Personal,
    user: Option<UserId>,
) -> Result<Response, SubsonicError> {
    let svc = app.svc();
    Ok(match list {
        Listing::AlbumList2 => {
            let albums = payload::albums(&album_page(svc, p, st, user).await?, st);
            ok(f, Some("albumList2"), Some(serde_json::json!({ "album": to_value(&albums)? })))
        }
        Listing::AlbumList => {
            let albums = payload::album_dirs(&album_page(svc, p, st, user).await?, st);
            ok(f, Some("albumList"), Some(serde_json::json!({ "album": to_value(&albums)? })))
        }
        Listing::Search3 => {
            let (a, al, s) = search_all(&app.search, p).await?;
            ok(f, Some("searchResult3"), Some(to_value(&payload::search_result(&a, &al, &s, st))?))
        }
        Listing::Search2 => {
            let (a, al, s) = search_all(&app.search, p).await?;
            ok(f, Some("searchResult2"), Some(to_value(&payload::search_result2(&a, &al, &s, st))?))
        }
        Listing::Search => search1(&app.search, p, f, st).await?,
    })
}

/// `getRandomSongs` [G-246]: `size` (default 10, at most 500) songs from the user's shuffler
/// (Settings) over the library, within `fromYear`..`toYear` and of `genre` (in any spelling; one
/// the library doesn't have answers no songs, never songs of another genre). One music folder, so
/// `musicFolderId` changes nothing.
async fn random_songs(
    app: &SubsonicState,
    p: &Params,
    f: Format,
    device: &DeviceRow,
    st: &Personal,
) -> Result<Response, SubsonicError> {
    let year = |k: &str| -> Result<Option<i32>, SubsonicError> {
        p.get(k)
            .map(|v| {
                v.parse().map_err(|_| SubsonicError::new(ErrorCode::Generic, format!("{k} must be a year, not `{v}`")))
            })
            .transpose()
    };
    let years = Years { from: year("fromYear")?, to: year("toYear")? };
    let size = p.number("size", 10, 500) as usize;
    let genre = match p.get("genre") {
        Some(name) => Some(genres::named(app.svc(), name).await?),
        None => None,
    };
    let songs = if genre == Some(None) {
        Vec::new()
    } else {
        let among = (years, genre.flatten());
        app.svc().library().mix(device.user.id, among, size, None).await.map_err(|e| internal(&e))?.tracks
    };
    Ok(ok(f, Some("randomSongs"), Some(serde_json::json!({ "song": to_value(&payload::songs(&songs, st))? }))))
}

/// `scrobble`: `id` (repeatable), `time` (ms, repeatable, matched to the ids by position),
/// `submission` (default true). Submissions are listens the app counted, stamped with `time` or,
/// without it, estimated to have started one track length ago (apps report at the end);
/// `submission=false` is "now playing" only, as on Navidrome. An id that names no song is said so once
/// the others are stored: one song gone from the library must not lose the plays sent with it.
async fn scrobble(app: &SubsonicState, p: &Params, device: &DeviceRow) -> Result<(), SubsonicError> {
    let ids: Vec<&str> = p.all("id");
    if ids.is_empty() {
        return Err(SubsonicError::missing("id"));
    }
    let times: Vec<Option<i64>> = p.all("time").iter().map(|t| t.parse().ok()).collect();
    // Checked before anything is stored: a `time` in seconds (read as ms, 1970) or years ahead
    // would make a listen both services refuse.
    let now = chorus_services::scrobble::now();
    for t in times.iter().flatten() {
        chorus_domain::listen::check_listen_time(chorus_domain::time::UnixMs(*t), now)
            .map_err(|why| SubsonicError::new(ErrorCode::Generic, format!("time {t} (ms) is {why}")))?;
    }
    let submission = p.get("submission").is_none_or(|v| !v.eq_ignore_ascii_case("false"));
    let fail = |e: &chorus_services::scrobble::ScrobbleError| {
        warn!(error = %e, "scrobble failed");
        SubsonicError::new(ErrorCode::Generic, "scrobble failed; see the server log")
    };
    let user = device.user.id;
    let mut unknown = false;
    for (i, raw) in ids.iter().enumerate() {
        let Some(SubsonicId::Track(track)) = SubsonicId::find(app.svc(), raw).await.map_err(|e| internal(&e))? else {
            unknown = true;
            continue;
        };
        if submission {
            let at = times.get(i).copied().flatten().map(chorus_domain::time::UnixMs);
            match app.scrobbles.library_listen(user, device.id, track, at).await {
                Ok(_) => {}
                Err(chorus_services::scrobble::ScrobbleError::UnknownTrack(_)) => unknown = true,
                Err(e) => return Err(fail(&e)),
            }
        } else {
            let text = match app.scrobbles.track_text(track).await {
                Ok(t) => t,
                Err(chorus_services::scrobble::ScrobbleError::UnknownTrack(_)) => {
                    unknown = true;
                    continue;
                }
                Err(e) => return Err(fail(&e)),
            };
            let since = chorus_services::scrobble::now();
            app.scrobbles
                .set_now_playing(user, chorus_services::scrobble::NowPlaying { text, device: device.id, since });
        }
    }
    if unknown { Err(SubsonicError::not_found("song")) } else { Ok(()) }
}

/// The user's starred albums, one page (by id: the order they were added to the library).
/// The albums the user played last, or most [G-116].
async fn heard_albums(
    svc: Services<'_>,
    user: Option<UserId>,
    order: HeardOrder,
    offset: u32,
    limit: u32,
) -> Result<Vec<AlbumRow>, SubsonicError> {
    let Some(user) = user else { return Ok(Vec::new()) };
    let q = HeardQuery { order, since: UnixMs(0), owned: None, limit, offset };
    let heard = svc.per_user().heard_albums(user, q).await.map_err(|e| internal(&e))?;
    Ok(heard.into_iter().map(|h| h.item).collect())
}

async fn starred_albums(
    svc: Services<'_>,
    st: &Personal,
    offset: u32,
    size: u32,
) -> Result<Vec<AlbumRow>, SubsonicError> {
    let mut ids: Vec<i64> = st.albums.keys().map(|a| a.raw()).collect();
    ids.sort_unstable();
    let rows = svc.library().album_rows(&ids).await.map_err(|e| internal(&e))?;
    Ok(rows.into_iter().skip(offset as usize).take(size as usize).collect())
}

/// `getStarred2` / `getStarred` (`key`): everything the user starred, in the ID3 shapes.
async fn starred(svc: Services<'_>, f: Format, st: &Personal, key: &str) -> Result<Response, SubsonicError> {
    let sorted = |mut v: Vec<i64>| {
        v.sort_unstable();
        v
    };
    let artists = svc.library().artist_rows(&sorted(st.artists.keys().map(|a| a.raw()).collect())).await;
    let albums = svc.library().album_rows(&sorted(st.albums.keys().map(|a| a.raw()).collect())).await;
    let songs = svc.library().track_rows(&sorted(st.tracks.keys().map(|t| t.raw()).collect())).await;
    let (artists, albums, songs) =
        (artists.map_err(|e| internal(&e))?, albums.map_err(|e| internal(&e))?, songs.map_err(|e| internal(&e))?);
    Ok(ok(f, Some(key), Some(to_value(&payload::starred_lists(&artists, &albums, &songs, st))?)))
}

/// `star` / `unstar`: `id` (songs; an album or artist id is accepted there too), `albumId`,
/// `artistId`, each repeatable. A song is a like of its recording, mirrored to ListenBrainz and
/// Last.fm; unstar clears a love but not a hate. Albums and artists are stars kept in chorus.
/// Every id is checked before anything is written, so a bad id changes nothing.
async fn star(app: &SubsonicState, p: &Params, device: &DeviceRow, on: bool) -> Result<(), SubsonicError> {
    let mut targets = Vec::new();
    for raw in ["id", "albumId", "artistId"].iter().flat_map(|k| p.all(k)) {
        let id = SubsonicId::find(app.svc(), raw)
            .await
            .map_err(|e| internal(&e))?
            .ok_or_else(|| SubsonicError::not_found("song, album or artist"))?;
        let exists = match id {
            SubsonicId::Track(t) => app.svc().library().track(t).await.map(|r| r.is_some()),
            SubsonicId::Album(a) => app.svc().library().album(a).await.map(|r| r.is_some()),
            SubsonicId::Artist(a) => app.svc().library().artist(a).await.map(|r| r.is_some()),
            SubsonicId::Playlist(_) => Ok(false),
        }
        .map_err(|e| internal(&e))?;
        if !exists {
            return Err(SubsonicError::not_found("song, album or artist"));
        }
        targets.push(id);
    }
    if targets.is_empty() {
        return Err(SubsonicError::missing("id"));
    }
    let user = device.user.id;
    let fail = |e: &chorus_services::scrobble::ScrobbleError| {
        warn!(error = %e, "star failed");
        SubsonicError::new(ErrorCode::Generic, "star failed; see the server log")
    };
    for t in targets {
        let r = match t {
            SubsonicId::Track(track) => app.scrobbles.star_track(user, track, on).await.map(drop),
            SubsonicId::Album(album) => app.scrobbles.star_album(user, album, on).await.map(drop),
            SubsonicId::Artist(artist) => app.scrobbles.star_artist(user, artist, on).await.map(drop),
            SubsonicId::Playlist(_) => Ok(()),
        };
        r.map_err(|e| fail(&e))?;
    }
    Ok(())
}

/// `setRating`: `id` (a song, album or artist) and `rating` (0 removes, 1–5 sets). A song's
/// rating is on its recording and an album's on its release group, so every edition shows it.
/// The rating stays in chorus (neither ListenBrainz nor Last.fm has ratings), but a song's 5
/// wins over love/hate (`Stars::feeling_after_rating`, owner 2026-12-11): 5 loves, 1 hates, 2–4
/// clear love and hate, forwarded like any like; 0 (clearing the rating) leaves the feeling.
async fn set_rating(app: &SubsonicState, p: &Params, device: &DeviceRow) -> Result<(), SubsonicError> {
    let svc = app.svc();
    let id = SubsonicId::find(svc, p.require("id")?)
        .await
        .map_err(|e| internal(&e))?
        .ok_or_else(|| SubsonicError::not_found("song, album or artist"))?;
    let raw = p.require("rating")?;
    let stars = raw
        .parse::<u8>()
        .ok()
        .and_then(|n| Stars::from_subsonic(n).ok())
        .ok_or_else(|| SubsonicError::new(ErrorCode::Generic, format!("rating must be 0 to 5, not `{raw}`")))?;
    let user = device.user.id;
    let target = match id {
        // A song's rating may also set a feeling: one service call does both, in one write.
        SubsonicId::Track(track) => {
            return match app.scrobbles.rate_track(user, track, stars).await {
                Ok(_) => Ok(()),
                Err(chorus_services::scrobble::ScrobbleError::UnknownTrack(_)) => {
                    Err(SubsonicError::not_found("song, album or artist"))
                }
                Err(e) => Err(internal(&e)),
            };
        }
        SubsonicId::Album(a) => svc.per_user().release_target(a).await,
        SubsonicId::Artist(a) => svc.library().artist(a).await.map(|r| r.map(|_| Target::Artist(a))),
        SubsonicId::Playlist(_) => Ok(None),
    }
    .map_err(|e| internal(&e))?
    .ok_or_else(|| SubsonicError::not_found("song, album or artist"))?;
    svc.per_user().set_rating(user, target, stars).await.map_err(|e| internal(&e))?;
    Ok(())
}

/// `stream` (original or transcode, per [`decide`]) and `download` (always the original).
/// `user`'s copy pin, if any, chooses the copy (the native stream's rule).
async fn stream(
    app: &SubsonicState,
    p: &Params,
    req: Request,
    download: bool,
    who: Option<(chorus_domain::id::UserId, chorus_domain::id::DeviceId)>,
) -> Result<Response, SubsonicError> {
    let user = who.map(|w| w.0);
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
        // Subsonic apps don't say which network they are on: the rules for every network, and
        // the mobile preset of the stream quality unless the device overrides it (owner, session
        // 010: a phone app is the usual Subsonic client, so data-saving is the safe guess).
        network: chorus_domain::copy_rule::Network::Any,
        preset_network: chorus_domain::copy_rule::Network::Mobile,
        device: who.map(|w| w.1),
    };
    match app
        .svc()
        .library()
        .plan_stream(Media { transcoder: &app.transcoder, discover: &app.discover }, id, user, wish)
        .await
    {
        Ok(planned) => Ok(playback::http::respond(planned, req).await),
        Err(PlaybackError::NotFound) => Err(SubsonicError::not_found("file")),
        Err(e) => {
            warn!(error = %e, "stream failed");
            Err(SubsonicError::new(ErrorCode::Generic, "streaming failed; see the server log"))
        }
    }
}

/// `search3` and `search2`: artists, albums and songs, each paged on its own.
async fn search_all(
    s: &chorus_services::search::Search,
    p: &Params,
) -> Result<(Vec<ArtistRow>, Vec<AlbumRow>, Vec<TrackRow>), SubsonicError> {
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
    Ok((artists, albums, songs))
}

/// `search` (Subsonic 1.0): songs matching `any`, or `artist`, `album` and `title` together
/// (their words joined: every word must match somewhere), paged by `count` and `offset`.
/// `newerThan` is not supported and ignored.
async fn search1(
    s: &chorus_services::search::Search,
    p: &Params,
    f: Format,
    st: &Personal,
) -> Result<Response, SubsonicError> {
    let q = match p.get("any") {
        Some(any) => any.to_owned(),
        None => ["artist", "album", "title"].iter().filter_map(|k| p.get(k)).collect::<Vec<_>>().join(" "),
    };
    let offset = p.number("offset", 0, u32::MAX);
    let songs = s.tracks(&q, p.number("count", 20, 5000), offset).await.map_err(|e| internal(&e))?;
    Ok(ok(f, Some("searchResult"), Some(to_value(&payload::search_result1(offset, &songs, st))?)))
}

/// Cover art (chorus-services `art`): the embedded front cover, another embedded picture, the
/// folder image, then a fetched one; an artist's id answers their portrait, a playlist's its first covers in one; `size` serves a cached thumbnail (rounded up to 64…1024 px, never upscaled).
async fn cover(app: &SubsonicState, p: &Params, user: Option<UserId>, req: Request) -> Result<Response, SubsonicError> {
    let size = p.get("size").and_then(|v| v.parse().ok());
    let album = match SubsonicId::find(app.svc(), p.require("id")?).await.map_err(|e| internal(&e))? {
        Some(SubsonicId::Artist(a)) => {
            let path = app.svc().library().portrait(&app.art, a, size).await.map_err(|e| internal(&e))?;
            return image(path, req).await;
        }
        Some(SubsonicId::Playlist(list)) => {
            let seen = match user {
                Some(u) => app.svc().playlists().playlist_access(u, list).await.map_err(|e| internal(&e))?,
                None => None,
            };
            seen.ok_or_else(|| SubsonicError::not_found("cover art"))?;
            let path = app.svc().library().playlist_cover(&app.art, list, size).await.map_err(|e| internal(&e))?;
            return image(path, req).await;
        }
        Some(SubsonicId::Album(id)) => id,
        Some(SubsonicId::Track(t)) => {
            app.svc()
                .library()
                .track(t)
                .await
                .map_err(|e| internal(&e))?
                .ok_or_else(|| SubsonicError::not_found("cover art"))?
                .album_id
        }
        _ => return Err(SubsonicError::not_found("cover art")),
    };
    image(app.svc().library().cover(&app.art, album, size).await.map_err(|e| internal(&e))?, req).await
}

async fn image(path: Option<std::path::PathBuf>, req: Request) -> Result<Response, SubsonicError> {
    match path {
        Some(path) => Ok(playback::http::cover(path, req, playback::http::Keep::Day).await),
        None => Err(SubsonicError::not_found("cover art")),
    }
}
