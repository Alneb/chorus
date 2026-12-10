//! The library as modelled, over the native API (docs/design/API-LIBRARY-MODEL.md): release
//! groups with their editions and the default edition's reason, an edition's media and tracks,
//! a recording with its appearances, roles and copies (the format selector), and an artist's
//! profile. Scope `library`; every `{id}` resolves through [`Found`] (a merged-away uuid is a 308).
//!
//! The old album/track routes ([`crate::library`]) stay unchanged beside these (owner, session 007).
//!
//! **Hidden rows:** every read follows the caller's "show hidden" setting ([`View`],
//! design/SETTINGS.md): off (the default), a hidden row is a 404 here, as in the browse routes.

use std::sync::Arc;

use crate::extract::Json;
use crate::extract::Query;
use axum::extract::State;
use chorus_domain::catalog::{EditionRank, HiddenRows, explain_default};
use chorus_domain::entity::{Artist, Recording, Release, ReleaseGroup};
use chorus_domain::id::{ArtistUid, Id, RecordingUid, ReleaseGroupUid, ReleaseUid};
use chorus_domain::scope::LibraryScope;
use chorus_services::model::{CopyRow, CreditPartRow, EditionRow, GroupRow, MediumRow};
use chorus_wire::catalog::{
    AliasDto, AppearanceDto, ArtistProfile, CopyDto, CopyList, CreditPartDto, DefaultEditionDto, EditionDto,
    EditionPage, EditionRankDto, EditionTrackDto, MediumDto, RecordingPage, RelationDto, ReleaseGroupDto,
    ReleaseGroupPage, RoleDto,
};
use chorus_wire::library::Page;

use crate::found::Found;
use crate::library::{COPY_STREAM, Paging, Urls, store_err};
use crate::{ApiError, ApiState, Authed, ErrorBody, Principal};

/// Who is reading, as the catalogue answers them: their signed URLs and which rows they see.
pub(crate) struct View {
    pub urls: Urls,
    pub hidden: HiddenRows,
    /// Whose copy pins choose what plays (`CopyDto.plays_by_default`, `pinned`).
    pub user: chorus_domain::id::UserId,
}

impl View {
    /// The caller's view: URLs for their scopes, hidden rows per their settings.
    pub(crate) async fn of(state: &ApiState, principal: &Principal) -> Result<Self, ApiError> {
        let user = principal.user().id;
        let settings = state.svc().settings().user_settings(user).await.map_err(|e| store_err(&e))?;
        Ok(Self { urls: Urls::for_principal(principal), hidden: settings.hidden_rows(), user })
    }
}

fn credit_dto(parts: &[CreditPartRow]) -> Vec<CreditPartDto> {
    parts
        .iter()
        .map(|p| CreditPartDto {
            artist: p.artist_uid,
            name: p.name.clone(),
            credited_as: p.credited_as.clone(),
            join: p.join.clone(),
        })
        .collect()
}

fn group_dto(state: &ApiState, urls: &Urls, g: &GroupRow) -> ReleaseGroupDto {
    ReleaseGroupDto {
        id: g.uid,
        title: g.title.clone(),
        credit: credit_dto(&g.credit),
        primary_type: g.primary_type,
        secondary_types: g.secondary_types.clone(),
        first_year: g.first_year,
        editions: g.editions,
        default_edition: g.default_release_uid,
        cover_url: g.default_release_uid.and_then(|r| urls.signed(state, "cover", r)),
        hidden: g.hidden,
    }
}

fn edition_dto(state: &ApiState, urls: &Urls, e: &EditionRow) -> EditionDto {
    let EditionRank { owned_lossless, present_copies, tracks, hidden, .. } = e.rank;
    EditionDto {
        id: e.uid,
        group: e.group_uid,
        title: e.title.clone(),
        credit: credit_dto(&e.credit),
        date: e.date.map(|d| d.to_string()),
        status: e.status,
        country: e.country.clone(),
        barcode: e.barcode.clone(),
        packaging: e.packaging.clone(),
        disambiguation: e.disambiguation.clone(),
        mbid: e.mbid.clone(),
        media: e.media,
        formats: e.formats.clone(),
        rank: EditionRankDto { owned_lossless, present_copies, tracks },
        cover_url: urls.signed(state, "cover", e.uid),
        hidden,
    }
}

fn medium_dto(state: &ApiState, urls: &Urls, m: MediumRow) -> MediumDto {
    MediumDto {
        position: m.position,
        format: m.format,
        title: m.title,
        tracks: m
            .tracks
            .into_iter()
            .map(|t| EditionTrackDto {
                id: t.uid,
                recording: t.recording_uid,
                position: t.position,
                number: t.number,
                title: t.title,
                credit: credit_dto(&t.credit),
                duration_ms: t.duration_ms,
                stream_url: t.playable.then(|| urls.signed(state, "stream", t.uid)).flatten(),
            })
            .collect(),
    }
}

