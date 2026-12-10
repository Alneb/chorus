//! A user's own settings (design/SETTINGS.md): `GET/PATCH /api/me/settings`. Scope `library`,
//! as they shape library reads; synced to every device of the user (`Change::Settings`).

use std::sync::Arc;

use crate::extract::Json;
use axum::extract::State;
use chorus_domain::scope::LibraryScope;
use chorus_domain::settings::{SettingsPatch, UserSettings};
use chorus_wire::settings::{UserSettingsDto, UserSettingsPatch};

use crate::store_call::{store_err, write};
use crate::{ApiError, ApiState, Authed, ErrorBody};

const fn dto(s: UserSettings) -> UserSettingsDto {
    UserSettingsDto { show_hidden: s.show_hidden }
}

/// The caller's settings, defaults filled in.
#[utoipa::path(get, path = "/api/me/settings", tag = "auth", operation_id = "my_settings",
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = UserSettingsDto), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn get(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<UserSettingsDto>, ApiError> {
    let s = state.store.user_settings(auth.principal.user().id).await.map_err(store_err)?;
    Ok(Json(dto(s)))
}

/// Change some of the caller's settings (a field left out stays); answers all of them.
#[utoipa::path(patch, path = "/api/me/settings", tag = "auth", operation_id = "set_my_settings",
    request_body = UserSettingsPatch,
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = UserSettingsDto), (status = 400, body = ErrorBody), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn patch(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<UserSettingsPatch>,
) -> Result<Json<UserSettingsDto>, ApiError> {
    let user = auth.principal.user().id;
    let patch = SettingsPatch { show_hidden: body.show_hidden };
    let s = write(&state, async |tx| tx.set_user_settings(user, patch).await).await?;
    Ok(Json(dto(s)))
}
