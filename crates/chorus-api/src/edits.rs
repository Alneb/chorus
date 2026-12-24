//! Manual library edits (docs/design/MANUAL-EDITS.md): `PATCH` on an artist, an edition, an
//! album, a recording, a copy or a genre. Scope `curate`. Each field present is one journal event (undo
//! with `POST /api/history/{event}/undo`), all in one transaction; the answer is the entity's
//! page as its `GET` returns it (a genre has none: its events).

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use chorus_domain::catalog::HiddenRows;
use chorus_domain::entity::{Artist, Copy, Genre, Recording, Release, ReleaseGroup, Track};
use chorus_domain::id::Uid;
use chorus_domain::id::{ArtistUid, CopyUid, GenreUid, Id, RecordingUid, ReleaseGroupUid, ReleaseUid, TrackUid};
use chorus_domain::release::PartialDate;
use chorus_domain::scope::CurateScope;
use chorus_domain::split::NamePart;
use chorus_services::model::{Actor, Edit, GenresFor, HasUid, Relation, Separate, SeparateCopies};
use chorus_wire::catalog::{ArtistProfile, CopyList, EditionPage, RecordingPage, ReleaseGroupPage};
use chorus_wire::curation::EventDto;
use chorus_wire::edits::{
    ArtistEdit, CopyEdit, CreditPartIn, CreditRule, CreditRuleOut, RecordingEdit, ReleaseEdit, ReleaseGroupEdit,
    SplitAlbums, SplitCopies, SplitEditions, SplitTracks, TrackMove,
};
use chorus_wire::genres::GenreEdit;

use crate::catalog::{View, artist_profile_page, copy_list, edition_page, recording_page, release_group_page};
use crate::extract::Json;
use crate::found::Found;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

fn actor(auth: &Authed<CurateScope>) -> Actor {
    Actor::User(auth.principal.user().id)
}

/// Apply the edits in one transaction; refuse an empty body. The event each one made.
async fn apply(state: &ApiState, auth: &Authed<CurateScope>, edits: Vec<Edit>) -> Result<Vec<i64>, ApiError> {
    if edits.is_empty() {
        return Err(ApiError::BadRequest("nothing to change: name at least one field"));
    }
    state.svc().edits().apply(&edits, &actor(auth)).await.map_err(service_err)
}

/// An edition named in a body (a merged-away uuid follows its survivor).
async fn release_row(state: &ApiState, uid: ReleaseUid) -> Result<Id<Release>, ApiError> {
    row(state, uid, "release").await
}

/// Any entity named in a body by uuid (a merged-away uuid follows its survivor).
async fn row<T: HasUid>(state: &ApiState, uid: Uid<T>, what: &'static str) -> Result<Id<T>, ApiError> {
    crate::found::named(state, uid, what).await
}

async fn rows<T: HasUid>(state: &ApiState, uids: Vec<Uid<T>>, what: &'static str) -> Result<Vec<Id<T>>, ApiError> {
    let mut out = Vec::with_capacity(uids.len());
    for uid in uids {
        out.push(row(state, uid, what).await?);
    }
    Ok(out)
}

/// Run one split; the new entity's row id.
async fn separate(state: &ApiState, auth: &Authed<CurateScope>, what: Separate) -> Result<i64, ApiError> {
    let who = actor(auth);
    let (_, into) = state.svc().edits().separate(&what, &who).await.map_err(service_err)?;
    Ok(into)
}

/// `2007`, `2007-10` or `2007-10-29`, exactly (no silent repair of a typo).
fn date(s: &str) -> Result<PartialDate, ApiError> {
    PartialDate::parse(s)
        .filter(|d| d.to_string() == s.trim())
        .ok_or(ApiError::BadRequest("a date is YYYY, YYYY-MM or YYYY-MM-DD"))
}

/// Rename an artist, correct its kind, sort name or disambiguation, or say how it belongs with another.
#[utoipa::path(patch, path = "/api/library/artists/{id}", tag = "curation", operation_id = "edit_artist",
    params(("id" = ArtistUid, Path)), request_body = ArtistEdit,
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = ArtistProfile), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn edit_artist(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Artist>,
    Json(body): Json<ArtistEdit>,
) -> Result<Json<ArtistProfile>, ApiError> {
    let mut edits = Vec::new();
    if let Some(n) = body.name {
        edits.push(Edit::RenameArtist(id, n));
    }
    if let Some(k) = body.kind {
        edits.push(Edit::ArtistKind(id, k));
    }
    if let Some(s) = body.sort_name {
        edits.push(Edit::ArtistSortName(id, s));
    }
    if let Some(d) = body.disambiguation {
        edits.push(Edit::ArtistDisambiguation(id, d));
    }
    if let Some(r) = body.relation {
        let other = row(&state, r.artist, "artist").await?;
        let (from, to) = if r.outgoing { (id, other) } else { (other, id) };
        edits.push(Edit::Relate { about: id, relation: Relation { from, kind: r.kind, to }, holds: r.holds });
    }
    if let Some(g) = body.genres {
        edits.push(Edit::Genres(GenresFor::Artist(id), g));
    }
    apply(&state, &auth, edits).await?;
    Ok(Json(artist_profile_page(&state, &View::of(&state, &auth.principal).await?, id).await?))
}

