//! chorus-api: the native API adapter: JSON REST + a WebSocket (change-log pushes, Chorus
//! Connect), described with OpenAPI (see [`openapi`]) so the TypeScript and Kotlin clients are
//! generated. DTOs live in chorus-wire (shared with client-core) and are separate from store rows.
//!
//! **Authorisation is a type.** Every `/api` handler takes an [`Authed<S>`] extractor, where `S`
//! is a chorus-domain scope type (`LibraryScope`, `AdminScope`…). A handler without one has no
//! caller identity at all, and the extractor refuses requests whose principal lacks `S::SCOPE`. A
//! principal is a browser session (cookie) or a device (`Authorization: Bearer chk_…`).
//!
//! **Login routes** (`/auth/*`, `/api/auth/*`) are in [`login`]; which ones a server offers
//! depends on its deployment mode ([`mode`]).

pub mod accounts;
pub mod ahead;
mod alerts;
mod apps;
mod bandcamp;
mod batch;
pub mod catalog;
pub mod client_addr;
mod composers;
mod copy_pins;
mod copy_rules;
pub mod curation;
mod discogs;
pub mod discover;
mod discs;
mod downloads;
pub mod edits;
mod exports;
pub mod extract;
mod feeds;
pub mod found;
mod genres;
mod heard;
pub mod imports;
mod info;
mod labels;
mod libraries;
pub mod library;
mod library_dirs;
pub mod likes;
pub mod links;
pub mod listenbrainz;
pub mod login;
pub mod lyrics;
mod media;
pub mod metadata;
mod mixes;
pub mod mode;
mod moves;
pub mod openapi;
mod own_data;
mod own_songs;
pub mod pairing;
pub mod per_user;
pub mod playlists;
pub mod plays;
pub mod ports;
pub mod queue;
pub mod radio;
pub mod recommend;
mod reports;
mod romanise;
mod series;
mod service_call;
pub mod settings;
pub mod sinks;
mod snapshot;
mod song;
pub mod status;
pub mod sync;
mod tag_writes;
#[cfg(feature = "test-util")]
pub mod testutil;
mod uploads;
mod wanted;
pub mod whole;

use std::marker::PhantomData;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::Router;
use axum::extract::{ConnectInfo, FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use chorus_auth::oidc::Oidc;
use chorus_auth::{SESSION_MAX_AGE_MS, SESSION_TTL_MS, ServerKey, hash_api_key};
use chorus_domain::scope::{RequiredScope, Scope, presets};
use chorus_services::model::{DeviceRow, Once, Reached, Says, UserRow};
use chorus_services::transcode::Transcoder;
use chorus_services::{Services, Store};
pub use chorus_wire::error::ErrorBody;
use chorus_wire::login::{Me, Via};
use tracing::{info, warn};
use utoipa::OpenApi;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::mode::Deployment;
use crate::service_call::service_err;

/// The session cookie's name. `__Host-` (when secure) pins it to this host, path `/`, HTTPS only.
const COOKIE_SECURE: &str = "__Host-chorus_session";
const COOKIE_PLAIN: &str = "chorus_session";

/// What the API needs.
#[derive(Debug)]
pub struct ApiState {
    pub store: Store,
    /// Ranked search (chorus-services `search`).
    pub search: chorus_services::search::Search,
    pub transcoder: Transcoder,
    /// Cover art copies and thumbnails (chorus-services `art`).
    pub art: chorus_services::art::ArtCache,
    /// Signs stream and cover URLs.
    pub key: ServerKey,
    /// The deployment mode and what it needs (see [`mode`]).
    pub deployment: Deployment,
    /// Chorus Connect's live state (presence, the active player).
    pub connect: chorus_services::connect::Hub,
    /// Secure cookies (`__Host-`, `Secure`). Off only for plain-HTTP development on loopback.
    pub secure_cookies: bool,
    /// `scheme://host[:port]` of `--public-url`: the only `Origin` a browser session may open the
    /// event socket from (see [`origin_of`]).
    pub public_origin: String,
    /// Bumped on every logout, so open event sockets re-check their credentials at once.
    pub logouts: tokio::sync::watch::Sender<u64>,
    /// Device logins: native pairing and the IdP device flow (see [`pairing`]).
    pub device_login: pairing::DeviceLogin,
    /// Play events and listens (see [`plays`]).
    pub scrobbles: chorus_services::scrobble::Scrobbles,
    /// Proxies whose `X-Forwarded-For` names the client (see [`client_addr`]).
    pub forwarded_for: client_addr::ForwardedFor,
    /// Library scans started over the API, one at a time (see [`curation`]).
    pub scans: chorus_services::scans::Scans,
    /// What the `chorusd` binary plugs in: sink credential checks, listen imports (see [`ports`]).
    pub ports: ports::Ports,
    /// The server settings in force; the background loops watch it (see [`settings`]).
    pub server_settings: tokio::sync::watch::Sender<chorus_domain::settings::ServerSettings>,
    /// The stream providers and the extractor (chorus-services `discover`; `Discover::none()`
    /// when this server runs no discovery).
    pub discover: chorus_services::discover::Discover,
    /// Lists in the orders that are worked out rather than read from an index (year, length, plays, stars).
    pub lists: chorus_services::listing::Lists,
    /// Music people send into their libraries.
    pub uploads: chorus_services::uploads::Uploads,
    pub bandcamp: chorus_services::bandcamp::Purchases,
    /// What the server does by itself, and how each job last went.
    pub background: chorus_services::background::Background,
    /// Pages loaded before somebody opens them.
    pub ahead: ahead::Ahead,
}

/// The origin (`scheme://host[:port]`, lowercase) of an `http(s)` URL; `None` if it isn't one.
pub fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let authority = rest.split(['/', '?', '#']).next().filter(|a| !a.is_empty() && !a.contains('@'))?;
    matches!(scheme.as_str(), "http" | "https").then(|| format!("{scheme}://{}", authority.to_ascii_lowercase()))
}

