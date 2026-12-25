//! Accounts over the native API (design/API-ADMIN.md): one's own password, devices and
//! "log out everywhere" (`/api/me/*`, `/api/devices`), and the admin's users and everyone's
//! devices (`/api/admin/users`, `/api/admin/devices`). The same store calls as `chorusd user …`
//! and `chorusd device …`.
//!
//! * **Credentials that mint credentials are a person's.** Creating a device, reading an app
//!   password, changing one's password and logging out everywhere take a [`Person`]: a browser
//!   session or the trusted proxy's user, never a device key (a stolen key must not mint more
//!   keys or lock its owner out), and never a cross-site request.
//! * **A device's own settings are the device's too:** its stream quality takes a
//!   [`PersonOrDevice`], so a key (holding `stream`) reads and sets its own device's, no other.
//! * **Own rows only:** another user's device is a 404, the same as one that doesn't exist.
//! * **Users and devices are named by their public uuids** (`UserUid`, `DeviceUid`; owner,
//!   session 007): a rename can't break a reference, and row ids stay private.

use std::sync::Arc;

use crate::extract::Json;
use crate::extract::Path;
use axum::extract::{FromRequestParts, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use chorus_auth::password::{LoginRefusal, hash_password};
use chorus_auth::{AuthError, app_password};
use chorus_domain::device::DeviceKind;
use chorus_domain::id::{DeviceId, DeviceUid, UserId, UserUid};
use chorus_domain::scope::{AdminScope, Scope};
use chorus_domain::secret::Secret;
use chorus_domain::time::UnixMs;
use chorus_domain::user::UserName;
use chorus_services::model::{DeviceRow, UserRow};
use chorus_wire::accounts::{
    AppPassword, ChangePassword, DeviceAdmin, DeviceDto, DeviceStreamQuality, DisabledDto, LeavingDto, LoggedOut,
    NewDevice, NewUser, SetAdmin, SetDisabled, SetGuest, SetPassword, UserDto,
};
use chorus_wire::login::NewDeviceKey;
use tracing::{info, warn};

use crate::client_addr::ClientAddr;
use crate::login::new_device_key;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody, Peer, Principal, principal};

/// A person at chorus's own pages: a browser session or the trusted proxy's user. A device key
/// is refused with 403, and so is a request a browser marks cross-site.
#[derive(Debug)]
pub struct Person(pub UserRow);

impl FromRequestParts<Arc<ApiState>> for Person {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &Arc<ApiState>) -> Result<Self, Self::Rejection> {
        match caller(parts, state).await? {
            Principal::Session(u) | Principal::Proxy(u) => Ok(Self(u)),
            Principal::Device(_) => {
                Err(ApiError::NotAllowed("a device key can't do this; sign in in a browser (a session)"))
            }
        }
    }
}

/// Who calls, after the cross-site guard every route of this module shares.
async fn caller(parts: &Parts, state: &ApiState) -> Result<Principal, ApiError> {
    let Peer(peer) = Peer::of(parts);
    if parts.headers.get("sec-fetch-site").is_some_and(|v| v.as_bytes() == b"cross-site") {
        return Err(ApiError::NotAllowed("this is done from chorus's own pages only"));
    }
    principal(state, &parts.headers, peer).await
}

/// A [`Person`], or a device key holding `stream`: for a device's own settings, which the device
/// may read and change itself (owner, session 012: a client sets its own stream quality). A key
/// without `stream` is a 403 before any lookup, like every scoped route; which device the key may
/// manage is [`PersonOrDevice::device`]'s rule.
#[derive(Debug)]
pub enum PersonOrDevice {
    Person(UserRow),
    Device(DeviceRow),
}

impl FromRequestParts<Arc<ApiState>> for PersonOrDevice {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &Arc<ApiState>) -> Result<Self, Self::Rejection> {
        match caller(parts, state).await? {
            Principal::Session(u) | Principal::Proxy(u) => Ok(Self::Person(u)),
            p @ Principal::Device(_) if !p.allows(Scope::Stream) => Err(ApiError::Forbidden(Scope::Stream)),
            Principal::Device(d) => Ok(Self::Device(d)),
        }
    }
}

