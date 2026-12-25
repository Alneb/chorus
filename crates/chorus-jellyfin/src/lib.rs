//! chorus-jellyfin: the music part of Jellyfin's API, for its players (Finamp, Feishin, …).
//! docs/design/JELLYFIN.md lists what is answered and why the rest isn't.
//!
//! * **Address:** everything is under `/jellyfin`, which is what a person types as the server's
//!   address (`https://chorus.example/jellyfin`). Jellyfin itself can be served under a base path,
//!   so its apps accept one; at the root its `/Artists` would meet the web app's `/artists`.
//! * **One route,** dispatched here: Jellyfin's paths and query names ignore case, and its apps
//!   rely on it (`/Audio/{id}/Universal`, `userId`, `UserId`).
//! * **Ids** are chorus's public uuids without dashes, as Jellyfin writes its own. They don't say
//!   their kind, so one read finds it (`Ids::named`). A song that only a streaming service has yet has an id
//!   made from its stream ([`found`]).
//! * **Signing in** gives the app a device of its own with an API key, revoked like any other
//!   ([`account`]). Quick Connect is chorus's pairing under Jellyfin's names.
//! * **Plays** are reported as playback, not as finished scrobbles: chorus judges them by its own
//!   listen rule ([`plays`]).
//!
//! The adapter writes the caller's own data only (loves, playlists, plays), never the library.

mod account;
mod dto;
mod found;
mod items;
mod marks;
mod media;
mod playlists;
pub mod plays;
mod request;
mod socket;

use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use chorus_auth::pairing::{Pairings, Started};
use chorus_auth::password::PasswordLogins;
use chorus_auth::{AuthError, ServerKey};
use chorus_domain::scope::Scope;
use chorus_services::art::ArtCache;
use chorus_services::discover::Discover;
use chorus_services::listing::Lists;
use chorus_services::model::DeviceRow;
use chorus_services::playback::Media;
use chorus_services::scrobble::Scrobbles;
use chorus_services::search::Search;
use chorus_services::transcode::Transcoder;
use chorus_services::{Services, Store};

use crate::request::{Call, Refused};

/// The path the API is served under.
pub const BASE: &str = "/jellyfin";

/// How people sign in on this server: what the native API already has, so both share their limits
/// (failed passwords, pairings started), and the key behind it. The server binary implements it.
pub trait Door: fmt::Debug + Send + Sync {
    /// Password logins, when this server has them.
    fn passwords(&self) -> Option<&PasswordLogins>;
    /// The client's address behind the trusted proxies.
    fn client(&self, peer: Option<IpAddr>, headers: &HeaderMap) -> Option<IpAddr>;
    /// Start a pairing for a device so named. `None`: too many from this address.
    fn start_pairing(&self, name: &str, from: Option<IpAddr>) -> Result<Option<Started>, AuthError>;
    fn pairings(&self) -> &Pairings;
    /// What the ids of found songs are made with.
    fn key(&self) -> &ServerKey;
}

/// What the adapter needs.
#[derive(Debug)]
pub struct JellyfinState {
    pub store: Store,
    pub search: Search,
    pub transcoder: Transcoder,
    pub art: ArtCache,
    pub discover: Discover,
    pub scrobbles: Scrobbles,
    pub door: Arc<dyn Door>,
    /// This server's id towards its apps: 32 hex digits that never change.
    pub server_id: String,
    pub lists: Lists,
}

impl JellyfinState {
    /// The use cases. Every read and write goes through here (`tests/it/layers.rs` checks).
    pub const fn svc(&self) -> Services<'_> {
        Services::new(&self.store)
    }

    const fn media(&self) -> Media<'_> {
        Media { transcoder: &self.transcoder, discover: &self.discover }
    }
}

/// The routes under [`BASE`].
pub fn router(state: Arc<JellyfinState>) -> Router {
    Router::new().route("/jellyfin/{*path}", any(handle)).with_state(state)
}

async fn handle(State(app): State<Arc<JellyfinState>>, req: Request) -> Response {
    let call = match Call::read(req).await {
        Ok(c) => c,
        Err(e) => return e.into_response(),
    };
    match answer(&app, call).await {
        Ok(r) => r,
        Err(e) => e.into_response(),
    }
}

/// Answer one request: the few things a stranger may ask, then what the device's scopes allow.
async fn answer(app: &Arc<JellyfinState>, call: Call) -> Result<Response, Refused> {
    let path = call.path();
    let path: Vec<&str> = path.iter().map(String::as_str).collect();
    if let Some(r) = account::public(app, &call, &path).await? {
        return Ok(r);
    }
    if let Some(r) = media::picture(app, &call, &path).await? {
        return Ok(r);
    }
    let device = account::device(app, &call).await?;
    call.own_user(&device)?;
    app.svc().as_seen_by(device.user.id, Box::pin(to_device(app, call, &device, &path))).await?
}

/// What only a device that signed in is answered.
async fn to_device(
    app: &Arc<JellyfinState>,
    call: Call,
    device: &DeviceRow,
    path: &[&str],
) -> Result<Response, Refused> {
    let need = |scope: Scope| {
        if device.allows(scope) { Ok(()) } else { Err(Refused::Forbidden(format!("this device lacks `{scope}`"))) }
    };
    match *path {
        ["socket"] => socket::open(app, call, device).await,
        ["system" | "users" | "userviews" | "sessions" | "displaypreferences" | "plugins", ..]
            if !plays::is_report(path) =>
        {
            account::answer(app, &call, device, path).await
        }
        ["sessions", ..] => {
            need(Scope::Scrobble)?;
            plays::answer(app, &call, device, path).await
        }
        ["playlists", ..] | ["items", _] if path[0] == "playlists" || call.is("DELETE") => {
            need(Scope::Playlists)?;
            playlists::answer(app, &call, device, path).await
        }
        ["userfavoriteitems" | "useritems", ..] => {
            need(Scope::Playlists)?;
            marks::answer(app, &call, device, path).await
        }
        ["audio", _, "lyrics"] | ["items", _, "playbackinfo"] => {
            need(Scope::Library)?;
            media::about(app, device, path).await
        }
        ["audio", _, ..] | ["items", _, "file" | "download"] => {
            need(Scope::Stream)?;
            media::stream(app, call, device, path).await
        }
        _ => {
            need(Scope::Library)?;
            items::answer(app, &call, device, path).await
        }
    }
}