impl ApiState {
    /// The server's own id, from its key: the same after every start and at every address, another for every server.
    pub fn server_id(&self) -> String {
        let id = hash_api_key(&chorus_auth::sign_token(&self.key, "jellyfin-server-id", b"1"));
        hex::encode(&id[..16])
    }

    const fn cookie_name(&self) -> &'static str {
        if self.secure_cookies { COOKIE_SECURE } else { COOKIE_PLAIN }
    }

    /// What playback delivers with.
    const fn media(&self) -> chorus_services::playback::Media<'_> {
        chorus_services::playback::Media { transcoder: &self.transcoder, discover: &self.discover }
    }

    /// The identity provider, in the OIDC modes.
    pub const fn oidc(&self) -> Option<&Arc<chorus_auth::at_idp::AtIdp<Oidc>>> {
        self.deployment.oidc()
    }

    /// The use cases. Every read and write goes through here: this is the only place in the
    /// adapter that touches the store field (`tests/layers.rs` checks).
    pub const fn svc(&self) -> Services<'_> {
        Services::new(&self.store)
    }
}

/// Every documented route, each registered with its OpenAPI path item in one call (see
/// [`openapi`]). Add routes here, never with a bare `.route`.
fn documented() -> OpenApiRouter<Arc<ApiState>> {
    OpenApiRouter::with_openapi(openapi::ApiDoc::openapi())
        .routes(routes!(login::methods))
        .routes(routes!(login::oidc_login))
        .routes(routes!(login::oidc_callback))
        .routes(routes!(login::password_login))
        .routes(routes!(login::token))
        .routes(routes!(login::logout))
        .routes(routes!(me))
        .routes(routes!(pairing::device_start))
        .routes(routes!(pairing::device_pending))
        .routes(routes!(pairing::device_approve))
        .routes(routes!(pairing::device_deny))
        .routes(routes!(pairing::device_token))
        .routes(routes!(pairing::oidc_device_exchange))
        .merge(library_routes())
        .routes(routes!(queue::get, queue::edit))
        .routes(routes!(queue::past))
        .routes(routes!(radio::get, radio::start, radio::control, radio::stop))
        .routes(routes!(radio::taste, radio::forget_taste))
        .routes(routes!(radio::say_artist, radio::forget_artist))
        .routes(routes!(radio::say_genre))
        .routes(routes!(queue::past_songs))
        .routes(routes!(plays::post_events))
        .routes(routes!(plays::listens))
        .routes(routes!(plays::playing_now))
        .routes(routes!(apps::steer))
        .routes(routes!(apps::hand))
        .routes(routes!(apps::take))
        .routes(routes!(heard::heard_albums))
        .routes(routes!(heard::heard_songs))
        .routes(routes!(heard::heard_artists))
        .routes(routes!(heard::play_counts))
        .routes(routes!(heard::song_played))
        .routes(routes!(heard::artist_played))
        .routes(routes!(heard::listen_stats))
        .routes(routes!(heard::listen_recap))
        .routes(routes!(likes::list))
        .routes(routes!(likes::put, likes::delete))
        .routes(routes!(likes::delete_listen))
        .merge(playlist_routes())
        // per-user marks (A6)
        .routes(routes!(per_user::stars))
        .routes(routes!(per_user::star, per_user::unstar))
        .routes(routes!(per_user::ratings))
        .routes(routes!(per_user::rate, per_user::unrate))
        .routes(routes!(wanted::wanted, wanted::want_album))
        .routes(routes!(wanted::forget_wanted))
        .routes(routes!(wanted::follow_artist))
        .routes(routes!(wanted::unfollow_artist))
        .routes(routes!(per_user::exclusions))
        .routes(routes!(per_user::exclude, per_user::include))
        .routes(routes!(per_user::journal))
        .routes(routes!(per_user::undo_journal))
        .routes(routes!(settings::get, settings::patch))
        .routes(routes!(copy_pins::list))
        .routes(routes!(copy_pins::set, copy_pins::clear))
        .routes(routes!(copy_rules::list, copy_rules::set))
        .routes(routes!(copy_rules::delete))
        .routes(routes!(tag_writes::list, tag_writes::preview))
        .routes(routes!(tag_writes::held))
        .routes(routes!(tag_writes::folders))
        .routes(routes!(tag_writes::get))
        .routes(routes!(tag_writes::apply))
        .routes(routes!(tag_writes::undo))
        .routes(routes!(tag_writes::undo_files))
        .routes(routes!(moves::list, moves::preview))
        .routes(routes!(moves::rules))
        .routes(routes!(moves::check))
        .routes(routes!(moves::get))
        .routes(routes!(moves::apply))
        .routes(routes!(moves::undo))
        .merge(accounts_routes())
        .routes(routes!(links::unlinked))
        .routes(routes!(links::suspicious))
        .routes(routes!(links::link, links::unlink))
        .routes(routes!(links::find))
        .routes(routes!(romanise::romanise))
        .routes(routes!(links::resolve))
        .routes(routes!(sync::changes))
        .routes(routes!(batch::batch))
        .routes(routes!(sync::events))
        // bulk snapshots for client mirrors (MIRROR.md)
        .routes(routes!(snapshot::release_groups))
        .routes(routes!(snapshot::releases))
        .routes(routes!(snapshot::recordings))
        .routes(routes!(snapshot::recording_copies))
        .routes(routes!(snapshot::artists))
        .routes(routes!(snapshot::sums))
        .routes(routes!(snapshot::tell_kept))
        .merge(media_routes())
        .merge(curation_routes())
        .merge(discover_routes())
}