impl PersonOrDevice {
    /// The device `id` names, if the caller may manage it: any of a person's own devices, or a
    /// key's own device only. Anything else is a 404, the same as a device that doesn't exist.
    async fn device(&self, state: &ApiState, id: DeviceUid) -> Result<DeviceRow, ApiError> {
        match self {
            Self::Person(me) => own_device(state, me.id, id).await,
            Self::Device(d) if d.uid == id => Ok(d.clone()),
            Self::Device(_) => Err(ApiError::NotFound("device")),
        }
    }
}

fn device_dto(d: DeviceRow) -> DeviceDto {
    DeviceDto {
        id: d.uid,
        user_id: d.user.uid,
        user: d.user.name,
        name: d.name,
        kind: d.kind,
        scopes: d.scopes,
        legacy_login: d.legacy_login,
        created_at: UnixMs(d.created_ms),
        last_seen_at: d.last_seen_ms.map(UnixMs),
        revoked: d.revoked,
    }
}

/// `id` if it is one of `user`'s devices; a 404 otherwise (whether or not it exists).
async fn own_device(state: &ApiState, user: UserId, id: DeviceUid) -> Result<DeviceRow, ApiError> {
    match state.svc().accounts().device_by_uid(id).await.map_err(service_err)? {
        Some(d) if d.user.id == user => Ok(d),
        _ => Err(ApiError::NotFound("device")),
    }
}

async fn any_device(state: &ApiState, id: DeviceUid) -> Result<DeviceRow, ApiError> {
    state.svc().accounts().device_by_uid(id).await.map_err(service_err)?.ok_or(ApiError::NotFound("device"))
}

/// Revoke a device and wake the event sockets, so one open with its key closes at once.
async fn revoke(state: &ApiState, id: DeviceId) -> Result<(), ApiError> {
    state.svc().accounts().revoke_device(id).await.map_err(service_err)?;
    state.logouts.send_modify(|n| *n += 1);
    Ok(())
}

/// End every session of `user` and the URLs signed for them; devices keep working.
async fn logout_everywhere(state: &ApiState, user: UserId) -> Result<LoggedOut, ApiError> {
    let ended = state.svc().accounts().logout_user(user).await.map_err(service_err)?;
    state.logouts.send_modify(|n| *n += 1);
    Ok(LoggedOut { sessions: ended.ok_or(ApiError::NotFound("user"))? })
}

/// Hash a new password off the async threads (argon2id is ~50 ms of CPU).
async fn hash(password: String) -> Result<String, ApiError> {
    let pw = Secret::new(password);
    match tokio::task::spawn_blocking(move || hash_password(pw.expose())).await {
        Ok(Ok(phc)) => Ok(phc),
        Ok(Err(AuthError::PasswordPolicy(why))) => Err(ApiError::Invalid(why)),
        Ok(Err(e)) => {
            warn!(error = %e, "could not hash a password");
            Err(ApiError::Internal)
        }
        Err(e) => {
            warn!(error = %e, "the password hashing task failed");
            Err(ApiError::Internal)
        }
    }
}

async fn set_password(state: &ApiState, user: UserId, password: String) -> Result<(), ApiError> {
    let phc = hash(password).await?;
    let found = state.svc().accounts().set_password_hash(user, Some(&phc)).await.map_err(service_err)?;
    if found { Ok(()) } else { Err(ApiError::NotFound("user")) }
}

/// The user named `name` (admin routes).
/// The user an admin route names by uuid; a 404 if there is none.
pub(crate) async fn named(state: &ApiState, user: UserUid) -> Result<UserRow, ApiError> {
    state.svc().accounts().user_by_uid(user).await.map_err(service_err)?.ok_or(ApiError::NotFound("user"))
}

// ───────────────────────────── one's own account ─────────────────────────────