/// Rename a genre, hide it from everybody or show it again. Answers the event each change made, to undo it by.
/// Two genres are made one like anything else (`POST /api/merges`).
#[utoipa::path(patch, path = "/api/genres/{id}", tag = "curation", operation_id = "edit_genre",
    params(("id" = GenreUid, Path)), request_body = GenreEdit,
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = Vec<EventDto>),
        (status = 400, body = ErrorBody, description = "nothing to change, or the name of another genre that something is of"),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn edit_genre(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Genre>,
    Json(body): Json<GenreEdit>,
) -> Result<Json<Vec<EventDto>>, ApiError> {
    let name = body.name.map(|n| Edit::RenameGenre(id, n));
    let hidden = body.hidden.map(|h| Edit::HideGenre(id, h));
    let mut events = Vec::new();
    for event in apply(&state, &auth, name.into_iter().chain(hidden).collect()).await? {
        events.push(crate::curation::event_by_id(&state, event).await?);
    }
    Ok(Json(events))
}

/// Rename an edition, or correct its date, status, country or barcode.
#[utoipa::path(patch, path = "/api/library/releases/{id}", tag = "curation", operation_id = "edit_release",
    params(("id" = ReleaseUid, Path)), request_body = ReleaseEdit,
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = EditionPage), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn edit_release(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Release>,
    Json(body): Json<ReleaseEdit>,
) -> Result<Json<EditionPage>, ApiError> {
    let mut edits = Vec::new();
    if let Some(t) = body.title {
        edits.push(Edit::RenameRelease(id, t));
    }
    if let Some(d) = body.date {
        edits.push(Edit::ReleaseDate(id, d.as_deref().map(date).transpose()?));
    }
    if let Some(s) = body.status {
        edits.push(Edit::ReleaseStatus(id, s));
    }
    if let Some(c) = body.country {
        edits.push(Edit::ReleaseCountry(id, c));
    }
    if let Some(b) = body.barcode {
        edits.push(Edit::ReleaseBarcode(id, b));
    }
    apply(&state, &auth, edits).await?;
    Ok(Json(edition_page(&state, &View::of(&state, &auth.principal).await?, id).await?))
}

/// Correct an album's primary type or its artist, or pin its default edition.
#[utoipa::path(patch, path = "/api/library/release-groups/{id}", tag = "curation", operation_id = "edit_release_group",
    params(("id" = ReleaseGroupUid, Path)), request_body = ReleaseGroupEdit,
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = ReleaseGroupPage), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn edit_release_group(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<ReleaseGroup>,
    Json(body): Json<ReleaseGroupEdit>,
) -> Result<Json<ReleaseGroupPage>, ApiError> {
    let mut edits: Vec<Edit> = body.primary_type.map(|t| Edit::GroupPrimaryType(id, t)).into_iter().collect();
    if let Some(parts) = body.artists {
        let parts = parts.into_iter().map(|p| NamePart { name: p.name, join: p.join }).collect();
        edits.push(Edit::GroupArtists(id, parts));
    }
    edits.extend(body.genres.map(|g| Edit::Genres(GenresFor::Album(id), g)));
    if let Some(pick) = body.default_edition {
        let release = match pick {
            Some(uid) => Some(release_row(&state, uid).await?),
            None => None,
        };
        edits.push(Edit::PinDefaultEdition(id, release));
    }
    apply(&state, &auth, edits).await?;
    Ok(Json(release_group_page(&state, &View::of(&state, &auth.principal).await?, id).await?))
}

