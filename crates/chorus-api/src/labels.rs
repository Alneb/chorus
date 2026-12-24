//! The albums on a label [G-057]: its page, opened from an album that names it.

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::scope::LibraryScope;
use chorus_wire::library::{AlbumDto, Page};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::extract::{Json, Query};
use crate::genres::PageOf;
use crate::library::{album_dto, store_err};
use crate::media::Urls;
use crate::{ApiError, ApiState, Authed};

/// Which label.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LabelOf {
    /// Its name, as an album says it. Case, spaces and punctuation make no difference.
    pub name: String,
}

/// The albums of the library that came out on a label, the latest first. Empty for a label no album here is on.
#[utoipa::path(get, path = "/api/labels/albums", tag = "library", operation_id = "label_albums",
    params(LabelOf, PageOf), security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Page<AlbumDto>)))]
pub async fn label_albums(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(label): Query<LabelOf>,
    Query(p): Query<PageOf>,
) -> Result<Json<Page<AlbumDto>>, ApiError> {
    let rows = state.svc().library().label_albums(&label.name, p.limit(), p.offset).await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(p.of(rows.iter().map(|a| album_dto(&state, &urls, a)).collect())))
}