/// Browsing the library, where its facts come from, and correcting them by hand.
fn library_routes() -> OpenApiRouter<Arc<ApiState>> {
    OpenApiRouter::new()
        .routes(routes!(library::artists))
        .routes(routes!(library::artist, edits::edit_artist))
        .routes(routes!(library::artist_appears_on))
        .routes(routes!(info::choose_artist_picture, info::unchoose_artist_picture))
        .routes(routes!(info::choose_album_cover, info::unchoose_album_cover))
        .routes(routes!(library::albums))
        .routes(routes!(library::album))
        .routes(routes!(library::tracks))
        .routes(routes!(library::track))
        .routes(routes!(library::track_skips))
        .routes(routes!(library::track_look_up))
        .routes(routes!(library::track_waveform))
        .routes(routes!(mixes::random_tracks))
        .routes(routes!(mixes::mix_around))
        .routes(routes!(mixes::shuffled))
        .routes(routes!(mixes::track_ids))
        .routes(routes!(genres::genres))
        .routes(routes!(genres::genre_index))
        .routes(routes!(genres::hidden_genres))
        .routes(routes!(genres::recording_genres))
        .routes(routes!(genres::release_group_genres))
        .routes(routes!(edits::edit_genre))
        .routes(routes!(genres::genre_tracks))
        .routes(routes!(genres::genre_albums))
        .routes(routes!(composers::composers))
        .routes(routes!(composers::composer_tracks))
        .routes(routes!(labels::label_albums))
        .routes(routes!(series::series))
        .routes(routes!(library::album_years))
        .routes(routes!(library::holed_albums))
        .routes(routes!(library::lossy_albums))
        .routes(routes!(library::spare_files))
        .routes(routes!(info::artist_info))
        .routes(routes!(info::release_group_info))
        .routes(routes!(info::recording_info))
        .routes(routes!(library::search))
        // library model (A6): release groups, editions, recordings, copies, artist profiles
        .routes(routes!(catalog::release_groups))
        .routes(routes!(catalog::release_group, edits::edit_release_group))
        .routes(routes!(catalog::release, edits::edit_release))
        .routes(routes!(catalog::album_people))
        .routes(routes!(catalog::recording, edits::edit_recording))
        .routes(routes!(catalog::recording_copies))
        .routes(routes!(catalog::recording_versions))
        .routes(routes!(lyrics::recording_lyrics, lyrics::say_recording_lyrics))
        .routes(routes!(lyrics::fetch_recording_lyrics))
        .routes(routes!(lyrics::write_own_lyrics))
        // the sources explorer (METADATA.md §11)
        .routes(routes!(metadata::entity_sources))
        .routes(routes!(metadata::link_entity_source))
        .routes(routes!(metadata::unlink_entity_source))
        .routes(routes!(metadata::use_entity_claim))
        .routes(routes!(metadata::metadata_sources))
        .routes(routes!(metadata::metadata_record))
        .routes(routes!(metadata::metadata_lookup))
        .routes(routes!(discogs::discogs_search))
        .routes(routes!(discogs::discogs_page))
        .routes(routes!(discogs::discogs_list))
        .routes(routes!(catalog::artist_profile))
        // manual edits (MANUAL-EDITS.md)
        .routes(routes!(edits::edit_copy))
        .routes(routes!(edits::move_track))
        .routes(routes!(edits::split_recording))
        .routes(routes!(edits::split_copies))
        .routes(routes!(edits::split_release))
        .routes(routes!(edits::split_release_group))
        .routes(routes!(edits::split_artist))
        .routes(routes!(edits::credit_rules, edits::put_credit_rule))
}

/// Media the players fetch by signed URL, and how loading streams are going.
fn media_routes() -> OpenApiRouter<Arc<ApiState>> {
    OpenApiRouter::new()
        .routes(routes!(media::stream))
        .routes(routes!(media::stream_copy))
        .routes(routes!(media::streams))
        .routes(routes!(media::album_archive))
        .routes(routes!(media::playlist_archive))
        .routes(routes!(media::cover))
        .routes(routes!(media::playlist_cover))
        .routes(routes!(discover::found_cover))
        .routes(routes!(info::artist_image))
}