/// Change one's own password (mode `local`). The current one is checked like a login (rate
/// limited per user and client) when one is set. Sessions stay signed in.
#[utoipa::path(put, operation_id = "account_change_password", path = "/api/me/password", tag = "accounts", request_body = ChangePassword,
    security(("session" = [])),
    responses((status = 204), (status = 400, body = ErrorBody, description = "too short or too long"),
        (status = 401, body = ErrorBody, description = "the current password is wrong or missing"),
        (status = 403, body = ErrorBody, description = "a device key, or a cross-site request"),
        (status = 404, body = ErrorBody, description = "not mode `local`"),
        (status = 429, body = ErrorBody, description = "too many wrong passwords; see `Retry-After`")))]
pub async fn change_password(
    State(state): State<Arc<ApiState>>,
    Person(me): Person,
    client: ClientAddr,
    Json(body): Json<ChangePassword>,
) -> Result<StatusCode, ApiError> {
    let Some(logins) = state.deployment.passwords() else {
        return Err(ApiError::NotFound("password login in this auth mode"));
    };
    let has_one =
        state.svc().accounts().password_by_name(&me.name).await.map_err(service_err)?.is_some_and(|p| p.hash.is_some());
    if has_one {
        let current = body.current.as_deref().ok_or(ApiError::WrongCredentials)?;
        match state.svc().accounts().password_login(logins, &me.name, current, client.0).await {
            Ok(Ok(_)) => {}
            Ok(Err(LoginRefusal::WrongCredentials)) => return Err(ApiError::WrongCredentials),
            Ok(Err(LoginRefusal::Disabled)) => return Err(ApiError::Unauthenticated),
            Ok(Err(LoginRefusal::TooManyAttempts(wait))) => return Err(ApiError::TooManyAttempts(wait)),
            Err(e) => {
                warn!(error = %e, "checking the current password failed");
                return Err(ApiError::Internal);
            }
        }
    }
    set_password(&state, me.id, body.new).await?;
    info!(user = %me.name, "password changed");
    Ok(StatusCode::NO_CONTENT)
}

/// Log oneself out everywhere: every browser session (this one too) and the URLs signed for
/// them. Devices keep working.
#[utoipa::path(post, operation_id = "logout_everywhere", path = "/api/me/logout", tag = "accounts", security(("session" = [])),
    responses((status = 200, body = LoggedOut),
        (status = 403, body = ErrorBody, description = "a device key, or a cross-site request")))]
pub async fn logout_me(State(state): State<Arc<ApiState>>, Person(me): Person) -> Result<Json<LoggedOut>, ApiError> {
    Ok(Json(logout_everywhere(&state, me.id).await?))
}

/// An app signs out: the key it calls with is revoked, so a lost or reset phone can't come back
/// with it. Only a device key may: a browser signs out with `/auth/logout`.
#[utoipa::path(post, operation_id = "device_sign_out", path = "/api/device/sign-out", tag = "accounts", security(("device_key" = ["stream"]), ("session" = [])),
    responses((status = 204), (status = 403, body = ErrorBody, description = "not a device key, or one without `stream`")))]
pub async fn device_sign_out(
    auth: crate::Authed<chorus_domain::scope::StreamScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, ApiError> {
    let Principal::Device(d) = auth.principal else {
        return Err(ApiError::NotAllowed("only an app signs out this way; a browser uses /auth/logout"));
    };
    revoke(&state, d.id).await?;
    info!(user = %d.user.name, device = %d.uid, "an app signed out");
    Ok(StatusCode::NO_CONTENT)
}

/// One's own devices, revoked ones included.
#[utoipa::path(get, operation_id = "my_devices", path = "/api/devices", tag = "accounts", security(("session" = [])),
    responses((status = 200, body = Vec<DeviceDto>),
        (status = 403, body = ErrorBody, description = "a device key, or a cross-site request")))]
pub async fn devices(State(state): State<Arc<ApiState>>, Person(me): Person) -> Result<Json<Vec<DeviceDto>>, ApiError> {
    let rows = state.svc().accounts().devices_of(me.id).await.map_err(service_err)?;
    Ok(Json(rows.into_iter().map(device_dto).collect()))
}

