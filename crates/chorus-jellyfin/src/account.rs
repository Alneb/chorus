//! The server, the person and their sign-in.
//!
//! * `POST /Users/AuthenticateByName`: a password, on servers that have password logins. The app
//!   becomes a device (`jellyfin_app`) with an API key, which is its `AccessToken`.
//! * Quick Connect, on every server: the app shows a code, the person approves it on chorus's own
//!   pairing page (`/pair`), and the app collects its key. Jellyfin polls with one request and
//!   collects with another, hence [`Pairings::is_approved`](chorus_auth::pairing::Pairings).
//! * `POST /Sessions/Logout` revokes the device, as in Jellyfin.

use std::sync::Arc;

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chorus_auth::pairing::Poll;
use chorus_auth::password::LoginRefusal;
use chorus_domain::device::DeviceKind;
use chorus_domain::time::UnixMs;
use chorus_services::model::{DeviceRow, UserRow};
use serde_json::{Value, json};
use tracing::info;

use crate::request::{Call, Credential, Refused, guid, headers, text};
use crate::{JellyfinState, dto};

/// The Jellyfin version whose API this follows; apps check it to decide what to use.
const VERSION: &str = "10.10.7";

/// What anybody may ask: which server this is, and how to sign in.
pub(crate) async fn public(app: &JellyfinState, call: &Call, path: &[&str]) -> Result<Option<Response>, Refused> {
    let body = match *path {
        ["system", "info", "public"] => server(app),
        ["system", "ping"] => json!("Jellyfin Server"),
        // Who has an account is nobody's business before signing in.
        ["users", "public"] => json!([]),
        ["branding", "configuration"] => json!({ "LoginDisclaimer": "", "CustomCss": "" }),
        ["quickconnect", "enabled"] => json!(true),
        ["quickconnect", "initiate"] => start_quick_connect(app, call)?,
        ["quickconnect", "connect"] => {
            let secret = call.get("secret").ok_or_else(|| Refused::Bad("`secret` is missing".to_owned()))?;
            let approved = app.door.pairings().is_approved(secret).ok_or(Refused::NotFound("code"))?;
            quick_connect(&Credential::of(call), approved, secret, "")
        }
        ["users", "authenticatebyname"] => return by_password(app, call).await.map(Some),
        ["users", "authenticatewithquickconnect"] => return by_quick_connect(app, call).await.map(Some),
        _ => return Ok(None),
    };
    Ok(Some(Json(body).into_response()))
}

fn server(app: &JellyfinState) -> Value {
    json!({
        "ServerName": "chorus", "Version": VERSION, "ProductName": "Jellyfin Server", "OperatingSystem": "",
        "Id": app.server_id, "StartupWizardCompleted": true,
    })
}

fn quick_connect(who: &Credential, approved: bool, secret: &str, code: &str) -> Value {
    json!({
        "Authenticated": approved, "Secret": secret, "Code": code,
        "DeviceId": who.device_id.as_deref().unwrap_or(""), "DeviceName": who.device.as_deref().unwrap_or(""),
        "AppName": who.client.as_deref().unwrap_or(""), "AppVersion": who.version.as_deref().unwrap_or(""),
        "DateAdded": now().iso8601(),
    })
}

fn now() -> UnixMs {
    chorus_services::scrobble::now()
}

fn start_quick_connect(app: &JellyfinState, call: &Call) -> Result<Value, Refused> {
    let who = Credential::of(call);
    let from = app.door.client(call.peer(), headers(call));
    let started = app.door.start_pairing(&who.device_name(), from).map_err(|e| Refused::internal(&e))?;
    let started = started.ok_or(Refused::TooMany(std::time::Duration::from_secs(60)))?;
    Ok(quick_connect(&who, false, started.device_code.expose(), &started.user_code.to_string()))
}

async fn by_password(app: &JellyfinState, call: &Call) -> Result<Response, Refused> {
    let body = call.json()?;
    let name = text(&body, "Username").ok_or(Refused::Unauthorized)?;
    let password = text(&body, "Pw").ok_or(Refused::Unauthorized)?;
    let Some(logins) = app.door.passwords() else {
        return Err(Refused::Forbidden("this server has no passwords: sign in with Quick Connect".to_owned()));
    };
    let from = app.door.client(call.peer(), headers(call));
    let answer = app.svc().accounts().password_login(logins, name, password, from).await;
    match answer.map_err(|e| Refused::internal(&e))? {
        Ok(user) => signed_in(app, call, &user, &Credential::of(call).device_name()).await,
        Err(LoginRefusal::WrongCredentials) => Err(Refused::Unauthorized),
        Err(LoginRefusal::Disabled) => Err(Refused::Forbidden("this account is disabled; ask an admin".to_owned())),
        Err(LoginRefusal::TooManyAttempts(wait)) => Err(Refused::TooMany(wait)),
    }
}

async fn by_quick_connect(app: &JellyfinState, call: &Call) -> Result<Response, Refused> {
    let body = call.json()?;
    let secret = text(&body, "Secret").ok_or_else(|| Refused::Bad("`Secret` is missing".to_owned()))?;
    match app.door.pairings().poll(secret) {
        Poll::Approved { user, device_name, .. } => signed_in(app, call, &user, &device_name).await,
        _ => Err(Refused::Unauthorized),
    }
}