/// Discover: searching the providers, suggestions, whole albums and artists from outside the library.
fn discover_routes() -> OpenApiRouter<Arc<ApiState>> {
    OpenApiRouter::new()
        .routes(routes!(discover::search))
        .routes(routes!(discover::materialise))
        .routes(routes!(discover::providers))
        .routes(routes!(recommend::related_artists))
        .routes(routes!(recommend::home))
        .routes(routes!(recommend::taste_map))
        .routes(routes!(recommend::dismiss_artist))
        .routes(routes!(whole::album))
        .routes(routes!(whole::artist))
        .routes(routes!(whole::artist_songs))
        .routes(routes!(whole::concerts))
        .routes(routes!(whole::artist_info))
        .routes(routes!(whole::album_info))
        .routes(routes!(whole::find))
        .routes(routes!(whole::save_album))
        .routes(routes!(discover::admin_extractor))
        .routes(routes!(discover::admin_extractor_hold))
        .routes(routes!(discover::admin_extractor_check))
        .routes(routes!(discover::admin_extractor_set_cookies, discover::admin_extractor_remove_cookies))
}

/// Playlists, their entries, members, folders and imports.
fn playlist_routes() -> OpenApiRouter<Arc<ApiState>> {
    OpenApiRouter::new()
        .routes(routes!(playlists::list, playlists::create))
        .routes(routes!(playlists::get, playlists::patch, playlists::delete))
        .routes(routes!(playlists::holding))
        .routes(routes!(playlists::preview))
        .routes(routes!(playlists::copy))
        .routes(routes!(playlists::add_entries))
        .routes(routes!(playlists::move_entry))
        .routes(routes!(playlists::like_all))
        .routes(routes!(playlists::remove_entries))
        .routes(routes!(playlists::match_entry))
        .routes(routes!(playlists::find_entry))
        .routes(routes!(playlists::history))
        .routes(routes!(playlists::undo_edit))
        .routes(routes!(playlists::set_member))
        .routes(routes!(playlists::transfer))
        .routes(routes!(playlists::create_folder))
        .routes(routes!(playlists::patch_folder, playlists::delete_folder))
        .routes(routes!(playlists::deleted_playlists))
        .routes(routes!(playlists::restore_playlist))
        .routes(routes!(playlists::deleted_imports))
        .routes(routes!(playlists::restore_import))
        .routes(routes!(listenbrainz::put, listenbrainz::take_off))
        .routes(routes!(listenbrainz::follow))
        .routes(routes!(exports::look))
        .routes(routes!(exports::look_at_link))
        .routes(routes!(exports::bring))
}

/// Accounts, devices, scrobble sinks and imports (A6).
fn accounts_routes() -> OpenApiRouter<Arc<ApiState>> {
    OpenApiRouter::new()
        .routes(routes!(accounts::change_password))
        .routes(routes!(accounts::logout_me))
        .routes(routes!(accounts::device_sign_out))
        .routes(routes!(accounts::devices, accounts::create_device))
        .routes(routes!(accounts::device_password))
        .routes(routes!(accounts::device_stream_quality, accounts::set_device_stream_quality))
        .routes(routes!(accounts::revoke_device))
        .routes(routes!(accounts::device_admin))
        .routes(routes!(accounts::users, accounts::create_user))
        .routes(routes!(accounts::set_guest))
        .routes(routes!(settings::server_get, settings::server_patch))
        .routes(routes!(status::overview))
        .routes(routes!(status::storage))
        .routes(routes!(status::empty_cache))
        .routes(routes!(discs::discs))
        .routes(routes!(discs::copy_disc_again))
        .routes(routes!(discs::look))
        .routes(routes!(own_songs::own_songs))
        .routes(routes!(discs::copy))
        .routes(routes!(discs::copy_song))
        .routes(routes!(uploads::begin))
        .routes(routes!(bandcamp::get, bandcamp::connect, bandcamp::set, bandcamp::disconnect))
        .routes(routes!(bandcamp::fetch))
        .routes(routes!(uploads::send, uploads::give_up))
        .routes(routes!(status::sources))
        .routes(routes!(status::log))
        .routes(routes!(reports::add))
        .routes(routes!(reports::list))
        .routes(routes!(reports::finish))
        .routes(routes!(status::background))
        .routes(routes!(status::run_background))
        .routes(routes!(status::stop_background))
        .routes(routes!(settings::server_undo))
        .routes(routes!(accounts::admin_set_password))
        .routes(routes!(accounts::admin_logout))
        .routes(routes!(accounts::set_admin))
        .routes(routes!(accounts::set_disabled))
        .routes(routes!(accounts::delete_user))
        .routes(routes!(accounts::restore_user))
        .routes(routes!(accounts::all_devices))
        .routes(routes!(accounts::admin_revoke_device))
        .routes(routes!(libraries::list, libraries::add))
        .routes(routes!(libraries::set, libraries::remove))
        .routes(routes!(libraries::give))
        .routes(routes!(library_dirs::list, library_dirs::add))
        .routes(routes!(library_dirs::set, library_dirs::remove))
        .routes(routes!(sinks::list))
        .routes(routes!(alerts::list))
        .routes(routes!(sinks::set_listenbrainz))
        .routes(routes!(sinks::lastfm_start))
        .routes(routes!(sinks::lastfm_finish))
        .routes(routes!(sinks::enable))
        .routes(routes!(sinks::disable))
        .routes(routes!(sinks::remove))
        .routes(routes!(sinks::retry))
        .routes(routes!(sinks::past, sinks::send_past))
        .routes(routes!(sinks::all))
        .routes(routes!(sinks::set_lastfm_app))
        .routes(routes!(imports::start, imports::list))
        .routes(routes!(imports::get))
        .routes(routes!(own_data::own_data))
        .routes(routes!(imports::playlist_dir))
        .routes(routes!(imports::sync_playlist_files))
}