/// Register a device for oneself; its API key (and app password, for Subsonic apps) is shown
/// once, in this answer.
#[utoipa::path(post, operation_id = "account_create_device", path = "/api/devices", tag = "accounts", request_body = NewDevice,
    security(("session" = [])),
    responses((status = 201, body = NewDeviceKey), (status = 400, body = ErrorBody, description = "a blank or too long name"),
        (status = 403, body = ErrorBody, description = "a device key, a cross-site request, or a guest's app that plays files"),
        (status = 409, body = ErrorBody, description = "you already have a device by that name")))]
pub async fn create_device(
    State(state): State<Arc<ApiState>>,
    Person(me): Person,
    Json(body): Json<NewDevice>,
) -> Result<(StatusCode, Json<NewDeviceKey>), ApiError> {
    if me.standing.is_guest() && matches!(body.kind, DeviceKind::SubsonicApp | DeviceKind::JellyfinApp) {
        return Err(ApiError::NotAllowed(
            "this kind of app plays files on the server, and a guest has none: use chorus's own app or the browser",
        ));
    }
    let new = match state.svc().accounts().register_device(me.id, &body.name, body.kind).await {
        Ok(n) => n,
        Err(e @ AuthError::DeviceName(_)) => return Err(ApiError::Invalid(e.to_string())),
        Err(e @ AuthError::DeviceNameTaken(_)) => return Err(ApiError::Conflict(e.to_string())),
        Err(e) => {
            warn!(error = %e, "could not register a device");
            return Err(ApiError::Internal);
        }
    };
    info!(user = %me.name, device = %new.device.uid, kind = %new.device.kind, "device registered from a session");
    Ok((StatusCode::CREATED, Json(new_device_key(&state.key, &new))))
}

/// A device's Subsonic app password, again (it is derived from the server key, not stored).
#[utoipa::path(get, operation_id = "account_device_password", path = "/api/devices/{id}/password", tag = "accounts",
    params(("id" = DeviceUid, Path, description = "the device")), security(("session" = [])),
    responses((status = 200, body = AppPassword),
        (status = 403, body = ErrorBody, description = "a device key, or a cross-site request"),
        (status = 404, body = ErrorBody, description = "not one of your devices"),
        (status = 409, body = ErrorBody, description = "revoked, or a kind without an app password")))]
pub async fn device_password(
    State(state): State<Arc<ApiState>>,
    Person(me): Person,
    Path(id): Path<DeviceUid>,
) -> Result<Json<AppPassword>, ApiError> {
    let d = own_device(&state, me.id, id).await?;
    if d.revoked {
        return Err(ApiError::Conflict("this device is revoked".into()));
    }
    if !d.legacy_login {
        return Err(ApiError::Conflict(format!("a {} device has no app password; it uses its API key", d.kind)));
    }
    Ok(Json(AppPassword { username: me.name, app_password: app_password(&state.key, &d).expose().clone() }))
}

/// Revoke one of one's devices: its keys, app password and signed URLs stop working at once.
#[utoipa::path(delete, operation_id = "account_revoke_device", path = "/api/devices/{id}", tag = "accounts",
    params(("id" = DeviceUid, Path, description = "the device")), security(("session" = [])),
    responses((status = 204), (status = 403, body = ErrorBody, description = "a device key, or a cross-site request"),
        (status = 404, body = ErrorBody, description = "not one of your devices")))]
pub async fn revoke_device(
    State(state): State<Arc<ApiState>>,
    Person(me): Person,
    Path(id): Path<DeviceUid>,
) -> Result<StatusCode, ApiError> {
    let d = own_device(&state, me.id, id).await?;
    revoke(&state, d.id).await?;
    info!(user = %me.name, device = %id, "device revoked");
    Ok(StatusCode::NO_CONTENT)
}

