//! A recording's lyrics over the native API (docs/design/LYRICS.md §7): every version, best
//! first, parsed. Scope `library`, like every library read; the caller's hidden rows apply.

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::entity::Recording;
use chorus_domain::id::{Id, RecordingUid};
use chorus_domain::lyrics::{LookupOutcome, Lyrics, LyricsSource, LyricsSync};
use chorus_domain::scope::{LibraryScope, PlaylistsScope};
use chorus_services::lyrics::ShownLyrics;
use chorus_services::lyrics_fetch::LookupNow;
use chorus_wire::lyrics::{
    LyricsContent, LyricsDto, LyricsFetchOutcome, LyricsFetchResult, LyricsList, LyricsOwnIn, LyricsSayIn,
};

use crate::catalog::View;
use crate::extract::Json;
use crate::found::Found;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody, Open, Principal, guests};

/// A recording's lyrics versions, best first (original before translations, synced before
/// plain, the owner's files before providers). No lyrics: an empty list, not a 404.
#[utoipa::path(get, path = "/api/library/recordings/{id}/lyrics", tag = "library", operation_id = "list_recording_lyrics",
    params(("id" = RecordingUid, Path)),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = LyricsList), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"), (status = 404, body = ErrorBody)))]
pub async fn recording_lyrics(
    auth: Open<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, uid }: Found<Recording>,
) -> Result<Json<LyricsList>, ApiError> {
    let shown = shown(&state, &auth.principal, id).await?;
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
    auth: Open<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, uid }: Found<Recording>,
) -> Result<Json<LyricsFetchResult>, ApiError> {
    guests::within_reach(&state, &auth.principal, &[id]).await?;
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
    let shown = shown(&state, &auth.principal, id).await?;
    let outcome = if guests::guest(&auth.principal).is_some() { to_a_guest(&shown) } else { outcome };
    let lyrics = LyricsList { recording: uid, versions: shown.iter().map(lyrics_dto).collect() };
    Ok(Json(LyricsFetchResult { outcome, lyrics }))
}

/// Move the lines of one version for the caller (positive: sooner), and show it before the others or
/// where it belongs; answers the versions as they stand then. Only the caller's own words change
/// place: nothing of the text or the files does.
#[utoipa::path(put, path = "/api/library/recordings/{id}/lyrics", tag = "personal", operation_id = "say_recording_lyrics",
    params(("id" = RecordingUid, Path)), request_body = LyricsSayIn,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = LyricsList), (status = 400, body = ErrorBody, description = "moved by more than a minute"),
        (status = 403, body = ErrorBody), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"),
        (status = 404, body = ErrorBody)))]
pub async fn say_recording_lyrics(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, uid }: Found<Recording>,
    Json(say): Json<LyricsSayIn>,
) -> Result<Json<LyricsList>, ApiError> {
    let view = View::of(&state, &auth.principal).await?;
    let user = auth.principal.user().id;
    let shown = state
        .svc()
        .lyrics()
        .say(user, id, view.hidden, &say.version, say.offset_ms, say.first)
        .await
        .map_err(service_err)?;
    Ok(Json(LyricsList { recording: uid, versions: shown.iter().map(lyrics_dto).collect() }))
}

/// Keep the caller's own words for a song, plain or LRC (`[mm:ss.xx] line`); without `text`, take theirs
/// back. They stand first for the caller until another version is chosen, and nobody else is shown them;
/// answers the versions as they stand then.
#[utoipa::path(put, path = "/api/library/recordings/{id}/lyrics/own", tag = "personal", operation_id = "write_own_lyrics",
    params(("id" = RecordingUid, Path)), request_body = LyricsOwnIn,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = LyricsList), (status = 400, body = ErrorBody, description = "no words in the text, or more than 100 kB"),
        (status = 403, body = ErrorBody), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"),
        (status = 404, body = ErrorBody)))]
pub async fn write_own_lyrics(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, uid }: Found<Recording>,
    Json(own): Json<LyricsOwnIn>,
) -> Result<Json<LyricsList>, ApiError> {
    let view = View::of(&state, &auth.principal).await?;
    let user = auth.principal.user().id;
    let shown =
        state.svc().lyrics().write_own(user, id, view.hidden, own.text.as_deref()).await.map_err(service_err)?;
    Ok(Json(LyricsList { recording: uid, versions: shown.iter().map(lyrics_dto).collect() }))
}

/// The versions `caller` is shown: a guest, the providers' for a song they reached.
async fn shown(state: &ApiState, caller: &Principal, id: Id<Recording>) -> Result<Vec<ShownLyrics>, ApiError> {
    if guests::guest(caller).is_some() {
        guests::within_reach(state, caller, &[id]).await?;
        return state.svc().lyrics().of_providers(id).await.map_err(service_err);
    }
    let view = View::of(state, caller).await?;
    state.svc().lyrics().of(id, view.hidden, Some(caller.user().id)).await.map_err(service_err)
}

/// What a guest is told of a lookup: what they are shown, and nothing of why. The real outcome depends
/// on the versions they aren't shown (a file's own words stop the lookup).
fn to_a_guest(shown: &[ShownLyrics]) -> LyricsFetchOutcome {
    if shown.iter().any(|s| s.lyrics.sync() != LyricsSync::None) {
        LyricsFetchOutcome::HasSynced
    } else if shown.iter().any(|s| s.lyrics == Lyrics::Instrumental) {
        LyricsFetchOutcome::Instrumental
    } else if shown.is_empty() {
        LyricsFetchOutcome::NotFound
    } else {
        LyricsFetchOutcome::Found
    }
}

pub(crate) fn lyrics_dto(s: &ShownLyrics) -> LyricsDto {
    LyricsDto {
        id: s.stored.uuid.clone(),
        kind: s.stored.kind,
        source: s.stored.source,
        language: s.stored.language.as_ref().map(ToString::to_string),
        offset_ms: s.stored.offset_ms,
        first: s.chosen,
        text: (s.stored.source == LyricsSource::User).then(|| s.stored.body.clone()),
        content: LyricsContent::from(&s.lyrics),
    }
}