/// Curation (A6): reviews, the journal, merges, scans, stats, jobs, granting `curate`.
fn curation_routes() -> OpenApiRouter<Arc<ApiState>> {
    OpenApiRouter::new()
        .routes(routes!(curation::reviews))
        .routes(routes!(downloads::downloads, downloads::ask_downloads))
        .routes(routes!(downloads::forget_download))
        .routes(routes!(downloads::clear_downloads))
        .routes(routes!(downloads::preview))
        .routes(routes!(curation::review, curation::decide))
        .routes(routes!(curation::decide_batch))
        .routes(routes!(curation::history))
        .routes(routes!(curation::entity_history))
        .routes(routes!(curation::undo))
        .routes(routes!(curation::merge))
        .routes(routes!(curation::start_scan, curation::scans, curation::cancel_scan))
        .routes(routes!(curation::stats))
        .routes(routes!(curation::jobs))
        .routes(routes!(curation::set_curator))
}

/// The OpenAPI document (what `GET /api/openapi.json` serves).
pub fn openapi_spec() -> utoipa::openapi::OpenApi {
    documented().into_openapi()
}

pub fn router(state: Arc<ApiState>) -> Router {
    std::sync::LazyLock::force(&status::STARTED);
    let (router, spec) = documented().split_for_parts();
    // Rendered once; the document is static for the process's life.
    let json = spec.to_pretty_json().unwrap_or_else(|e| {
        warn!(error = %e, "could not render the OpenAPI document");
        "{}".to_owned()
    });
    let spec_route = get(move || {
        let json = json.clone();
        async move { ([(header::CONTENT_TYPE, "application/json")], json) }
    });
    let router = router
        .route("/api/openapi.json", spec_route)
        .layer(axum::middleware::from_fn_with_state(state.clone(), in_own_library))
        .layer(axum::middleware::from_fn_with_state(state.clone(), once))
        .with_state(state);
    // What a batch reads from is this same router, without the means to batch again.
    router.clone().route_layer(axum::Extension(batch::Reads(router))).layer(axum::middleware::from_fn(own_pages_write))
}

/// Answer a request as its caller sees the server: with the files of their own library [G-041], a guest with none. An administrator's
/// pages about the server itself (`/api/admin/`) are about all of it.
async fn in_own_library(
    axum::extract::State(state): axum::extract::State<Arc<ApiState>>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    if req.uri().path().starts_with("/api/admin/") {
        return next.run(req).await;
    }
    let (parts, body) = req.into_parts();
    // A signed address is its signer's, whoever's browser asks; whether the signature is right is the route's to say.
    let who = match media::signer_of(&state, &parts.uri).await {
        Ok(Some(user)) => Ok(user),
        Ok(None) => caller(&parts, &state).await.map(|p| p.user().id),
        Err(e) => Err(e),
    };
    let mirrored = parts.headers.contains_key(chorus_wire::sync::KEEPS).then(|| document(parts.uri.path())).flatten();
    let req = axum::extract::Request::from_parts(parts, body);
    match who {
        Ok(user) => {
            let answer = async {
                match mirrored {
                    Some((kind, uid)) if !state.svc().catalog().told_of_uid(kind, uid).await? => {
                        Ok(ApiError::NotFound("document").into_response())
                    }
                    _ => Ok(next.run(req).await),
                }
            };
            state
                .svc()
                .as_seen_by(user, answer)
                .await
                .and_then(|r| r)
                .unwrap_or_else(|e| service_err(e).into_response())
        }
        // Nobody: the handler says what is open to them (signing in).
        Err(ApiError::Unauthenticated) => next.run(req).await,
        Err(e) => e.into_response(),
    }
}

/// A write that names itself ([`chorus_wire::sync::WRITE`]) is done once: sent again, it is answered as taken.
async fn once(
    state: axum::extract::State<Arc<ApiState>>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let uid = req.headers().get(chorus_wire::sync::WRITE).and_then(|v| v.to_str().ok()).filter(|uid| {
        !req.method().is_safe()
            && (16..=64).contains(&uid.len())
            && uid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    });
    let Some(uid) = uid.map(str::to_owned) else { return next.run(req).await };
    match state.svc().once(&uid, next.run(req), |answer| answer.status().is_success()).await {
        Ok(Once::Done(answer)) => answer,
        Ok(Once::Before) => (StatusCode::ALREADY_REPORTED, axum::Json(serde_json::json!({}))).into_response(),
        Err(e) => service_err(e).into_response(),
    }
}

/// The catalogue document `path` is of: `/api/library/recordings/{id}` and what is under it.
fn document(path: &str) -> Option<(Reached, uuid::Uuid)> {
    let mut parts = path.strip_prefix("/api/library/")?.split('/');
    let kind = match parts.next()? {
        "release-groups" => Reached::ReleaseGroup,
        "releases" => Reached::Release,
        "recordings" => Reached::Recording,
        "artists" => Reached::Artist,
        _ => return None,
    };
    Some((kind, parts.next()?.parse().ok()?))
}