/// Let one of one's devices manage the server, or stop it. Only from a browser (a device key
/// can't raise itself or another), and only an admin may turn it on; anyone may turn it off.
#[utoipa::path(post, operation_id = "account_device_admin", path = "/api/devices/{id}/admin", tag = "accounts",
    params(("id" = DeviceUid, Path, description = "the device")), request_body = DeviceAdmin, security(("session" = [])),
    responses((status = 200, body = DeviceDto),
        (status = 403, body = ErrorBody, description = "a device key, a cross-site request, or not an admin"),
        (status = 404, body = ErrorBody, description = "not one of your devices"),
        (status = 409, body = ErrorBody, description = "revoked")))]
pub async fn device_admin(
    State(state): State<Arc<ApiState>>,
    Person(me): Person,
    Path(id): Path<DeviceUid>,
    Json(body): Json<DeviceAdmin>,
) -> Result<Json<DeviceDto>, ApiError> {
    if body.admin && !me.is_admin {
        return Err(ApiError::NotAllowed("only an admin can let a device manage the server"));
    }
    let d = own_device(&state, me.id, id).await?;
    if d.revoked {
        return Err(ApiError::Conflict("this device is revoked".into()));
    }
    let accounts = state.svc().accounts();
    accounts.set_device_admin(d.id, body.admin).await.map_err(service_err)?;
    info!(user = %me.name, device = %id, admin = body.admin, "a device's admin rights changed");
    let now = own_device(&state, me.id, id).await?;
    Ok(Json(device_dto(now)))
}

/// One of one's devices' stream quality override (`null`: it follows one's own setting). A
/// device key reads its own device's only.
#[utoipa::path(get, operation_id = "device_stream_quality", path = "/api/devices/{id}/stream-quality", tag = "accounts",
    params(("id" = DeviceUid, Path, description = "the device")), security(("device_key" = ["stream"]), ("session" = [])),
    responses((status = 200, body = DeviceStreamQuality),
        (status = 403, body = ErrorBody, description = "a device key without `stream`, or a cross-site request"),
        (status = 404, body = ErrorBody, description = "not one of your devices (for a device key: not this device)")))]
pub async fn device_stream_quality(
    State(state): State<Arc<ApiState>>,
    caller: PersonOrDevice,
    Path(id): Path<DeviceUid>,
) -> Result<Json<DeviceStreamQuality>, ApiError> {
    let d = caller.device(&state, id).await?;
    let quality = state.svc().accounts().device_stream_quality(d.id).await.map_err(service_err)?;
    Ok(Json(DeviceStreamQuality { quality }))
}

/// Set (or, with `null`, clear) a device's stream quality override: e.g. Opus on the phone's
/// Subsonic app, which doesn't say which network it is on (owner, session 009). A device key
/// sets its own device's only (owner, session 012).
#[utoipa::path(put, operation_id = "set_device_stream_quality", path = "/api/devices/{id}/stream-quality", tag = "accounts",
    params(("id" = DeviceUid, Path, description = "the device")), request_body = DeviceStreamQuality,
    security(("device_key" = ["stream"]), ("session" = [])),
    responses((status = 200, body = DeviceStreamQuality),
        (status = 403, body = ErrorBody, description = "a device key without `stream`, or a cross-site request"),
        (status = 404, body = ErrorBody, description = "not one of your devices (for a device key: not this device)")))]
pub async fn set_device_stream_quality(
    State(state): State<Arc<ApiState>>,
    caller: PersonOrDevice,
    Path(id): Path<DeviceUid>,
    Json(body): Json<DeviceStreamQuality>,
) -> Result<Json<DeviceStreamQuality>, ApiError> {
    let d = caller.device(&state, id).await?;
    state.svc().accounts().set_device_stream_quality(d.id, body.quality).await.map_err(service_err)?;
    Ok(Json(body))
}

// ───────────────────────────── admin ─────────────────────────────

