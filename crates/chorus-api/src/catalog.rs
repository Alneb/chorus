//! The library as modelled, over the native API (docs/design/API-LIBRARY-MODEL.md): release
//! groups with their editions and the default edition's reason, an edition's media and tracks,
//! a recording with its appearances, roles and copies (the format selector), and an artist's
//! profile. Scope `library`; every `{id}` resolves through [`Found`] (a merged-away uuid is a 308).
//!
//! The old album/track routes ([`crate::library`]) stay unchanged beside these (owner, session 007).
//!
//! **Hidden rows:** every read follows the caller's "show hidden" setting ([`View`],
//! design/SETTINGS.md): off (the default), a hidden row is a 404 here, as in the browse routes.

use std::collections::HashMap;
use std::sync::Arc;

use crate::extract::Json;
use crate::extract::Query;
use axum::extract::State;
use chorus_domain::catalog::{EditionRank, HiddenRows, explain_default};
use chorus_domain::entity::{Artist, Recording, Release, ReleaseGroup};
use chorus_domain::id::{ArtistUid, Id, RecordingUid, ReleaseGroupUid, ReleaseUid};
use chorus_domain::key::NameKey;
use chorus_domain::scope::LibraryScope;
use chorus_services::model::{
    ArtistProfileRow, CopyRow, CreditPartRow, EditionRow, GroupRow, MediumRow, Person, RecordingDetail, VersionHere,
};
use chorus_wire::catalog::{
    AlbumPeopleDto, AliasDto, AppearanceDto, ArtistProfile, CopyDto, CopyList, CreditPartDto, DefaultEditionDto,
    EditionDto, EditionPage, EditionRankDto, EditionTrackDto, MediumDto, OtherVersion, PersonDto, RecordingPage,
    RelatedSong, RelationDto, ReleaseGroupDto, ReleaseGroupPage, RoleDto, SongPeopleDto,
};
use chorus_wire::discover::{RemoteHitDto, VersionDto, VersionList};
use chorus_wire::library::Page;

use crate::found::Found;
use crate::library::{Paging, store_err};
use crate::media::{SignedKind, Urls};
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
        cover_url: g.default_release_uid.and_then(|r| urls.signed(state, SignedKind::Cover, r)),
        hidden: g.hidden,
        owned: g.owned,
        added_at: Some(g.added),
        labels: g.labels.clone(),
    }
}