/// Refuse a change that a browser says another site's page asks for. The browser adds the session by
/// itself; `SameSite=Lax` keeps it from strangers' pages but not from another app on a sibling
/// subdomain (`same-site`). A device key is sent on purpose, so it may come from anywhere.
async fn own_pages_write(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let from = req.headers().get("sec-fetch-site").map(axum::http::HeaderValue::as_bytes);
    let foreign = matches!(from, Some(site) if site != b"same-origin" && site != b"none");
    if foreign && !req.method().is_safe() && !req.headers().contains_key(header::AUTHORIZATION) {
        return ApiError::NotAllowed("this is done from chorus's own pages only").into_response();
    }
    next.run(req).await
}

/// Who is calling.
#[derive(Debug, Clone)]
pub enum Principal {
    /// A browser session (first-party scopes; `admin` too for admins).
    Session(UserRow),
    /// A registered device with its own scopes.
    Device(DeviceRow),
    /// A user the trusted reverse proxy (Authelia) authenticated: first-party scopes, like a session.
    Proxy(UserRow),
}

impl Principal {
    pub fn user(&self) -> &UserRow {
        match self {
            Self::Session(u) | Self::Proxy(u) => u,
            Self::Device(d) => &d.user,
        }
    }

    /// The credential carries `scope`, and the user holds the role it needs: `admin` only for
    /// admins, `curate` only for admins and users an admin granted it to (owner, session 006).
    /// So a paired device keeps `curate` in its scope list, but it works only while its user curates.
    /// A guest never holds either: they are no administrator and no curator (docs/design/GUESTS.md).
    pub fn allows(&self, scope: Scope) -> bool {
        let user = self.user();
        self.carries(scope)
            && match scope {
                Scope::Admin => user.is_admin && !user.standing.is_guest(),
                Scope::Curate => user.curates(),
                Scope::Library | Scope::Stream | Scope::Playlists | Scope::Scrobble | Scope::Capture => true,
            }
    }

    /// The credential has `scope`, whatever its user may do.
    fn carries(&self, scope: Scope) -> bool {
        match self {
            Self::Session(_) | Self::Proxy(_) => presets::FIRST_PARTY.contains(&scope) || scope == Scope::Admin,
            // Admin on a device only when granted (asked for at sign-in, or set from a browser),
            // and only while its user is an admin (below). The owner, 2026-12-13, replacing
            // session 007's "admin is browser-only": "admin in apps too".
            Self::Device(d) => d.carries(scope),
        }
    }

    /// May they put songs in the library as files? Who curates may, and who has a library of their own: that adds
    /// nothing to anybody else's. A guest has no folder to put any in.
    fn adds(&self, state: &ApiState) -> bool {
        let own = state.svc().has_own_library();
        !self.user().standing.is_guest() && self.carries(Scope::Curate) && (own || self.user().curates())
    }

    /// [`Self::adds`], or what to tell who may not.
    pub(crate) fn must_add(&self, state: &ApiState) -> Result<(), ApiError> {
        if self.adds(state) {
            Ok(())
        } else if self.carries(Scope::Curate) {
            // No other sign-in helps: a guest, or a member who may not change the library they share.
            Err(ApiError::NotAllowed("your account can't save music on the server; its administrator can change that"))
        } else {
            Err(ApiError::Forbidden(Scope::Curate))
        }
    }
}

/// A request by somebody who may put songs in the library as files ([`Principal::adds`]).
#[derive(Debug)]
pub(crate) struct Adder(pub Principal);

impl FromRequestParts<Arc<ApiState>> for Adder {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &Arc<ApiState>) -> Result<Self, Self::Rejection> {
        let who = caller(parts, state).await?;
        who.must_add(state)?;
        Ok(Self(who))
    }
}

/// A request authenticated *and* authorised for scope `S`.
#[derive(Debug)]
pub struct Authed<S: RequiredScope> {
    pub principal: Principal,
    /// The TCP peer, kept so long-lived connections (the WebSocket) can re-authenticate later.
    pub(crate) peer: Option<IpAddr>,
    scope: PhantomData<fn() -> S>,
}

