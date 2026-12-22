//! The Jellyfin adapter over the native API's parts: the same store, caches and sign-in limits, so
//! an app that signs in there is counted with every other.

use std::net::IpAddr;
use std::sync::Arc;

use axum::Router;
use axum::http::HeaderMap;
use chorus_api::ApiState;
use chorus_auth::pairing::{Pairings, Started};
use chorus_auth::password::PasswordLogins;
use chorus_auth::{AuthError, hash_api_key, sign_token};
use chorus_domain::device::DeviceKind;
use chorus_jellyfin::{Door, JellyfinState};
use chorus_services::listing::Lists;

/// The native API's sign-in, as the adapter needs it.
#[derive(Debug)]
struct NativeDoor(Arc<ApiState>);

impl Door for NativeDoor {
    fn passwords(&self) -> Option<&PasswordLogins> {
        self.0.deployment.passwords()
    }

    fn client(&self, peer: Option<IpAddr>, headers: &HeaderMap) -> Option<IpAddr> {
        self.0.forwarded_for.client(peer, headers)
    }

    fn start_pairing(&self, name: &str, from: Option<IpAddr>) -> Result<Option<Started>, AuthError> {
        let login = &self.0.device_login;
        // The adapter makes the name itself, never a bad one.
        Ok(login.start(name, DeviceKind::JellyfinApp, false, from)?.and_then(Result::ok))
    }

    fn pairings(&self) -> &Pairings {
        self.0.device_login.pairings()
    }
}

/// The `/jellyfin` routes over the native API's state.
pub fn router(api: &Arc<ApiState>) -> Router {
    // From the server key: the same after every start, another for every server.
    let id = hash_api_key(&sign_token(&api.key, "jellyfin-server-id", b"1"));
    let state = JellyfinState {
        store: api.store.clone(),
        search: api.search.clone(),
        transcoder: api.transcoder.clone(),
        art: api.art.clone(),
        discover: api.discover.clone(),
        scrobbles: api.scrobbles.clone(),
        door: Arc::new(NativeDoor(api.clone())),
        server_id: hex::encode(&id[..16]),
        lists: Lists::default(),
        plays: chorus_jellyfin::plays::Reports::default(),
    };
    chorus_jellyfin::router(Arc::new(state))
}