fn edition_dto(state: &ApiState, urls: &Urls, e: &EditionRow) -> EditionDto {
    let EditionRank { owned_lossless, present_copies, tracks, hidden, owned, .. } = e.rank;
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
        cover_url: urls.signed(state, SignedKind::Cover, e.uid),
        hidden,
        owned,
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
                playable: t.playable,
                explicit: t.explicit,
                streamed: t.streamed,
                also_streams: t.also_streams,
                stream_url: t.playable.then(|| urls.signed(state, SignedKind::Stream, t.uid)).flatten(),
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
        codec_known: c.codec_known,
        explicit: c.explicit,
        lossless: c.lossless,
        bitrate_kbps: c.bitrate_kbps,
        sample_rate: c.sample_rate,
        bit_depth: c.bit_depth,
        channels: c.channels,
        duration_ms: c.duration_ms,
        provenance: c.provenance,
        service: c.service,
        status: c.status,
        segment_start_ms: c.segment.map(|s| s.0),
        segment_end_ms: c.segment.and_then(|s| s.1),
        path: c.path,
        provider: c.provider,
        web_url: c.web_url,
        found_on_track: c.found_on.map(|f| f.0),
        found_on_edition: c.found_on.map(|f| f.1),
        added_at: c.added_at,
        plays_by_default: c.choice.plays,
        pinned: c.choice.pinned,
        pinned_on: c.choice.pinned_on,
        stream_url: c.streamable.then(|| urls.signed(state, SignedKind::CopyStream, c.uid)).flatten(),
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

/// One item of a batch build: the page, or why that entity has none (a 404 on its detail route;
/// the bulk snapshot skips it).
pub(crate) type Built<T> = Result<T, ApiError>;

/// The single answer of a batch build of one id.
fn one<T>(built: Vec<Built<T>>) -> Result<T, ApiError> {
    built.into_iter().next().unwrap_or(Err(ApiError::Internal))
}

/// The answer of `GET /api/library/release-groups/{id}` (also after an edit).
pub(crate) async fn release_group_page(
    state: &ApiState,
    view: &View,
    id: Id<ReleaseGroup>,
) -> Result<ReleaseGroupPage, ApiError> {
    one(release_group_pages(state, view, &[id]).await?)
}

/// The answer of `GET /api/library/releases/{id}` (also after an edit).
pub(crate) async fn edition_page(state: &ApiState, view: &View, id: Id<Release>) -> Result<EditionPage, ApiError> {
    one(edition_pages(state, view, &[id]).await?)
}

/// The answer of `GET /api/library/recordings/{id}` (also after an edit).
pub(crate) async fn recording_page(
    state: &ApiState,
    view: &View,
    id: Id<Recording>,
) -> Result<RecordingPage, ApiError> {
    one(recording_pages(state, view, &[id]).await?)
}

/// The answer of `GET /api/library/recordings/{id}/copies` (also after a pin).
pub(crate) async fn copy_list(state: &ApiState, view: &View, id: Id<Recording>) -> Result<CopyList, ApiError> {
    one(copy_lists(state, view, &[id]).await?)
}

/// The answer of `GET /api/library/artists/{id}/profile` (also after an edit).
pub(crate) async fn artist_profile_page(
    state: &ApiState,
    view: &View,
    id: Id<Artist>,
) -> Result<ArtistProfile, ApiError> {
    one(artist_profile_pages(state, view, &[id]).await?)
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
    let view = View::of(&state, &auth.principal).await?;
    Ok(Json(release_group_page(&state, &view, id).await?))
}

/// The answers of `GET /api/library/release-groups/{id}` for many ids, one per id in order, in a
/// fixed number of queries. The detail route passes one id and the bulk snapshot a page, so the
/// two can't drift.
pub(crate) async fn release_group_pages(
    state: &ApiState,
    view: &View,
    ids: &[Id<ReleaseGroup>],
) -> Result<Vec<Built<ReleaseGroupPage>>, ApiError> {
    let catalog = state.svc().catalog();
    let groups = catalog.release_groups(ids, view.hidden).await.map_err(|e| store_err(&e))?;
    let mut groups: HashMap<_, _> = groups.into_iter().map(|g| (g.id, g)).collect();
    // The rule ranks every edition, hidden ones too; the list shows what the caller may see.
    let mut editions = catalog.groups_editions(ids).await.map_err(|e| store_err(&e))?;
    Ok(ids
        .iter()
        .map(|id| {
            let group = groups.remove(id).ok_or(ApiError::NotFound("release group"))?;
            group_page_of(state, view, &group, &editions.remove(id).unwrap_or_default())
        })
        .collect())
}

fn group_page_of(
    state: &ApiState,
    view: &View,
    group: &GroupRow,
    editions: &[EditionRow],
) -> Result<ReleaseGroupPage, ApiError> {
    let urls = &view.urls;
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
        group: group_dto(state, urls, group),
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
    let view = View::of(&state, &auth.principal).await?;
    Ok(Json(edition_page(&state, &view, id).await?))
}

/// Who took part in an album and its songs, as Discogs' public file says.
#[utoipa::path(get, path = "/api/library/releases/{id}/people", tag = "library", operation_id = "album_people",
    params(("id" = ReleaseUid, Path)),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = AlbumPeopleDto), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"), (status = 404, body = ErrorBody)))]
