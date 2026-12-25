//! chorus-subsonic: the OpenSubsonic adapter for third-party players (Symfonium, Feishin, Tempus…).
//!
//! Subsonic 1.16.1 + OpenSubsonic. **M1 scope** (the owner chose "OpenSubsonic first"): browse
//! (`getArtists`, `getArtist`, `getAlbum`, `getSong`, `getAlbumList2`, `getMusicFolders`),
//! `search3` (ranked by chorus-search; the older `getAlbumList`, `search2` and `search` are the
//! same reads in the non-ID3 shapes, albums as directories; songs of the streaming providers follow
//! the library's, [`found`]), `getIndexes` and `getMusicDirectory`
//! ([`folders`]), `getRandomSongs` (the user's shuffler), `getGenres`, `getSongsByGenre` ([`genres`]), `getArtistInfo(2)` and `getAlbumInfo(2)` ([`info`]), `stream` (original with HTTP Range, or a cached ffmpeg transcode for
//! `maxBitRate`/`format`, `timeOffset` supported), `download` (always the original; an album or a playlist as one ZIP), `getCoverArt`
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

mod audio;
mod bookmarks;
mod deciding;
mod folders;
mod found;
mod genres;
mod ids;
mod info;
mod lyrics;
mod payload;
mod playlists;
mod plays;
mod queue;
pub mod response;
mod scans;
mod similar;
mod user;

use std::cmp::Reverse;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, Query, Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::any;
use chorus_domain::id::UserId;
use chorus_domain::rating::{Stars, Target};
use chorus_domain::time::UnixMs;
use chorus_services::model::{AlbumOrder, AlbumRow, DeviceRow, Editions, HeardOrder, HeardQuery, Personal, Years};
use chorus_services::playback;
use chorus_services::scrobble::now;
use chorus_services::transcode::Transcoder;
use chorus_services::{Services, Store};
use tokio::sync::Notify;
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
    /// Which songs most people play of an artist (docs/design/RADIO.md).
    pub map: Option<Map>,
    /// Told when an app asked for the best-known songs of an artist (chorus-services `around`): some may be wanted.
    pub tops_asked: Arc<Notify>,
    /// Cover art copies and thumbnails (chorus-services `art`).
    pub art: chorus_services::art::ArtCache,
    /// Listens and "now playing" (chorus-services `scrobble`).
    pub scrobbles: chorus_services::scrobble::Scrobbles,
    /// Each user's stars, loves and ratings, cached until one of them (or the library) changes.
    pub personal: chorus_services::per_user::PersonalCache,
    /// The shuffled lists apps page through.
    pub lists: Lists,
    /// The server's one scan handle, shared with the native API.
    pub scans: chorus_services::scans::Scans,
}

use chorus_services::discover::Discover;
use chorus_services::listing::{FirstPage, ListKind, ListSort, ListWish, Lists};
use chorus_services::radio::Map;

impl SubsonicState {
    /// The state over these parts, with an empty per-user marks cache.
    pub fn new(
        store: Store,
        search: chorus_services::search::Search,
        auth: Authenticator,
        media: (Transcoder, chorus_services::art::ArtCache, Discover, Option<Map>),
        scrobbles: chorus_services::scrobble::Scrobbles,
        scans: chorus_services::scans::Scans,
    ) -> Self {
        let (transcoder, art, discover, map) = media;
        let personal = chorus_services::per_user::PersonalCache::default();
        Self {
            store,
            search,
            auth,
            transcoder,
            discover,
            map,
            tops_asked: Arc::default(),
            art,
            scrobbles,
            personal,
            lists: Lists::default(),
            scans,
        }
    }