/// Rename a recording, correct its version, or hide it (and let it show again).
#[utoipa::path(patch, path = "/api/library/recordings/{id}", tag = "curation", operation_id = "edit_recording",
    params(("id" = RecordingUid, Path)), request_body = RecordingEdit,
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = RecordingPage, description = "the recording (also when the edit just hid it)"), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn edit_recording(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Recording>,
    Json(body): Json<RecordingEdit>,
) -> Result<Json<RecordingPage>, ApiError> {
    let mut edits = Vec::new();
    if let Some(t) = body.title {
        edits.push(Edit::RenameRecording(id, t));
    }
    if let Some(v) = body.version {
        edits.push(Edit::RecordingVersion(id, v));
    }
    edits.extend(body.genres.map(|g| Edit::Genres(GenresFor::Song(id), g)));
    if let Some(h) = body.hidden {
        edits.push(Edit::HideRecording(id, h));
    }
    apply(&state, &auth, edits).await?;
    // A song just hidden is still answered (a later GET is a 404 unless the curator shows hidden rows).
    let mut view = View::of(&state, &auth.principal).await?;
    if body.hidden == Some(true) {
        view.hidden = HiddenRows::Include;
    }
    Ok(Json(recording_page(&state, &view, id).await?))
}

/// Correct where a copy came from.
#[utoipa::path(patch, path = "/api/library/copies/{id}", tag = "curation", operation_id = "edit_copy",
    params(("id" = CopyUid, Path)), request_body = CopyEdit,
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = CopyList, description = "the copies of the copy's recording"), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn edit_copy(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Copy>,
    Json(body): Json<CopyEdit>,
) -> Result<Json<CopyList>, ApiError> {
    let mut edits: Vec<Edit> = body.provenance.map(|p| Edit::CopyProvenance(id, p)).into_iter().collect();
    edits.extend(body.service.map(|s| Edit::CopyService(id, s)));
    apply(&state, &auth, edits).await?;
    let rec = state.svc().edits().copy_recording(id).await.map_err(service_err)?;
    Ok(Json(copy_list(&state, &View::of(&state, &auth.principal).await?, Id::<Recording>::from_raw(rec)).await?))
}

/// Move a track (with its copies) to a disc of an edition, or reorder it within its own.
#[utoipa::path(post, path = "/api/library/tracks/{id}/move", tag = "curation", operation_id = "move_track",
    params(("id" = TrackUid, Path)), request_body = TrackMove,
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = EditionPage, description = "the edition the track is on now"), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn move_track(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Track>,
    Json(body): Json<TrackMove>,
) -> Result<Json<EditionPage>, ApiError> {
    if body.disc == 0 {
        return Err(ApiError::BadRequest("discs count from 1"));
    }
    let release = release_row(&state, body.release).await?;
    let edit = Edit::MoveTrack { track: id, release, disc: body.disc, position: body.position };
    apply(&state, &auth, vec![edit]).await?;
    Ok(Json(edition_page(&state, &View::of(&state, &auth.principal).await?, release).await?))
}

/// The answer to a split: the page of the recording it made.
async fn new_recording(
    state: &ApiState,
    auth: &Authed<CurateScope>,
    into: i64,
) -> Result<(StatusCode, Json<RecordingPage>), ApiError> {
    let page = recording_page(state, &View::of(state, &auth.principal).await?, Id::from_raw(into)).await?;
    Ok((StatusCode::CREATED, Json(page)))
}

/// Split tracks off a recording that is really two songs: they become a new recording, with
/// their copies and everything that knows those files (plays, pinned playlist entries, copy
/// pins). Likes and ratings stay. Kept apart from now on; undo joins them again.
#[utoipa::path(post, path = "/api/library/recordings/{id}/split", tag = "curation", operation_id = "split_recording",
    params(("id" = RecordingUid, Path)), request_body = SplitTracks,
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 201, body = RecordingPage, description = "the new recording"), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn split_recording(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Recording>,
    Json(body): Json<SplitTracks>,
) -> Result<(StatusCode, Json<RecordingPage>), ApiError> {
    let tracks = rows(&state, body.tracks, "track").await?;
    let into = separate(&state, &auth, Separate::Recording { from: id, tracks }).await?;
    new_recording(&state, &auth, into).await
}

/// Split copies off a recording that play another song, also when they share its track: they become a new
/// recording under the name given, with their plays and what is pinned to them. A file stays on its album, a
/// stream gets a single of its own. Likes and ratings stay. Kept apart from now on; undo joins them again.
#[utoipa::path(post, path = "/api/library/recordings/{id}/copies/split", tag = "curation", operation_id = "split_copies",
    params(("id" = RecordingUid, Path)), request_body = SplitCopies,
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 201, body = RecordingPage, description = "the new recording"), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn split_copies(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Recording>,
    Json(body): Json<SplitCopies>,
) -> Result<(StatusCode, Json<RecordingPage>), ApiError> {
    let copies = rows(&state, body.copies, "copy").await?;
    let artists = body.artists.into_iter().map(|p| NamePart { name: p.name, join: p.join }).collect();
    let what = SeparateCopies { from: id, copies, title: body.title, artists };
    let (_, into) = state.svc().edits().separate_copies(&what, &actor(&auth)).await.map_err(service_err)?;
    new_recording(&state, &auth, into).await
}