pub async fn album_people(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Release>,
) -> Result<Json<AlbumPeopleDto>, ApiError> {
    let view = View::of(&state, &auth.principal).await?;
    let catalog = state.svc().catalog();
    let editions = catalog.editions(&[id]).await.map_err(|e| store_err(&e))?;
    if !editions.iter().any(|e| view.hidden.shows(e.rank.hidden)) {
        return Err(ApiError::NotFound("release"));
    }
    let Some(said) = catalog.album_people(id).await.map_err(|e| store_err(&e))? else {
        return Ok(Json(AlbumPeopleDto::default()));
    };
    let artists = said.artists;
    let person = |p: Person| PersonDto {
        artist: artists.get(&NameKey::artist(&p.name)).copied(),
        name: p.name,
        credited_as: p.credited_as,
        role: p.role,
        what: p.what,
    };
    let song = |(recording, people): (_, Vec<Person>)| SongPeopleDto {
        recording,
        people: people.into_iter().map(person).collect(),
    };
    let mut songs: Vec<SongPeopleDto> = said.songs.into_iter().map(song).collect();
    songs.sort_by_key(|s| s.recording);
    Ok(Json(AlbumPeopleDto {
        discogs: Some(said.edition),
        album: said.people.into_iter().map(person).collect(),
        songs,
    }))
}

/// The answers of `GET /api/library/releases/{id}` for many ids (see [`release_group_pages`]).
pub(crate) async fn edition_pages(
    state: &ApiState,
    view: &View,
    ids: &[Id<Release>],
) -> Result<Vec<Built<EditionPage>>, ApiError> {
    let catalog = state.svc().catalog();
    let editions = catalog.editions(ids).await.map_err(|e| store_err(&e))?;
    let mut editions: HashMap<_, _> =
        editions.into_iter().filter(|e| view.hidden.shows(e.rank.hidden)).map(|e| (e.id, e)).collect();
    let shown: Vec<_> = ids.iter().copied().filter(|id| editions.contains_key(id)).collect();
    let mut media = catalog.editions_media(&shown, view.hidden).await.map_err(|e| store_err(&e))?;
    Ok(ids
        .iter()
        .map(|id| {
            let edition = editions.remove(id).ok_or(ApiError::NotFound("release"))?;
            Ok(EditionPage {
                edition: edition_dto(state, &view.urls, &edition),
                media: media
                    .remove(id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|m| medium_dto(state, &view.urls, m))
                    .collect(),
            })
        })
        .collect())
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
    let view = View::of(&state, &auth.principal).await?;
    Ok(Json(recording_page(&state, &view, id).await?))
}

/// The answers of `GET /api/library/recordings/{id}` for many ids (see [`release_group_pages`]).
pub(crate) async fn recording_pages(
    state: &ApiState,
    view: &View,
    ids: &[Id<Recording>],
) -> Result<Vec<Built<RecordingPage>>, ApiError> {
    let details = state.svc().catalog().recording_details(ids, view.hidden).await.map_err(|e| store_err(&e))?;
    let mut details: HashMap<_, _> = details.into_iter().map(|r| (r.id, r)).collect();
    Ok(ids.iter().map(|id| details.remove(id).map(recording_page_of).ok_or(ApiError::NotFound("recording"))).collect())
}

fn recording_page_of(r: RecordingDetail) -> RecordingPage {
    RecordingPage {
        hidden: r.hidden,
        owned: r.owned,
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
                what: x.what,
                source: x.source,
            })
            .collect(),
        versions: r.versions.into_iter().map(other_version).collect(),
        related: r
            .related
            .into_iter()
            .map(|x| RelatedSong { tie: x.tie, outgoing: x.outgoing, song: other_version(x.song) })
            .collect(),
        medley_songs: r.medley_songs.into_iter().map(other_version).collect(),
        medleys: r.medleys.into_iter().map(other_version).collect(),
    }
}