    /// The use cases. Every read and write goes through here: this is the only place in the
    /// adapter that touches the store field (`tests/layers.rs` checks).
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
    GetTranscodeDecision,
    GetTranscodeStream,
    Download,
    GetCoverArt,
    Scrobble,
    ReportPlayback,
    GetNowPlaying,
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
    /// Places in songs [G-030].
    GetBookmarks,
    CreateBookmark,
    DeleteBookmark,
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
            "getTranscodeDecision" => Self::GetTranscodeDecision,
            "getTranscodeStream" => Self::GetTranscodeStream,
            "download" => Self::Download,
            "getCoverArt" => Self::GetCoverArt,
            "scrobble" => Self::Scrobble,
            "reportPlayback" => Self::ReportPlayback,
            "getNowPlaying" => Self::GetNowPlaying,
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
            "getBookmarks" => Self::GetBookmarks,
            "createBookmark" => Self::CreateBookmark,
            "deleteBookmark" => Self::DeleteBookmark,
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
            | Self::GetNowPlaying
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
            | Self::CreateBookmark
            | Self::DeleteBookmark
            | Self::SavePlayQueue { .. } => Kind::Personal,
            Self::GetPlaylist | Self::CreatePlaylist | Self::GetPlayQueue { .. } | Self::GetBookmarks => {
                Kind::PersonalSongs
            }
            Self::Stream
            | Self::GetTranscodeDecision
            | Self::GetTranscodeStream
            | Self::Download
            | Self::GetCoverArt => Kind::Media,
            Self::Scrobble | Self::ReportPlayback => Kind::Scrobble,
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

