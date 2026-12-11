//! A recording's lyrics over the native API (docs/design/LYRICS.md §7): every version, best
//! first, parsed. Scope `library`, like every library read; the caller's hidden rows apply.

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::entity::Recording;
use chorus_domain::id::RecordingUid;
use chorus_domain::scope::LibraryScope;
use chorus_services::lyrics::ShownLyrics;
use chorus_wire::lyrics::{LyricsContent, LyricsDto, LyricsList};

use crate::catalog::View;
use crate::extract::Json;
use crate::found::Found;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// A recording's lyrics versions, best first (original before translations, synced before
/// plain, the owner's files before providers). No lyrics: an empty list, not a 404.
#[utoipa::path(get, path = "/api/library/recordings/{id}/lyrics", tag = "library", operation_id = "list_recording_lyrics",
    params(("id" = RecordingUid, Path)),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = LyricsList), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"), (status = 404, body = ErrorBody)))]
pub async fn recording_lyrics(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, uid }: Found<Recording>,
) -> Result<Json<LyricsList>, ApiError> {
    let view = View::of(&state, &auth.principal).await?;
    let shown = state.svc().lyrics().of(id, view.hidden).await.map_err(service_err)?;
    Ok(Json(LyricsList { recording: uid, versions: shown.iter().map(lyrics_dto).collect() }))
}

pub(crate) fn lyrics_dto(s: &ShownLyrics) -> LyricsDto {
    LyricsDto {
        id: s.stored.uuid.clone(),
        kind: s.stored.kind,
        source: s.stored.source,
        language: s.stored.language.as_ref().map(ToString::to_string),
        offset_ms: s.stored.offset_ms,
        content: LyricsContent::from(&s.lyrics),
    }
}
