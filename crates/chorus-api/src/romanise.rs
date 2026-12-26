//! Names and lyrics in other scripts, in Latin letters, for the hint beside the original
//! (`chorus_services::romanise`).

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::scope::LibraryScope;
use chorus_wire::romanise::{RomaniseIn, RomaniseOut};

use crate::extract::Json;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// A long song has a few hundred lines.
const MOST_TEXTS: usize = 1_000;
const MOST_BYTES: usize = 100_000;

/// Texts in Latin letters, in the order asked; `null` for one written in them already. The lines of a song belong in
/// one request: together they tell Chinese from Japanese. An artist's
/// own romanised name (from MusicBrainz or tags) wins over a reading.
#[utoipa::path(post, path = "/api/romanise", tag = "library", operation_id = "romanise",
    request_body = RomaniseIn,
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = RomaniseOut), (status = 400, body = ErrorBody, description = "too much at once")))]
pub async fn romanise(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<RomaniseIn>,
) -> Result<Json<RomaniseOut>, ApiError> {
    if body.texts.len() > MOST_TEXTS || body.texts.iter().map(String::len).sum::<usize>() > MOST_BYTES {
        return Err(ApiError::BadRequest("at most 1,000 texts and 100 kB at once"));
    }
    let romanised = state.svc().romanise().texts(body.texts).await.map_err(service_err)?;
    Ok(Json(RomaniseOut { romanised }))
}