    /// Whether the caller uses the songs it names: one that only a provider has gets its row then.
    /// Reading about a song isn't using it, and taking a mark off it needs none.
    const fn uses_songs(self) -> bool {
        matches!(
            self,
            Self::Stream
                | Self::GetTranscodeDecision
                | Self::GetTranscodeStream
                | Self::Download
                | Self::Scrobble
                | Self::ReportPlayback
                | Self::Star
                | Self::SetRating
                | Self::CreatePlaylist
                | Self::UpdatePlaylist
                | Self::CreateBookmark
                | Self::SavePlayQueue { .. }
        )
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
    if p.get("f") == Some("jsonp") {
        return match p.require("callback").and_then(response::callback) {
            Ok(name) => response::call(name, answer(&app, &method, &p, Format::Json, req).await).await,
            Err(e) => response::error(Format::Json, &e),
        };
    }
    let format = Format::from_param(p.get("f"));
    answer(&app, &method, &p, format, req).await
}

async fn answer(app: &SubsonicState, method: &str, p: &Params, format: Format, req: Request) -> Response {
    let Some(m) = Method::parse(method) else {
        let err = SubsonicError::new(ErrorCode::Generic, format!("`{method}` is not implemented by chorus yet"));
        let mut resp = response::error(format, &err);
        *resp.status_mut() = StatusCode::NOT_FOUND;
        return resp;
    };
    let device = match authorise(app, m.access(), p).await {
        Ok(d) => d,
        Err(e) => return response::error(format, &e),
    };
    let done = Box::pin(async {
        if let Some(d) = device.as_ref().filter(|_| m.uses_songs()) {
            found::place(app, p, d).await;
        }
        dispatch(app, m, p, format, req, device.as_ref()).await
    });
    let done = match device.as_ref() {
        Some(d) => app.svc().as_seen_by(d.user.id, done).await.unwrap_or_else(|e| Err(internal(&e))),
        None => done.await,
    };
    match done {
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
    app: &SubsonicState,
    p: &Params,
    st: &Personal,
    device: Option<&DeviceRow>,
) -> Result<Vec<AlbumRow>, SubsonicError> {
    let (svc, user) = (app.svc(), device.map(|d| d.user.id));
    let (offset, size) = (p.number("offset", 0, u32::MAX), p.number("size", 10, 500));
    let order = match p.require("type")? {
        "starred" => return starred_albums(svc, st, offset, size).await,
        "highest" => return rated_albums(svc, st, offset, size).await,
        "recent" => return heard_albums(svc, user, HeardOrder::Recent, offset, size).await,
        "frequent" => return heard_albums(svc, user, HeardOrder::Most, offset, size).await,
        "newest" => AlbumOrder::Newest,
        "alphabeticalByName" => AlbumOrder::AlphabeticalByName,
        "alphabeticalByArtist" => AlbumOrder::AlphabeticalByArtist,
        "random" => return shuffled_albums(app, need_device(device, "a shuffle is a device's")?, offset, size).await,
        "byGenre" => return genres::albums(svc, p, offset, size).await,
        "byYear" => {
            let years = (year(p, "fromYear")?, year(p, "toYear")?);
            return svc.library().albums_of_years(years, Editions::Every, offset, size).await.map_err(|e| internal(&e));
        }
        other => {
            return Err(SubsonicError::new(
                ErrorCode::Generic,
                format!(
                    "album list type `{other}` is unknown; use newest, recent, frequent, highest, random, starred, byGenre, byYear, alphabeticalByName or alphabeticalByArtist"
                ),
            ));
        }
    };
    svc.library().albums(order, Editions::Every, offset, size).await.map_err(|e| internal(&e))
}

/// A page of the albums in a random order, which later pages go on with.
async fn shuffled_albums(
    app: &SubsonicState,
    device: &DeviceRow,
    offset: u32,
    size: u32,
) -> Result<Vec<AlbumRow>, SubsonicError> {
    let wish = ListWish { sorts: vec![(ListSort::Random, false)], ..ListWish::default() };
    let (who, page) = ((device.user.id, device.id), (offset as usize, size as usize));
    let dealt = app.lists.deal(app.svc(), who, ListKind::Albums, wish, page, FirstPage::ShufflesAnew).await;
    let ids = dealt.map_err(|e| internal(&e))?.ids;
    app.svc().library().album_rows(&ids).await.map_err(|e| internal(&e))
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
    let pictures = info::Pictures { key: &app.auth.key, device, headers: req.headers() };
    let opened = |p| Opened::of(app, p, f, &st, device);
    Ok(match method {
        Method::Ping => ok(f, None, None),
        Method::Scrobble => {
            plays::scrobble(app, p, need_device(device, "scrobble needs a device")?).await?;
            ok(f, None, None)
        }
        Method::ReportPlayback => {
            plays::report(app, p, need_device(device, "reportPlayback needs a device")?).await?;
            ok(f, None, None)
        }
        Method::GetNowPlaying => {
            let playing = plays::now_playing(app, need_device(device, "getNowPlaying needs a device")?, &st).await?;
            ok(f, Some("nowPlaying"), Some(playing))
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
        Method::GetArtist => artist(&opened(p)?).await?,
        Method::GetIndexes => folders::indexes(svc, p, f, &st).await?,
        Method::GetMusicDirectory => folders::directory(&opened(p)?).await?,
        Method::GetAlbum => album(&opened(p)?).await?,
        Method::GetSong => song(app, p, f, &st).await?,
        Method::List(list) => lists(app, list, p, f, &st, device).await?,
        Method::GetGenres => genres::list(svc, f).await?,
        Method::GetSongsByGenre => genres::songs(svc, p, f, &st).await?,
        Method::GetSimilarSongs => {
            similar::songs(svc, p, f, "similarSongs", need_device(device, "a mix needs a user")?, &st).await?
        }
        Method::GetSimilarSongs2 => {
            similar::songs(svc, p, f, "similarSongs2", need_device(device, "a mix needs a user")?, &st).await?
        }
        Method::GetTopSongs => similar::top(app, p, f, need_device(device, "plays need a user")?, &st).await?,
        Method::GetArtistInfo | Method::GetArtistInfo2 => {
            let element = if method == Method::GetArtistInfo { "artistInfo" } else { "artistInfo2" };
            let user = need_device(device, "whom they turned away is a user's")?.user.id;
            info::artist(svc, user, p, f, element, &pictures).await?
        }
        Method::GetAlbumInfo => info::album(svc, p, f, &pictures).await?,
        Method::GetRandomSongs => random_songs(app, p, f, need_device(device, "a mix needs a user")?, &st).await?,
        Method::Star | Method::Unstar | Method::SetRating | Method::CreateBookmark | Method::DeleteBookmark => {
            mark(app, method, p, need_device(device, "marks are a user's")?).await?;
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
        Method::Stream => audio::stream(app, p, req, false, device.map(audio::who)).await?,
        Method::GetTranscodeDecision => deciding::decision(app, p, f, device.map(audio::who), req).await?,
        Method::GetTranscodeStream => deciding::made(app, p, device.map(audio::who), req).await,
        Method::Download => audio::download(app, p, req, device).await?,
        Method::GetCoverArt => cover(app, p, device.map(|d| d.user.id), req).await?,
        Method::GetLyricsBySongId => lyrics::by_song_id(svc, device.map(|d| d.user.id), p, f).await?,
        Method::GetLyrics => lyrics::by_name(svc, &app.search, device.map(|d| d.user.id), p, f).await?,
        Method::TokenInfo => user::token_info(need_device(device, "tokenInfo needs credentials")?, f)?,
        Method::GetUser => user::get_user(svc, need_device(device, "getUser needs credentials")?, p, f).await?,
        Method::GetUsers => user::get_users(svc, need_device(device, "getUsers needs credentials")?, f).await?,
        Method::StartScan | Method::GetScanStatus => scans::answer(app, method == Method::StartScan, f).await?,
        Method::GetPlayQueue { .. } | Method::SavePlayQueue { .. } => {
            queue::answer(svc, method, p, f, need_device(device, "the play queue is a user's")?, &st).await?
        }
        Method::GetBookmarks => bookmarks::list(svc, f, need_device(device, "bookmarks are a user's")?, &st).await?,
    })
}

/// A method that changes something of the user's own and answers nothing.
async fn mark(app: &SubsonicState, method: Method, p: &Params, device: &DeviceRow) -> Result<(), SubsonicError> {
    match method {
        Method::Star | Method::Unstar => star(app, p, device, method == Method::Star).await,
        Method::SetRating => set_rating(app, p, device).await,
        Method::CreateBookmark => bookmarks::put(app.svc(), p, device).await,
        Method::DeleteBookmark => bookmarks::remove(app.svc(), p, device).await,
        _ => Err(SubsonicError::new(ErrorCode::Generic, "not a mark")),
    }
}

/// An album or artist an app opens, by its id.
pub(crate) struct Opened<'a> {
    pub(crate) app: &'a SubsonicState,
    pub(crate) raw: &'a str,
    pub(crate) f: Format,
    pub(crate) st: &'a Personal,
    pub(crate) device: Option<&'a DeviceRow>,
}

impl<'a> Opened<'a> {
    fn of(
        app: &'a SubsonicState,
        p: &'a Params,
        f: Format,
        st: &'a Personal,
        device: Option<&'a DeviceRow>,
    ) -> Result<Self, SubsonicError> {
        Ok(Self { app, raw: p.require("id")?, f, st, device })
    }

    /// What of the library the id names today.
    pub(crate) async fn named(&self) -> Result<Option<SubsonicId>, SubsonicError> {
        SubsonicId::find(self.app.svc(), self.raw).await.map_err(|e| internal(&e))
    }
}

async fn artist(page: &Opened<'_>) -> Result<Response, SubsonicError> {
    let (svc, f, st) = (page.app.svc(), page.f, page.st);
    let Some(SubsonicId::Artist(id)) = page.named().await? else {
        let open = found::artist(page.app, page.raw, page.device).await?;
        return Ok(ok(f, Some("artist"), Some(to_value(&payload::found_artist_with_albums(&open, now()))?)));
    };
    let mut artist =
        svc.library().artist(id).await.map_err(|e| internal(&e))?.ok_or_else(|| SubsonicError::not_found("artist"))?;
    let albums = svc.library().albums_that_play(id).await.map_err(|e| internal(&e))?;
    // These players list every edition as an album of its own.
    artist.album_count = u32::try_from(albums.len()).unwrap_or(u32::MAX);
    Ok(ok(f, Some("artist"), Some(to_value(&payload::artist_with_albums(&artist, &albums, st))?)))
}

/// An album with its songs.
async fn album(page: &Opened<'_>) -> Result<Response, SubsonicError> {
    let (svc, f, st) = (page.app.svc(), page.f, page.st);
    let Some(SubsonicId::Album(id)) = page.named().await? else {
        let open = found::album(page.app, page.raw, page.device).await?;
        return Ok(ok(f, Some("album"), Some(to_value(&payload::found_album(&open.album, &open.songs, now()))?)));
    };
    let album =
        svc.library().album(id).await.map_err(|e| internal(&e))?.ok_or_else(|| SubsonicError::not_found("album"))?;
    let tracks = svc.library().album_tracks(id).await.map_err(|e| internal(&e))?;
    Ok(ok(f, Some("album"), Some(to_value(&payload::album_with_songs(&album, &tracks, st))?)))
}

/// One song.
async fn song(app: &SubsonicState, p: &Params, f: Format, st: &Personal) -> Result<Response, SubsonicError> {
    let (svc, raw) = (app.svc(), p.require("id")?);
    let Some(SubsonicId::Track(id)) = SubsonicId::find(svc, raw).await.map_err(|e| internal(&e))? else {
        let shown = found::shown(app, raw).ok_or_else(|| SubsonicError::not_found("song"))?;
        return Ok(ok(f, Some("song"), Some(to_value(&payload::found(&shown))?)));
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
    device: Option<&DeviceRow>,
) -> Result<Response, SubsonicError> {
    Ok(match list {
        Listing::AlbumList2 => {
            let albums = payload::albums(&album_page(app, p, st, device).await?, st);
            ok(f, Some("albumList2"), Some(serde_json::json!({ "album": to_value(&albums)? })))
        }
        Listing::AlbumList => {
            let albums = payload::album_dirs(&album_page(app, p, st, device).await?, st);
            ok(f, Some("albumList"), Some(serde_json::json!({ "album": to_value(&albums)? })))
        }
        Listing::Search3 => {
            let found = found::search(app, p, st, device).await?;
            ok(f, Some("searchResult3"), Some(to_value(&payload::search_result(found))?))
        }
        Listing::Search2 => {
            let found = found::search(app, p, st, device).await?;
            ok(f, Some("searchResult2"), Some(to_value(&payload::search_result2(found))?))
        }
        Listing::Search => search1(app, p, f, st, device).await?,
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

/// The albums the user played last, or most [G-116].
async fn heard_albums(
    svc: Services<'_>,
    user: Option<UserId>,
    order: HeardOrder,
    offset: u32,
    limit: u32,
) -> Result<Vec<AlbumRow>, SubsonicError> {
    let Some(user) = user else { return Ok(Vec::new()) };
    let q = HeardQuery { order, since: UnixMs(0), until: UnixMs(i64::MAX), owned: None, limit, offset };
    let heard = svc.per_user().heard_albums(user, q).await.map_err(|e| internal(&e))?;
    Ok(heard.into_iter().map(|h| h.item).collect())
}

/// The user's starred albums, one page (by id: the order they were added to the library).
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

/// The albums the user rated, the best first (then in the order they were added), one page.
async fn rated_albums(
    svc: Services<'_>,
    st: &Personal,
    offset: u32,
    size: u32,
) -> Result<Vec<AlbumRow>, SubsonicError> {
    let mut rated: Vec<_> = st.album_ratings.iter().map(|(album, stars)| (Reverse(stars.get()), album.raw())).collect();
    rated.sort_unstable();
    let page: Vec<i64> = rated.into_iter().skip(offset as usize).take(size as usize).map(|(_, id)| id).collect();
    let mut rows = svc.library().album_rows(&page).await.map_err(|e| internal(&e))?;
    rows.sort_by_cached_key(|row| page.iter().position(|id| *id == row.id.raw()));
    Ok(rows)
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

/// `search` (Subsonic 1.0): songs matching `any`, or `artist`, `album` and `title` together
/// (their words joined: every word must match somewhere), paged by `count` and `offset`.
/// `newerThan` is not supported and ignored.
async fn search1(
    app: &SubsonicState,
    p: &Params,
    f: Format,
    st: &Personal,
    device: Option<&DeviceRow>,
) -> Result<Response, SubsonicError> {
    let q = match p.get("any") {
        Some(any) => any.to_owned(),
        None => ["artist", "album", "title"].iter().filter_map(|k| p.get(k)).collect::<Vec<_>>().join(" "),
    };
    let page = found::Page { count: p.number("count", 20, 5000), offset: p.number("offset", 0, u32::MAX) };
    let songs = found::songs(app, &q, page, st, device).await?;
    Ok(ok(f, Some("searchResult"), Some(to_value(&payload::search_result1(page.offset, songs))?)))
}

/// Cover art (chorus-services `art`): the embedded front cover, another embedded picture, the
/// folder image, then a fetched one; an artist's id answers their portrait, a playlist's its first covers in one, a found song's the provider's picture; `size` serves a cached thumbnail (rounded up to 64…1024 px, never upscaled).
async fn cover(app: &SubsonicState, p: &Params, user: Option<UserId>, req: Request) -> Result<Response, SubsonicError> {
    let size = p.get("size").and_then(|v| v.parse().ok());
    let raw = p.require("id")?;
    let album = match SubsonicId::find(app.svc(), raw).await.map_err(|e| internal(&e))? {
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
        None => return image(found::picture(app, raw, size).await, req).await,
    };
    let mut path = app.svc().library().cover(&app.art, album, size).await.map_err(|e| internal(&e))?;
    if path.is_none() {
        // A found song's own picture is fetched after the song got its row.
        path = found::picture(app, raw, size).await;
    }
    image(path, req).await
}

async fn image(path: Option<std::path::PathBuf>, req: Request) -> Result<Response, SubsonicError> {
    match path {
        Some(path) => Ok(playback::http::cover(path, req, playback::http::Keep::Day).await),
        None => Err(SubsonicError::not_found("cover art")),
    }
}