/// Why a request was refused. Bodies say how to fix it; they never echo credentials.
#[derive(Debug)]
pub enum ApiError {
    Unauthenticated,
    Forbidden(Scope),
    NotFound(&'static str),
    /// A merged-away public id: 308 to `location` (the same URL naming the survivor `to`).
    Moved {
        location: String,
        to: String,
    },
    BadRequest(&'static str),
    /// A request the client can fix, with a reason that names no secret.
    Invalid(String),
    /// A password login with the wrong username or password (deliberately not saying which).
    WrongCredentials,
    /// Too many failed logins for this username from this peer.
    TooManyAttempts(std::time::Duration),
    Conflict(String),
    /// A service chorus called on the caller's behalf (ListenBrainz, Last.fm) failed (502).
    Upstream(String),
    /// A body over this many bytes (413).
    TooLarge(u64),
    /// The credential has the scope, but the caller's role doesn't allow this (a viewer editing
    /// a shared playlist).
    NotAllowed(&'static str),
    /// A cookie-authenticated WebSocket from a page outside `--public-url`.
    BadOrigin,
    /// A body, query string or path axum could not read, with axum's status (400, 415, 422).
    Rejected {
        status: StatusCode,
        why: String,
    },
    Internal,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, msg) = match self {
            Self::Unauthenticated => (
                StatusCode::UNAUTHORIZED,
                "log in (session cookie) or send `Authorization: Bearer <device API key>`".to_owned(),
            ),
            Self::Forbidden(s) => (StatusCode::FORBIDDEN, format!("{} the `{s}` scope", chorus_wire::error::LACKS)),
            // One wording, whoever says it: an id that is nowhere and one the caller may not know of read the same.
            Self::NotFound(what) => (StatusCode::NOT_FOUND, format!("{} not found", in_words(what))),
            Self::Moved { location, to } => {
                let body = ErrorBody { error: "merged".to_owned(), into: Some(to) };
                return (StatusCode::PERMANENT_REDIRECT, [(header::LOCATION, location)], axum::Json(body))
                    .into_response();
            }
            Self::BadRequest(why) => (StatusCode::BAD_REQUEST, why.to_owned()),
            Self::Invalid(why) => (StatusCode::BAD_REQUEST, why),
            Self::WrongCredentials => (StatusCode::UNAUTHORIZED, "wrong username or password".to_owned()),
            Self::TooManyAttempts(wait) => {
                let secs = wait.as_secs().max(1);
                let body = ErrorBody::new(format!("too many failed logins; try again in {secs} s"));
                return (StatusCode::TOO_MANY_REQUESTS, [(header::RETRY_AFTER, secs.to_string())], axum::Json(body))
                    .into_response();
            }
            Self::Conflict(why) => (StatusCode::CONFLICT, why),
            Self::Upstream(why) => (StatusCode::BAD_GATEWAY, why),
            Self::TooLarge(max) => (StatusCode::PAYLOAD_TOO_LARGE, format!("over the limit of {max} bytes")),
            Self::NotAllowed(why) => (StatusCode::FORBIDDEN, why.to_owned()),
            Self::BadOrigin => {
                (StatusCode::FORBIDDEN, "this origin may not use the session; open chorus at its public URL".to_owned())
            }
            Self::Rejected { status, why } => (status, why),
            Self::Internal => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "something failed inside chorus itself; the server's log says what".to_owned(),
            ),
        };
        (status, axum::Json(ErrorBody::new(msg))).into_response()
    }
}

/// An entity's name in words: `PlaylistEntry` is a "playlist entry". What is written in words stays.
fn in_words(what: &str) -> String {
    if what.contains(' ') {
        return what.to_owned();
    }
    let mut words = String::with_capacity(what.len() + 2);
    for (i, c) in what.char_indices() {
        if i > 0 && c.is_ascii_uppercase() {
            words.push(' ');
        }
        words.push(c.to_ascii_lowercase());
    }
    words
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// The value of a named cookie, from the `Cookie` headers.
fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
}

/// Identify the caller: a bearer device key, then a session cookie, then (mode `proxy-header`
/// only) the trusted proxy's `Remote-User`. Explicit credentials win over the proxy's assertion.
pub(crate) async fn principal(
    state: &ApiState,
    headers: &HeaderMap,
    peer: Option<IpAddr>,
) -> Result<Principal, ApiError> {
    let internal = |e: &dyn std::fmt::Display| {
        warn!(error = %e, "authentication lookup failed");
        ApiError::Internal
    };
    if let Some(bearer) =
        headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "))
    {
        let device = state.svc().accounts().device_for_api_key(bearer).await.map_err(|e| internal(&e))?;
        return Ok(Principal::Device(device.ok_or(ApiError::Unauthenticated)?));
    }
    let Some(token) = cookie(headers, state.cookie_name()) else { return proxy_principal(state, headers, peer).await };
    let hash = hash_api_key(token);
    let now = now_ms();
    let session = state
        .svc()
        .accounts()
        .session(&hash, now, now - SESSION_MAX_AGE_MS)
        .await
        .map_err(|e| internal(&e))?
        .ok_or(ApiError::Unauthenticated)?;
    // Disabling deletes the sessions; this is the belt for one read in the same instant.
    if session.user.disabled {
        return Err(ApiError::Unauthenticated);
    }
    // Slide the expiry at most once a minute, so reads don't all become writes.
    if now - session.last_used_ms > 60_000 {
        state.svc().accounts().touch_session(&hash, now + SESSION_TTL_MS).await.map_err(|e| internal(&e))?;
    }
    Ok(Principal::Session(session.user))
}