/// Split tracks off an edition that is really two: they become a new edition of the same album,
/// on the same discs and places. Kept apart from now on; undo joins them again.
#[utoipa::path(post, path = "/api/library/releases/{id}/split", tag = "curation", operation_id = "split_release",
    params(("id" = ReleaseUid, Path)), request_body = SplitTracks,
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 201, body = EditionPage, description = "the new edition"), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn split_release(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Release>,
    Json(body): Json<SplitTracks>,
) -> Result<(StatusCode, Json<EditionPage>), ApiError> {
    let tracks = rows(&state, body.tracks, "track").await?;
    let into = separate(&state, &auth, Separate::Release { from: id, tracks }).await?;
    let page = edition_page(&state, &View::of(&state, &auth.principal).await?, Id::from_raw(into)).await?;
    Ok((StatusCode::CREATED, Json(page)))
}

/// Split editions off an album that wrongly groups them: they become a new album. Stars and
/// ratings stay on the original. Kept apart from now on; undo joins them again.
#[utoipa::path(post, path = "/api/library/release-groups/{id}/split", tag = "curation", operation_id = "split_release_group",
    params(("id" = ReleaseGroupUid, Path)), request_body = SplitEditions,
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 201, body = ReleaseGroupPage, description = "the new album"), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn split_release_group(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<ReleaseGroup>,
    Json(body): Json<SplitEditions>,
) -> Result<(StatusCode, Json<ReleaseGroupPage>), ApiError> {
    let releases = rows(&state, body.editions, "release").await?;
    let into = separate(&state, &auth, Separate::Group { from: id, releases }).await?;
    let page = release_group_page(&state, &View::of(&state, &auth.principal).await?, Id::from_raw(into)).await?;
    Ok((StatusCode::CREATED, Json(page)))
}

/// Two artists of one name taken for one: these albums go to a new artist of that name. Stars and
/// ratings of the artist stay on the original. Kept apart from now on; undo joins them again.
#[utoipa::path(post, path = "/api/library/artists/{id}/split", tag = "curation", operation_id = "split_artist",
    params(("id" = ArtistUid, Path)), request_body = SplitAlbums,
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 201, body = ArtistProfile, description = "the new artist"), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn split_artist(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Artist>,
    Json(body): Json<SplitAlbums>,
) -> Result<(StatusCode, Json<ArtistProfile>), ApiError> {
    let albums = rows(&state, body.albums, "release_group").await?;
    let into = separate(&state, &auth, Separate::Artist { from: id, albums, about: body.disambiguation }).await?;
    let page = artist_profile_page(&state, &View::of(&state, &auth.principal).await?, Id::from_raw(into)).await?;
    Ok((StatusCode::CREATED, Json(page)))
}

fn rule_dto(text: String, parts: Vec<NamePart>) -> CreditRule {
    CreditRule { text, parts: parts.into_iter().map(|p| CreditPartIn { name: p.name, join: p.join }).collect() }
}

/// Every credit rule, by text.
#[utoipa::path(get, path = "/api/library/credit-rules", tag = "curation", operation_id = "list_credit_rules",
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = Vec<CreditRule>), (status = 403, body = ErrorBody)))]
pub async fn credit_rules(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<CreditRule>>, ApiError> {
    let rows = state.svc().edits().credit_rules().await.map_err(service_err)?;
    Ok(Json(rows.into_iter().map(|r| rule_dto(r.text, r.parts)).collect()))
}

/// Read a printed credit another way: split one name into artists, or join several into one.
/// Applied to every credit printing the text now and on every scan; replaces a rule for the
/// same text; undo the returned event to take it back.
#[utoipa::path(put, path = "/api/library/credit-rules", tag = "curation", operation_id = "put_credit_rule",
    request_body = CreditRule, security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = CreditRuleOut), (status = 400, body = ErrorBody, description = "the parts don't spell the text"), (status = 403, body = ErrorBody)))]
pub async fn put_credit_rule(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<CreditRule>,
) -> Result<Json<CreditRuleOut>, ApiError> {
    let parts: Vec<NamePart> =
        body.parts.iter().map(|p| NamePart { name: p.name.clone(), join: p.join.clone() }).collect();
    let edit = Edit::CreditRule { text: body.text.clone(), parts };
    let who = actor(&auth);
    let event = state.svc().edits().edit(&edit, &who).await.map_err(service_err)?;
    let changed = state.svc().edits().event_credits(event).await.map_err(service_err)?;
    let dto = crate::curation::event_by_id(&state, event).await?;
    Ok(Json(CreditRuleOut { rule: body, event: dto.id, credits_changed: changed }))
}