/// Every user.
#[utoipa::path(get, operation_id = "admin_users", path = "/api/admin/users", tag = "admin",
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = Vec<UserDto>), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn users(State(state): State<Arc<ApiState>>, _: Authed<AdminScope>) -> Result<Json<Vec<UserDto>>, ApiError> {
    let rows = state.svc().accounts().users().await.map_err(service_err)?;
    Ok(Json(
        rows.into_iter()
            .map(|s| UserDto {
                id: s.user.uid,
                disabled: s.user.disabled,
                name: s.user.name,
                admin: s.user.is_admin,
                curator: s.user.curator,
                guest: s.user.standing.is_guest(),
                has_password: s.has_password,
                devices: s.live_devices,
                created_at: UnixMs(s.created_ms),
                erase_at: s.erase_at,
                admin_by_group: s.says.admin,
                guest_by_group: s.says.guest,
                signs_in_again: s.paused,
            })
            .collect(),
    ))
}

/// Create a user, optionally with a first password.
#[utoipa::path(post, operation_id = "admin_create_user", path = "/api/admin/users", tag = "admin", request_body = NewUser,
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 201, body = UserDto), (status = 400, body = ErrorBody, description = "a blank name, a name with `@` or `/`, a password too short or long, or a guest who administers"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "the name is taken")))]
pub async fn create_user(
    State(state): State<Arc<ApiState>>,
    auth: Authed<AdminScope>,
    Json(body): Json<NewUser>,
) -> Result<(StatusCode, Json<UserDto>), ApiError> {
    let name = UserName::parse(&body.name).map_err(|e| ApiError::Invalid(e.to_string()))?;
    // Hashed before the transaction, so a refused password creates nothing.
    let phc = match body.password {
        Some(p) => Some(hash(p).await?),
        None => None,
    };
    let id = match state.svc().accounts().create_user(&name, body.admin, body.guest, phc.as_deref()).await {
        Ok(id) => id,
        Err(e) if e.is_unique_violation() => return Err(ApiError::Conflict(format!("a user named `{name}` exists"))),
        Err(e) => return Err(service_err(e)),
    };
    info!(admin = %auth.principal.user().name, user = %name, is_admin = body.admin, guest = body.guest, "user created");
    let uid = state.svc().accounts().user_by_id(id).await.map_err(service_err)?.ok_or(ApiError::Internal)?.uid;
    let dto = UserDto {
        id: uid,
        disabled: false,
        name: name.to_string(),
        admin: body.admin,
        curator: false,
        guest: body.guest,
        has_password: phc.is_some(),
        devices: 0,
        created_at: UnixMs(crate::now_ms()),
        erase_at: None,
        admin_by_group: None,
        guest_by_group: None,
        signs_in_again: false,
    };
    Ok((StatusCode::CREATED, Json(dto)))
}

/// Set a user's password (it signs in with auth mode `local` only).
#[utoipa::path(put, operation_id = "admin_set_password", path = "/api/admin/users/{user}/password", tag = "admin", request_body = SetPassword,
    params(("user" = UserUid, Path, description = "the user")),
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 204), (status = 400, body = ErrorBody, description = "too short or too long"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn admin_set_password(
    State(state): State<Arc<ApiState>>,
    auth: Authed<AdminScope>,
    Path(uid): Path<UserUid>,
    Json(body): Json<SetPassword>,
) -> Result<StatusCode, ApiError> {
    let user = named(&state, uid).await?;
    set_password(&state, user.id, body.password).await?;
    info!(admin = %auth.principal.user().name, user = %user.name, "password set by an admin");
    Ok(StatusCode::NO_CONTENT)
}

/// Log a user out everywhere (sessions and the URLs signed for them; devices keep working).
#[utoipa::path(post, operation_id = "admin_logout_user", path = "/api/admin/users/{user}/logout", tag = "admin",
    params(("user" = UserUid, Path, description = "the user")),
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = LoggedOut), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody)))]
pub async fn admin_logout(
    State(state): State<Arc<ApiState>>,
    _: Authed<AdminScope>,
    Path(uid): Path<UserUid>,
) -> Result<Json<LoggedOut>, ApiError> {
    let user = named(&state, uid).await?;
    Ok(Json(logout_everywhere(&state, user.id).await?))
}

