//! `tokenInfo` and `getUser`: who is calling, and what their device may do.
//!
//! Subsonic roles are per user; chorus grants per device (scopes), so the roles reported are the
//! calling device's: a client reads them to hide what it may not do. Only the caller's own user is
//! answered; other users and the admin calls are G-250.

use axum::response::Response;
use chorus_domain::scope::Scope;
use chorus_services::model::DeviceRow;
use serde::Serialize;

use crate::Params;
use crate::response::{ErrorCode, Format, SubsonicError, ok, to_value};

/// `tokenInfo` (the apiKeyAuthentication extension): whose key or password this is.
#[derive(Debug, Serialize)]
pub struct TokenInfo<'a> {
    username: &'a str,
}

pub fn token_info(device: &DeviceRow, f: Format) -> Result<Response, SubsonicError> {
    let info = TokenInfo { username: &device.user.name };
    Ok(ok(f, Some("tokenInfo"), Some(to_value(&info)?)))
}

/// `getUser?username=`: the caller's own user, with the device's scopes as roles.
pub fn get_user(device: &DeviceRow, p: &Params, f: Format) -> Result<Response, SubsonicError> {
    if p.require("username")? != device.user.name {
        return Err(SubsonicError::new(
            ErrorCode::NotAuthorized,
            "only your own user can be read here; other users are not served over Subsonic yet",
        ));
    }
    let has = |s: Scope| device.allows(s);
    // The Subsonic `user` object: a list of role flags, built as JSON (a struct of 14 bools is noise).
    let user = serde_json::json!({
        "username": device.user.name,
        "scrobblingEnabled": has(Scope::Scrobble),
        "adminRole": has(Scope::Admin),
        // Settings are the user's own (password, preferences): always theirs to change.
        "settingsRole": true,
        "downloadRole": has(Scope::Stream),
        "uploadRole": false,
        "playlistRole": has(Scope::Playlists),
        "coverArtRole": has(Scope::Curate),
        "commentRole": false,
        "podcastRole": false,
        "streamRole": has(Scope::Stream),
        "jukeboxRole": false,
        "shareRole": false,
        "videoConversionRole": false,
        // The one music folder `getMusicFolders` lists.
        "folder": [1],
    });
    Ok(ok(f, Some("user"), Some(user)))
}