fn other_version(v: VersionHere) -> OtherVersion {
    OtherVersion {
        id: v.uid,
        title: v.title,
        version: v.version,
        duration_ms: v.duration_ms,
        owned: v.owned,
        is_song: v.is_song,
        track: v.track,
        album: v.album,
    }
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
    let view = View::of(&state, &auth.principal).await?;
    Ok(Json(copy_list(&state, &view, id).await?))
}

/// The other versions of a song the stream providers have: concerts, remixes and uploads included,
/// also when a file of it is here. Those already among its copies are left out.
#[utoipa::path(get, path = "/api/library/recordings/{id}/versions", tag = "library", operation_id = "list_recording_versions",
    params(("id" = RecordingUid, Path)),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = VersionList), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"), (status = 404, body = ErrorBody)))]
pub async fn recording_versions(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Recording>,
) -> Result<Json<VersionList>, ApiError> {
    let found = crate::whole::whole(&state).versions(id).await.map_err(crate::service_call::service_err)?;
    let now = chorus_domain::time::UnixMs(crate::now_ms());
    let versions = found
        .hits
        .into_iter()
        .map(|v| {
            let hit = crate::discover::hit_dto(&v.hit, &state.key, now);
            VersionDto { hit: RemoteHitDto { title: v.title, artists: v.artists, ..hit }, kin: v.kin }
        })
        .collect();
    let why = if found.silent.is_empty() { None } else { state.discover.silence() };
    Ok(Json(VersionList { versions, silent: found.silent, why }))
}

/// The answers of `GET /api/library/recordings/{id}/copies` for many ids (see
/// [`release_group_pages`]).
pub(crate) async fn copy_lists(
    state: &ApiState,
    view: &View,
    ids: &[Id<Recording>],
) -> Result<Vec<Built<CopyList>>, ApiError> {
    let catalog = state.svc().catalog();
    // A hidden recording reads as absent here too (unless shown), not as one with no copies.
    let mut shown = catalog.recordings_shown(ids, view.hidden).await.map_err(|e| store_err(&e))?;
    let present: Vec<_> = ids.iter().copied().filter(|id| shown.contains_key(id)).collect();
    let mut copies =
        catalog.recordings_copies(&present, view.hidden, Some(view.user)).await.map_err(|e| store_err(&e))?;
    Ok(ids
        .iter()
        .map(|id| {
            let recording = shown.remove(id).ok_or(ApiError::NotFound("recording"))?;
            let copies = copies.remove(id).unwrap_or_default();
            Ok(CopyList { recording, copies: copies.into_iter().map(|c| copy_dto(state, &view.urls, c)).collect() })
        })
        .collect())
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
    let view = View::of(&state, &auth.principal).await?;
    Ok(Json(artist_profile_page(&state, &view, id).await?))
}

/// The answers of `GET /api/library/artists/{id}/profile` for many ids (see
/// [`release_group_pages`]).
pub(crate) async fn artist_profile_pages(
    state: &ApiState,
    view: &View,
    ids: &[Id<Artist>],
) -> Result<Vec<Built<ArtistProfile>>, ApiError> {
    let profiles = state.svc().catalog().artist_profiles(ids, view.hidden).await.map_err(|e| store_err(&e))?;
    let mut profiles: HashMap<_, _> = profiles.into_iter().map(|a| (a.id, a)).collect();
    Ok(ids
        .iter()
        .map(|id| profiles.remove(id).map(|a| profile_of(state, view, a)).ok_or(ApiError::NotFound("artist")))
        .collect())
}

fn profile_of(state: &ApiState, view: &View, a: ArtistProfileRow) -> ArtistProfile {
    ArtistProfile {
        hidden: a.hidden,
        owned: a.owned,
        id: a.uid,
        name: a.name,
        sort_name: a.sort_name,
        kind: a.kind,
        disambiguation: a.disambiguation,
        mbid: a.mbid,
        genres: a.genres,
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
        groups: a.groups.iter().map(|g| group_dto(state, &view.urls, g)).collect(),
    }
}