/// Give the app its device and answer with the key.
async fn signed_in(app: &JellyfinState, call: &Call, user: &UserRow, name: &str) -> Result<Response, Refused> {
    let accounts = app.svc().accounts();
    let new = accounts
        .register_device_asking(user, name, DeviceKind::JellyfinApp, false)
        .await
        .map_err(|e| Refused::internal(&e))?;
    info!(user = %user.name, device = %new.device.name, "a Jellyfin app signed in");
    let body = json!({
        "User": person(app, user), "SessionInfo": session(app, call, &new.device),
        "AccessToken": new.api_key.expose(), "ServerId": app.server_id,
    });
    Ok(Json(body).into_response())
}

/// The device behind the request's token.
pub(crate) async fn device(app: &JellyfinState, call: &Call) -> Result<DeviceRow, Refused> {
    let token = Credential::of(call).token.ok_or(Refused::Unauthorized)?;
    app.svc().accounts().device_for_api_key(&token).await?.ok_or(Refused::Unauthorized)
}

/// The signed-in person's own things, and the little of the server apps ask for.
pub(crate) async fn answer(
    app: &Arc<JellyfinState>,
    call: &Call,
    device: &DeviceRow,
    path: &[&str],
) -> Result<Response, Refused> {
    let body = match *path {
        ["system", "info"] => server(app),
        ["system", "endpoint"] => json!({ "IsLocal": false, "IsInNetwork": false }),
        ["users"] => json!([person(app, &device.user)]),
        // `/Users/{id}`: another person's id was refused before.
        ["users", _] => person(app, &device.user),
        ["userviews"] => dto::page(vec![dto::library(&app.server_id)], 1, 0),
        ["sessions"] => json!([session(app, call, device)]),
        ["sessions", "logout"] => {
            app.svc().accounts().revoke_device(device.id).await?;
            info!(user = %device.user.name, device = %device.name, "a Jellyfin app signed out");
            return Ok(StatusCode::NO_CONTENT.into_response());
        }
        ["sessions", "capabilities", ..] => {
            crate::socket::capabilities(app, call, device.id)?;
            return Ok(StatusCode::NO_CONTENT.into_response());
        }
        ["displaypreferences", id] => json!({
            "Id": id, "SortBy": "SortName", "SortOrder": "Ascending", "RememberIndexing": false, "RememberSorting": false,
            "PrimaryImageHeight": 250, "PrimaryImageWidth": 250, "ScrollDirection": "Horizontal", "ShowBackdrop": true,
            "ShowSidebar": false, "Client": "", "CustomPrefs": {},
        }),
        ["plugins"] => json!([]),
        _ => return Err(Refused::NotFound("this part of Jellyfin's API is not here")),
    };
    Ok(Json(body).into_response())
}

/// A person, with the policy apps read to decide which buttons to show. Never an administrator:
/// this API manages nothing.
fn person(app: &JellyfinState, user: &UserRow) -> Value {
    json!({
        "Name": user.name, "ServerId": app.server_id, "Id": guid(user.uid.uuid()),
        "HasPassword": true, "HasConfiguredPassword": true, "HasConfiguredEasyPassword": false, "EnableAutoLogin": false,
        "Configuration": {
            "PlayDefaultAudioTrack": true, "DisplayMissingEpisodes": false, "SubtitleMode": "Default",
            "DisplayCollectionsView": false, "EnableLocalPassword": false, "HidePlayedInLatest": false,
            "RememberAudioSelections": true, "RememberSubtitleSelections": true, "EnableNextEpisodeAutoPlay": true,
            "GroupedFolders": [], "OrderedViews": [], "LatestItemsExcludes": [], "MyMediaExcludes": [],
        },
        "Policy": {
            "IsAdministrator": false, "IsHidden": true, "IsDisabled": user.disabled, "EnableUserPreferenceAccess": true,
            "EnableRemoteControlOfOtherUsers": false, "EnableSharedDeviceControl": false, "EnableRemoteAccess": true,
            "EnableLiveTvManagement": false, "EnableLiveTvAccess": false, "EnableMediaPlayback": true,
            "EnableAudioPlaybackTranscoding": true, "EnableVideoPlaybackTranscoding": false,
            "EnablePlaybackRemuxing": false, "EnableContentDeletion": false, "EnableContentDownloading": true,
            "EnableSyncTranscoding": true, "EnableMediaConversion": false, "EnableAllDevices": true,
            "EnableAllChannels": false, "EnableAllFolders": true, "InvalidLoginAttemptCount": 0,
            "LoginAttemptsBeforeLockout": -1, "MaxActiveSessions": 0, "EnablePublicSharing": false,
            "RemoteClientBitrateLimit": 0, "SyncPlayAccess": "None", "AuthenticationProviderId": "",
            "PasswordResetProviderId": "",
        },
    })
}

fn session(app: &JellyfinState, call: &Call, device: &DeviceRow) -> Value {
    let who = Credential::of(call);
    json!({
        "Id": guid(device.uid.uuid()), "UserId": guid(device.user.uid.uuid()), "UserName": device.user.name,
        "Client": who.client.as_deref().unwrap_or(&device.name), "ApplicationVersion": who.version.as_deref().unwrap_or(""),
        "DeviceName": who.device.as_deref().unwrap_or(&device.name), "DeviceId": who.device_id.as_deref().unwrap_or(""),
        "ServerId": app.server_id, "LastActivityDate": now().iso8601(), "IsActive": true,
        "SupportsRemoteControl": false, "SupportsMediaControl": false, "HasCustomDeviceName": false,
        "PlayableMediaTypes": ["Audio"], "SupportedCommands": [], "AdditionalUsers": [], "NowPlayingQueue": [],
        "PlayState": { "CanSeek": true, "IsPaused": false, "IsMuted": false, "RepeatMode": "RepeatNone", "PlaybackOrder": "Default" },
    })
}