/// Grant or withdraw admin. The last admin can't be demoted. With an IdP or proxy admin group
/// configured, the group decides again at the user's next login (OIDC) or request (proxy).
#[utoipa::path(put, operation_id = "admin_set_admin", path = "/api/admin/users/{user}/admin", tag = "admin", request_body = SetAdmin,
    params(("user" = UserUid, Path, description = "the user")),
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 204), (status = 400, body = ErrorBody, description = "the last admin"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn set_admin(
    State(state): State<Arc<ApiState>>,
    auth: Authed<AdminScope>,
    Path(uid): Path<UserUid>,
    Json(body): Json<SetAdmin>,
) -> Result<StatusCode, ApiError> {
    let user = named(&state, uid).await?;
    let found = state.svc().accounts().change_admin(user.id, body.admin).await.map_err(service_err)?;
    if !found {
        return Err(ApiError::NotFound("user"));
    }
    info!(admin = %auth.principal.user().name, user = %user.name, is_admin = body.admin, "admin flag changed");
    Ok(StatusCode::NO_CONTENT)
}

/// Make a user a guest (they stream and keep lists of their own, and their library is empty), or a
/// member again. Their open pages and apps are asked to sign in afresh.
#[utoipa::path(put, operation_id = "admin_set_guest", path = "/api/admin/users/{user}/guest", tag = "admin", request_body = SetGuest,
    params(("user" = UserUid, Path, description = "the user")),
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 204), (status = 400, body = ErrorBody, description = "an administrator, or who may tidy the library"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn set_guest(
    State(state): State<Arc<ApiState>>,
    auth: Authed<AdminScope>,
    Path(uid): Path<UserUid>,
    Json(body): Json<SetGuest>,
) -> Result<StatusCode, ApiError> {
    let user = named(&state, uid).await?;
    if !state.svc().accounts().set_guest(user.id, body.guest).await.map_err(service_err)? {
        return Err(ApiError::NotFound("user"));
    }
    if body.guest && !user.standing.is_guest() {
        // It holds the library's songs, which play nothing for them any more.
        crate::queue::empty(&state, user.id).await?;
    }
    // The albums they saved as a guest are looked for now.
    state.discover.saves_wake().notify_one();
    // Open event sockets look at their rights again.
    state.logouts.send_modify(|n| *n += 1);
    info!(admin = %auth.principal.user().name, user = %user.name, guest = body.guest, "guest flag changed");
    Ok(StatusCode::NO_CONTENT)
}

/// Disable a user (every sign-in refused, sessions ended, devices revoked, data kept) or
/// enable them again (their devices stay revoked: they pair again). Not yourself, and never
/// the last enabled admin.
#[utoipa::path(put, operation_id = "admin_set_disabled", path = "/api/admin/users/{user}/disabled", tag = "admin",
    request_body = SetDisabled, params(("user" = UserUid, Path, description = "the user")),
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = DisabledDto), (status = 400, body = ErrorBody, description = "yourself, or the last admin"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn set_disabled(
    State(state): State<Arc<ApiState>>,
    auth: Authed<AdminScope>,
    Path(uid): Path<UserUid>,
    Json(body): Json<SetDisabled>,
) -> Result<Json<DisabledDto>, ApiError> {
    let user = named(&state, uid).await?;
    if body.disabled && user.id == auth.principal.user().id {
        return Err(ApiError::Invalid("you can't disable yourself".into()));
    }
    let done = state
        .svc()
        .accounts()
        .set_disabled(user.id, body.disabled)
        .await
        .map_err(service_err)?
        .ok_or(ApiError::NotFound("user"))?;
    // Open event sockets of the user's sessions and devices close at once.
    state.logouts.send_modify(|n| *n += 1);
    info!(admin = %auth.principal.user().name, user = %user.name, disabled = body.disabled,
        sessions = done.sessions, devices = done.devices, "user disabled flag changed");
    Ok(Json(DisabledDto { disabled: body.disabled, sessions_ended: done.sessions, devices_revoked: done.devices }))
}

/// Delete an account. At once: every sign-in refused, sessions ended, devices revoked, nothing more sent to its
/// scrobble accounts. After 30 days all that is its own is erased, those accounts' keys too; shared playlists go
/// to somebody who is in them. Nothing is deleted at ListenBrainz or Last.fm. Until then
/// `POST /api/admin/users/{user}/restore` brings it back. Not yourself, and never the last enabled admin.
#[utoipa::path(delete, operation_id = "admin_delete_user", path = "/api/admin/users/{user}", tag = "admin",
    params(("user" = UserUid, Path, description = "the user")),
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = LeavingDto), (status = 400, body = ErrorBody, description = "yourself, or the last admin"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn delete_user(
    State(state): State<Arc<ApiState>>,
    auth: Authed<AdminScope>,
    Path(uid): Path<UserUid>,
) -> Result<Json<LeavingDto>, ApiError> {
    let user = named(&state, uid).await?;
    if user.id == auth.principal.user().id {
        return Err(ApiError::Invalid("you can't delete yourself".into()));
    }
    let leaving = state.svc().accounts().start_leaving(user.id).await.map_err(service_err)?;
    let leaving = leaving.ok_or(ApiError::NotFound("user"))?;
    // Open event sockets of the user's sessions and devices close at once.
    state.logouts.send_modify(|n| *n += 1);
    info!(admin = %auth.principal.user().name, user = %user.name, erase_at = leaving.erase_at.0, "account deleted; erased later");
    Ok(Json(LeavingDto {
        erase_at: leaving.erase_at,
        sessions_ended: leaving.ended.sessions,
        devices_revoked: leaving.ended.devices,
    }))
}

/// Bring a deleted account back, with all that is its own: it signs in again (its devices pair again), and what
/// waited for its scrobble accounts is sent. One that was disabled before it was deleted stays disabled.
#[utoipa::path(post, operation_id = "admin_restore_user", path = "/api/admin/users/{user}/restore", tag = "admin",
    params(("user" = UserUid, Path, description = "the user")),
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 204), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody), (status = 409, body = ErrorBody, description = "the account isn't deleted")))]
pub async fn restore_user(
    State(state): State<Arc<ApiState>>,
    auth: Authed<AdminScope>,
    Path(uid): Path<UserUid>,
) -> Result<StatusCode, ApiError> {
    let user = named(&state, uid).await?;
    if !state.svc().accounts().stop_leaving(user.id).await.map_err(service_err)? {
        return Err(ApiError::Conflict("this account isn't deleted".into()));
    }
    info!(admin = %auth.principal.user().name, user = %user.name, "a deleted account was brought back");
    Ok(StatusCode::NO_CONTENT)
}

/// Every user's devices.
#[utoipa::path(get, operation_id = "admin_devices", path = "/api/admin/devices", tag = "admin",
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = Vec<DeviceDto>), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn all_devices(
    State(state): State<Arc<ApiState>>,
    _: Authed<AdminScope>,
) -> Result<Json<Vec<DeviceDto>>, ApiError> {
    let rows = state.svc().accounts().devices().await.map_err(service_err)?;
    Ok(Json(rows.into_iter().map(device_dto).collect()))
}

/// Revoke anyone's device.
#[utoipa::path(delete, operation_id = "admin_revoke_device", path = "/api/admin/devices/{id}", tag = "admin",
    params(("id" = DeviceUid, Path, description = "the device")),
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 204), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn admin_revoke_device(
    State(state): State<Arc<ApiState>>,
    auth: Authed<AdminScope>,
    Path(id): Path<DeviceUid>,
) -> Result<StatusCode, ApiError> {
    let d = any_device(&state, id).await?;
    revoke(&state, d.id).await?;
    info!(admin = %auth.principal.user().name, user = %d.user.name, device = %id, "device revoked by an admin");
    Ok(StatusCode::NO_CONTENT)
}