fn copy_dto(state: &ApiState, urls: &Urls, c: CopyRow) -> CopyDto {
    CopyDto {
        id: c.uid,
        kind: c.kind,
        media: c.media,
        codec: c.codec,
        lossless: c.lossless,
        bitrate_kbps: c.bitrate_kbps,
        sample_rate: c.sample_rate,
        bit_depth: c.bit_depth,
        channels: c.channels,
        duration_ms: c.duration_ms,
        provenance: c.provenance,
        status: c.status,
        segment_start_ms: c.segment.map(|s| s.0),
        segment_end_ms: c.segment.and_then(|s| s.1),
        path: c.path,
        provider: c.provider,
        found_on_track: c.found_on.map(|f| f.0),
        found_on_edition: c.found_on.map(|f| f.1),
        added_at: c.added_at,
        plays_by_default: c.choice.plays,
        pinned: c.choice.pinned,
        pinned_on: c.choice.pinned_on,
        stream_url: c.streamable.then(|| urls.signed(state, COPY_STREAM, c.uid)).flatten(),
    }
}

/// List albums (release groups) by title; with `after`, keyset paging by id for full copies.
#[utoipa::path(get, path = "/api/library/release-groups", tag = "library", operation_id = "list_release_groups",
    params(Paging),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Page<ReleaseGroupDto>), (status = 400, body = ErrorBody), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn release_groups(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<Paging>,
) -> Result<Json<Page<ReleaseGroupDto>>, ApiError> {
    if p.order.is_some() {
        return Err(ApiError::BadRequest("release groups are listed by title; `order` doesn't apply"));
    }
    let view = View::of(&state, &auth.principal).await?;
    let (rows, next) = if let Some(after) = p.keyset()? {
        let k = state
            .svc()
            .catalog()
            .release_groups_after(after, p.limit(), view.hidden)
            .await
            .map_err(|e| store_err(&e))?;
        (k.items, k.next)
    } else {
        let rows = state
            .svc()
            .catalog()
            .release_groups_page(p.limit(), p.offset, view.hidden)
            .await
            .map_err(|e| store_err(&e))?;
        (rows, None)
    };
    Ok(Json(p.page(rows.iter().map(|g| group_dto(&state, &view.urls, g)).collect(), next)))
}

/// One album: its editions, and the default edition with why the rule picked it.
#[utoipa::path(get, path = "/api/library/release-groups/{id}", tag = "library", operation_id = "get_release_group",
    params(("id" = ReleaseGroupUid, Path)),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = ReleaseGroupPage), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"), (status = 404, body = ErrorBody)))]
pub async fn release_group(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<ReleaseGroup>,
) -> Result<Json<ReleaseGroupPage>, ApiError> {
    Ok(Json(release_group_page(&state, &View::of(&state, &auth.principal).await?, id).await?))
}

/// The answer of `GET /api/library/release-groups/{id}` (also used by the bulk snapshot).
pub(crate) async fn release_group_page(
    state: &ApiState,
    view: &View,
    id: Id<ReleaseGroup>,
) -> Result<ReleaseGroupPage, ApiError> {
    let urls = &view.urls;
    let group = state.svc().catalog().release_group(id, view.hidden).await.map_err(|e| store_err(&e))?;
    let group = group.ok_or(ApiError::NotFound("release group"))?;
    // The rule ranks every edition, hidden ones too; the list shows what the caller may see.
    let editions = state.svc().catalog().group_editions(id).await.map_err(|e| store_err(&e))?;
    let ranks: Vec<_> = editions.iter().map(|e| e.rank).collect();
    let choice = explain_default(group.default_release, group.pinned, &ranks).ok_or(ApiError::NotFound("edition"))?;
    let rule_pick = editions.iter().find(|e| e.id == choice.pick).map(|e| e.uid).ok_or(ApiError::Internal)?;
    Ok(ReleaseGroupPage {
        default: DefaultEditionDto { edition: group.default_release_uid, reason: choice.reason, rule_pick },
        editions: editions
            .iter()
            .filter(|e| view.hidden.shows(e.rank.hidden))
            .map(|e| edition_dto(state, urls, e))
            .collect(),
        group: group_dto(state, urls, &group),
    })
}

/// One edition with its media and printed tracks.
#[utoipa::path(get, path = "/api/library/releases/{id}", tag = "library", operation_id = "get_release",
    params(("id" = ReleaseUid, Path)),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = EditionPage), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"), (status = 404, body = ErrorBody)))]
pub async fn release(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Release>,
) -> Result<Json<EditionPage>, ApiError> {
    Ok(Json(edition_page(&state, &View::of(&state, &auth.principal).await?, id).await?))
}

/// The answer of `GET /api/library/releases/{id}` (also used by the bulk snapshot).
pub(crate) async fn edition_page(state: &ApiState, view: &View, id: Id<Release>) -> Result<EditionPage, ApiError> {
    let urls = &view.urls;
    let edition = state.svc().catalog().edition(id).await.map_err(|e| store_err(&e))?;
    let edition = edition.filter(|e| view.hidden.shows(e.rank.hidden)).ok_or(ApiError::NotFound("release"))?;
    let media = state.svc().catalog().edition_media(id, view.hidden).await.map_err(|e| store_err(&e))?;
    Ok(EditionPage {
        edition: edition_dto(state, urls, &edition),
        media: media.into_iter().map(|m| medium_dto(state, urls, m)).collect(),
    })
}

