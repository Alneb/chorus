//! `tokenInfo`, `getUser` and `getUsers` [G-250]: who is calling, and what their device may do.
//!
//! Subsonic roles are per user; chorus grants per device (scopes), so the roles reported are the
//! calling device's: a client reads them to hide what it may not do. Other users are told only to a
//! device with the `admin` scope, which no Subsonic app has by default. The calls that change accounts
//! (`createUser`, `updateUser`, `deleteUser`, `changePassword`) are left out: people and passwords are
//! changed in a browser session, never with a device's key (docs/design/SUBSONIC.md §Users).

use axum::response::Response;
use chorus_domain::device::DeviceKind;
use chorus_domain::scope::Scope;
use chorus_services::Services;
use chorus_services::model::{DeviceRow, UserRow};
use serde::Serialize;
use serde_json::Value;

use crate::response::{ErrorCode, Format, SubsonicError, ok, to_value};
use crate::{Params, internal};

/// `tokenInfo` (the apiKeyAuthentication extension): whose key or password this is.
#[derive(Debug, Serialize)]
pub struct TokenInfo<'a> {
    username: &'a str,
}

pub fn token_info(device: &DeviceRow, f: Format) -> Result<Response, SubsonicError> {
    let info = TokenInfo { username: &device.user.name };
    Ok(ok(f, Some("tokenInfo"), Some(to_value(&info)?)))
}

/// `getUser?username=`: the caller's own user, with the device's scopes as roles; anyone's with the
/// `admin` scope.
pub async fn get_user(svc: Services<'_>, device: &DeviceRow, p: &Params, f: Format) -> Result<Response, SubsonicError> {
    let name = p.require("username")?;
    // Names are one name in any case, as at sign-in.
    if name.eq_ignore_ascii_case(&device.user.name) {
        return Ok(ok(f, Some("user"), Some(own(device))));
    }
    if !device.allows(Scope::Admin) {
        return Err(SubsonicError::new(ErrorCode::NotAuthorized, "only your own user can be read by this device"));
    }
    let user = svc.accounts().user_by_name(name).await.map_err(|e| internal(&e))?;
    let user = user.ok_or_else(|| SubsonicError::not_found("user"))?;
    Ok(ok(f, Some("user"), Some(other(&user))))
}

/// `getUsers`: everyone with the `admin` scope, else the caller alone.
pub async fn get_users(svc: Services<'_>, device: &DeviceRow, f: Format) -> Result<Response, SubsonicError> {
    let mut users = vec![own(device)];
    if device.allows(Scope::Admin) {
        let all = svc.accounts().users().await.map_err(|e| internal(&e))?;
        users.extend(all.iter().filter(|u| u.user.id != device.user.id).map(|u| other(&u.user)));
    }
    Ok(ok(f, Some("users"), Some(serde_json::json!({ "user": users }))))
}

/// The caller: what this device may do.
fn own(device: &DeviceRow) -> Value {
    roles(&device.user.name, |s| device.allows(s))
}

/// Somebody else: what a Subsonic app of theirs may do, and whether they manage the server.
fn other(user: &UserRow) -> Value {
    let shares = !user.disabled && !user.standing.is_guest();
    roles(&user.name, |s| match s {
        Scope::Admin => user.is_admin && !user.disabled,
        Scope::Curate => user.curates() && !user.disabled,
        _ => shares && DeviceKind::SubsonicApp.default_scopes().contains(&s),
    })
}

/// The Subsonic `user` object: a list of role flags, built as JSON (a struct of 14 bools is noise).
fn roles(name: &str, has: impl Fn(Scope) -> bool) -> Value {
    serde_json::json!({
        "username": name,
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
    })
}