/// The proxy's identity, mapped to an existing user (the proxy can't create accounts). Admin
/// follows `Remote-Groups` when an admin group is configured, and so does who is a guest. Only mode `proxy-header` has one.
async fn proxy_principal(state: &ApiState, headers: &HeaderMap, peer: Option<IpAddr>) -> Result<Principal, ApiError> {
    let Some(trust) = state.deployment.proxy() else { return Err(ApiError::Unauthenticated) };
    let Some(id) = trust.identity(peer, headers) else { return Err(ApiError::Unauthenticated) };
    let user = state.svc().accounts().user_by_name(&id.user).await.map_err(|e| {
        warn!(error = %e, "proxy user lookup failed");
        ApiError::Internal
    })?;
    let Some(mut user) = user else {
        warn!(user = %id.user, "the proxy authenticated a user chorus doesn't know; create it with `chorusd user add`");
        return Err(ApiError::Unauthenticated);
    };
    if user.disabled {
        warn!(user = %id.user, "the proxy authenticated a disabled user; refused");
        return Err(ApiError::Unauthenticated);
    }
    let says = trust.roles.says(Some(&id.groups)).unwrap_or_default();
    let stored_admin = user.is_admin;
    if let Some(admin) = says.admin {
        user.is_admin = admin;
    }
    let guest = !user.is_admin && says.guest.unwrap_or(user.standing.is_guest());
    if trust.roles.guest.is_some() && guest != user.standing.is_guest() {
        // Stored, unlike the admin role: their apps don't come through the proxy and must follow, too.
        let says = Says { admin: (guest && stored_admin).then_some(false), guest: Some(guest) };
        let followed = state.svc().accounts().follow_groups(user.id, says).await.map_err(|e| {
            warn!(error = %e, "could not follow the proxy's groups");
            ApiError::Internal
        })?;
        let Some(followed) = followed else { return Err(ApiError::Unauthenticated) };
        info!(user = %user.name, guest, "rights updated from the proxy's groups");
        (user.standing, user.curator) = (followed.standing, followed.curator);
        login::rights_changed(state, user.id, followed.became_guest).await;
    }
    Ok(Principal::Proxy(user))
}

/// The TCP peer, if known (axum connect info), with IPv4-mapped IPv6 (`::ffff:a.b.c.d`)
/// canonicalised to IPv4, so a dual-stack listener still matches `--trusted-proxy 10.0.0.2`.
/// Only header trust keys on it; for "the client's address" use [`client_addr::ClientAddr`].
#[derive(Debug, Clone, Copy)]
pub struct Peer(pub Option<IpAddr>);

impl Peer {
    fn of(parts: &Parts) -> Self {
        Self(parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip().to_canonical()))
    }
}

impl<St: Sync> FromRequestParts<St> for Peer {
    type Rejection = std::convert::Infallible;

    fn from_request_parts(
        parts: &mut Parts,
        _: &St,
    ) -> impl std::future::Future<Output = Result<Self, Self::Rejection>> + Send {
        std::future::ready(Ok(Self::of(parts)))
    }
}

/// Who asks, whatever they may do.
pub(crate) async fn caller(parts: &Parts, state: &ApiState) -> Result<Principal, ApiError> {
    principal(state, &parts.headers, Peer::of(parts).0).await
}

/// The caller, when the credential and its user hold `S`.
async fn holder<S: RequiredScope>(parts: &Parts, state: &ApiState) -> Result<(Principal, Option<IpAddr>), ApiError> {
    let Peer(peer) = Peer::of(parts);
    let p = principal(state, &parts.headers, peer).await?;
    if p.allows(S::SCOPE) { Ok((p, peer)) } else { Err(ApiError::Forbidden(S::SCOPE)) }
}

impl<S: RequiredScope> FromRequestParts<Arc<ApiState>> for Authed<S> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &Arc<ApiState>) -> Result<Self, Self::Rejection> {
        let (principal, peer) = holder::<S>(parts, state).await?;
        Ok(Self { principal, peer, scope: PhantomData })
    }
}

/// Who am I. Any first-party principal has `library`; scrobbler-only devices get 403 here.
#[utoipa::path(get, path = "/api/me", tag = "auth",
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Me), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
async fn me(auth: Authed<chorus_domain::scope::LibraryScope>, State(state): State<Arc<ApiState>>) -> axum::Json<Me> {
    let p = &auth.principal;
    axum::Json(Me {
        user: p.user().name.clone(),
        admin: p.user().is_admin,
        curate: p.allows(Scope::Curate),
        adds: p.adds(&state),
        manage: p.allows(Scope::Admin),
        standing: p.user().standing,
        via: match p {
            Principal::Session(_) => Via::Session,
            Principal::Device(_) => Via::Device,
            Principal::Proxy(_) => Via::Proxy,
        },
        device: match p {
            Principal::Session(_) | Principal::Proxy(_) => None,
            Principal::Device(d) => Some(d.name.clone()),
        },
        device_id: match p {
            Principal::Session(_) | Principal::Proxy(_) => None,
            Principal::Device(d) => Some(d.uid),
        },
        version: Some(env!("CARGO_PKG_VERSION").to_owned()),
    })
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    #[test]
    fn cookies_are_found_among_others() {
        let mut h = HeaderMap::new();
        h.append(header::COOKIE, HeaderValue::from_static("a=1; chorus_session=abc; b=2"));
        assert_eq!(cookie(&h, "chorus_session"), Some("abc"));
        assert_eq!(cookie(&h, "missing"), None);
    }

    #[test]
    fn origins_are_scheme_and_authority() {
        assert_eq!(origin_of("https://Music.Example.org/").as_deref(), Some("https://music.example.org"));
        assert_eq!(origin_of("http://127.0.0.1:4533/x?y").as_deref(), Some("http://127.0.0.1:4533"));
        assert_eq!(origin_of("ftp://x"), None);
        assert_eq!(origin_of("https://user@evil"), None);
        assert_eq!(origin_of("music.example.org"), None);
    }
}