/// One recording: its credit, where it appears, and who did what.
#[utoipa::path(get, path = "/api/library/recordings/{id}", tag = "library", operation_id = "get_recording",
    params(("id" = RecordingUid, Path)),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = RecordingPage), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"), (status = 404, body = ErrorBody)))]
pub async fn recording(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Recording>,
) -> Result<Json<RecordingPage>, ApiError> {
    Ok(Json(recording_page(&state, &View::of(&state, &auth.principal).await?, id).await?))
}

/// The answer of `GET /api/library/recordings/{id}` (also used by the bulk snapshot).
pub(crate) async fn recording_page(
    state: &ApiState,
    view: &View,
    id: Id<Recording>,
) -> Result<RecordingPage, ApiError> {
    let r = state.svc().catalog().recording_detail(id, view.hidden).await.map_err(|e| store_err(&e))?;
    let r = r.ok_or(ApiError::NotFound("recording"))?;
    Ok(RecordingPage {
        hidden: r.hidden,
        id: r.uid,
        title: r.title,
        credit: credit_dto(&r.credit),
        duration_ms: r.duration_ms,
        isrc: r.isrc,
        mbid: r.mbid,
        version: r.version,
        appearances: r
            .appearances
            .into_iter()
            .map(|a| AppearanceDto {
                track: a.track_uid,
                edition: a.release_uid,
                edition_title: a.release_title,
                group: a.group_uid,
                disc: a.disc,
                position: a.position,
                number: a.number,
                title: a.title,
            })
            .collect(),
        roles: r
            .roles
            .into_iter()
            .map(|x| RoleDto {
                artist: x.artist_uid,
                name: x.name,
                role: x.role,
                credited_as: x.credited_as,
                source: x.source,
            })
            .collect(),
    })
}

/// A recording's copies, best first: the format selector. Each streamable copy carries its own
/// signed `stream_url` (`/stream/copies/{id}`).
#[utoipa::path(get, path = "/api/library/recordings/{id}/copies", tag = "library", operation_id = "list_recording_copies",
    params(("id" = RecordingUid, Path)),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = CopyList), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"), (status = 404, body = ErrorBody)))]
pub async fn recording_copies(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Recording>,
) -> Result<Json<CopyList>, ApiError> {
    Ok(Json(copy_list(&state, &View::of(&state, &auth.principal).await?, id).await?))
}

/// The answer of `GET /api/library/recordings/{id}/copies` (also used by the bulk snapshot).
pub(crate) async fn copy_list(state: &ApiState, view: &View, id: Id<Recording>) -> Result<CopyList, ApiError> {
    // A hidden recording reads as absent here too (unless shown), not as one with no copies.
    let shown = state.svc().catalog().recording_detail(id, view.hidden).await.map_err(|e| store_err(&e))?;
    let shown = shown.ok_or(ApiError::NotFound("recording"))?;
    let copies =
        state.svc().catalog().recording_copies(id, view.hidden, Some(view.user)).await.map_err(|e| store_err(&e))?;
    Ok(CopyList { recording: shown.uid, copies: copies.into_iter().map(|c| copy_dto(state, &view.urls, c)).collect() })
}

/// An artist's profile: every spelling of their name, relations to other artists, and albums.
#[utoipa::path(get, path = "/api/library/artists/{id}/profile", tag = "library", operation_id = "get_artist_profile",
    params(("id" = ArtistUid, Path)),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = ArtistProfile), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"), (status = 404, body = ErrorBody)))]
pub async fn artist_profile(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Artist>,
) -> Result<Json<ArtistProfile>, ApiError> {
    Ok(Json(artist_profile_page(&state, &View::of(&state, &auth.principal).await?, id).await?))
}

/// The answer of `GET /api/library/artists/{id}/profile` (also used by the bulk snapshot).
pub(crate) async fn artist_profile_page(
    state: &ApiState,
    view: &View,
    id: Id<Artist>,
) -> Result<ArtistProfile, ApiError> {
    let urls = &view.urls;
    let a = state.svc().catalog().artist_profile(id, view.hidden).await.map_err(|e| store_err(&e))?;
    let a = a.ok_or(ApiError::NotFound("artist"))?;
    Ok(ArtistProfile {
        hidden: a.hidden,
        id: a.uid,
        name: a.name,
        sort_name: a.sort_name,
        kind: a.kind,
        disambiguation: a.disambiguation,
        mbid: a.mbid,
        aliases: a
            .aliases
            .into_iter()
            .map(|x| AliasDto { text: x.text, kind: x.kind, source: x.source, primary: x.primary })
            .collect(),
        relations: a
            .relations
            .into_iter()
            .map(|x| RelationDto {
                kind: x.kind,
                outgoing: x.outgoing,
                artist: x.other_uid,
                name: x.other_name,
                begin: x.begin,
                end: x.end,
                source: x.source,
            })
            .collect(),
        groups: a.groups.iter().map(|g| group_dto(state, urls, g)).collect(),
    })
}
