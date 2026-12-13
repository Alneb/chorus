//! A recording's lyrics over the native API (docs/design/LYRICS.md §7): every version, best
//! first, parsed. Scope `library`, like every library read; the caller's hidden rows apply.

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::entity::Recording;
use chorus_domain::id::RecordingUid;
use chorus_domain::lyrics::LookupOutcome;
use chorus_domain::scope::LibraryScope;
use chorus_services::lyrics::ShownLyrics;
use chorus_services::lyrics_fetch::LookupNow;
use chorus_services::model::Visitor;
use chorus_wire::lyrics::{LyricsContent, LyricsDto, LyricsFetchOutcome, LyricsFetchResult, LyricsList};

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
    let view = View::on(&state, &auth.principal, Visitor::Recording(id)).await?;
    let shown = state.svc().lyrics().of(id, view.hidden).await.map_err(service_err)?;
    Ok(Json(LyricsList { recording: uid, versions: shown.iter().map(lyrics_dto).collect() }))
}

/// Look the recording's lyrics up now (LRCLIB), unless it already has a synced version, its
/// files say it is instrumental, or the provider answered lately; answers what happened and the
/// versions after it. A player calls this when it starts a song without synced lyrics (G-220);
/// the background sweep does the same for the whole library, slowly. The lookup sends the song's
/// artist, title, album and duration to the lyrics provider (LYRICS.md §8); nothing is written
/// to the library.
#[utoipa::path(post, path = "/api/library/recordings/{id}/lyrics/fetch", tag = "library", operation_id = "fetch_recording_lyrics",
    params(("id" = RecordingUid, Path)),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = LyricsFetchResult), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"), (status = 404, body = ErrorBody)))]
pub async fn fetch_recording_lyrics(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, uid }: Found<Recording>,
) -> Result<Json<LyricsFetchResult>, ApiError> {
    let outcome = match state.ports.lyrics.lookup_now(id).await {
        None => LyricsFetchOutcome::Off,
        Some(Err(e)) => return Err(crate::service_call::internal("lyrics lookup storage failed")(&e)),
        Some(Ok(now)) => match now {
            LookupNow::Asked(LookupOutcome::Found) => LyricsFetchOutcome::Found,
            LookupNow::Asked(LookupOutcome::Instrumental) => LyricsFetchOutcome::Instrumental,
            LookupNow::Asked(LookupOutcome::NotFound) => LyricsFetchOutcome::NotFound,
            LookupNow::HasSynced => LyricsFetchOutcome::HasSynced,
            LookupNow::Instrumental => LyricsFetchOutcome::InstrumentalFiles,
            LookupNow::AskedRecently(_) => LyricsFetchOutcome::AskedRecently,
            LookupNow::NotPlayable => LyricsFetchOutcome::NotPlayable,
            LookupNow::Unavailable(_) => LyricsFetchOutcome::Unavailable,
        },
    };
    let view = View::on(&state, &auth.principal, Visitor::Recording(id)).await?;
    let shown = state.svc().lyrics().of(id, view.hidden).await.map_err(service_err)?;
    let lyrics = LyricsList { recording: uid, versions: shown.iter().map(lyrics_dto).collect() };
    Ok(Json(LyricsFetchResult { outcome, lyrics }))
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
