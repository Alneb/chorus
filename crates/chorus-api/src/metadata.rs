//! The sources explorer over the native API (docs/design/METADATA.md §11): what every source says
//! about an artist, album, edition or recording, its links to the sources' records, and a
//! person's corrections. Reading is scope `library`; linking and unlinking change library-wide
//! facts, so they need `curate`.
//!
//! Paths are `/api/metadata/{kind}/{id}/…` with the ratings' kinds (`recording`, `release_group`,
//! `release`, `artist`) rather than §11's `/api/library/{kind}/…`, whose segment would overlap
//! the library's own routes.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::Uri;
use chorus_domain::entity::{Artist, Recording, Release, ReleaseGroup};
use chorus_domain::rating::TargetKind;
use chorus_domain::scope::{CurateScope, LibraryScope};
use chorus_domain::source::Source;
use chorus_services::metadata::explore::{EntityKind, Explored, RecordKind, RecordRef};
use chorus_services::model::Actor;
use chorus_wire::metadata::{
    ClaimDto, EntitySources, FieldSources, LinkIn, LinkOut, RecordRefDto, SourceLinkDto, SourceStatus,
};

use crate::extract::Json;
use crate::found::follow;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// Every field some source spoke about, each with the shown value's source and every claim, and
/// the entity's links to the sources' records.
#[utoipa::path(get, path = "/api/metadata/{kind}/{id}/sources", tag = "library", operation_id = "entity_sources",
    params(("kind" = TargetKind, Path), ("id" = String, Path, description = "the uuid of a recording, release group, release or artist")),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = EntitySources), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"),
        (status = 400, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn entity_sources(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    uri: Uri,
    Path((kind, id)): Path<(TargetKind, String)>,
) -> Result<Json<EntitySources>, ApiError> {
    let (entity, row) = entity_of(&state, &uri, kind, &id).await?;
    let explored = state.svc().sources().of(entity, row).await.map_err(service_err)?;
    Ok(Json(sources_dto(kind, id, explored)))
}

/// Link the entity to a source's record by hand: one journaled, undoable decision. A pair refused
/// before is linked again (a person may). Linking to a MusicBrainz record also fills the entity's
/// empty MBID.
#[utoipa::path(post, path = "/api/metadata/{kind}/{id}/links", tag = "curation", operation_id = "link_entity_source", request_body = LinkIn,
    params(("kind" = TargetKind, Path), ("id" = String, Path, description = "the uuid of a recording, release group, release or artist")),
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = LinkOut), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"),
        (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn link_entity_source(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    uri: Uri,
    Path((kind, id)): Path<(TargetKind, String)>,
    Json(body): Json<LinkIn>,
) -> Result<Json<LinkOut>, ApiError> {
    let (entity, row) = entity_of(&state, &uri, kind, &id).await?;
    let record = record_of(&body.record)?;
    let done = state.svc().sources().link(entity, row, record, &actor(&auth)).await.map_err(service_err)?;
    Ok(Json(LinkOut { changed: count(done.added), taken: count(done.taken) }))
}

/// "This match is wrong": lift the entity's links to `source` and keep them from coming back
/// (an album's links go together); with no link, refuse the candidates waiting in the review
/// inbox. `changed` counts the decisions this made.
#[utoipa::path(delete, path = "/api/metadata/{kind}/{id}/links/{source}", tag = "curation", operation_id = "unlink_entity_source",
    params(("kind" = TargetKind, Path), ("id" = String, Path, description = "the uuid of a recording, release group, release or artist"), ("source" = Source, Path)),
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = LinkOut), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"),
        (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn unlink_entity_source(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    uri: Uri,
    Path((kind, id, source)): Path<(TargetKind, String, Source)>,
) -> Result<Json<LinkOut>, ApiError> {
    let (entity, row) = entity_of(&state, &uri, kind, &id).await?;
    let events = state.svc().sources().unlink(entity, row, source, &actor(&auth)).await.map_err(service_err)?;
    Ok(Json(LinkOut { changed: count(events.len()), taken: 0 }))
}

/// Every source that has said something or is on: claims, links, kept records, open reviews.
#[utoipa::path(get, path = "/api/metadata/sources", tag = "library", operation_id = "metadata_sources",
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = [SourceStatus]), (status = 401, body = ErrorBody)))]
pub async fn metadata_sources(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<SourceStatus>>, ApiError> {
    let status = state.svc().sources().status().await.map_err(service_err)?;
    let on = state.ports.metadata.as_ref().map(chorus_services::metadata::Metadata::on).unwrap_or_default();
    let mut by: HashMap<Source, SourceStatus> = HashMap::new();
    let blank = |source| SourceStatus {
        source,
        on: is_on(source, &on),
        claims: 0,
        superseded_claims: 0,
        linked: 0,
        refused: 0,
        records: 0,
        open_reviews: 0,
    };
    for c in status.claims {
        let s = by.entry(c.source).or_insert_with(|| blank(c.source));
        (s.claims, s.superseded_claims) = (c.current, c.superseded);
    }
    for l in status.links {
        let s = by.entry(l.source).or_insert_with(|| blank(l.source));
        (s.linked, s.refused, s.records, s.open_reviews) = (l.linked, l.blocked, l.records, l.reviews);
    }
    for &source in &on {
        by.entry(source).or_insert_with(|| blank(source));
    }
    let mut list: Vec<SourceStatus> = by.into_values().collect();
    list.sort_by_key(|s| s.source);
    Ok(Json(list))
}

fn actor(auth: &Authed<CurateScope>) -> Actor {
    Actor::User(auth.principal.user().id)
}

/// Files and people need no wiring; the others are on when `chorusd` plugged them in.
fn is_on(source: Source, wired: &[Source]) -> bool {
    matches!(source, Source::User | Source::FileTag | Source::FilePath | Source::Sidecar | Source::Audio)
        || wired.contains(&source)
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The live row `{kind}/{id}` names (a 308 for a merged-away id, as everywhere).
async fn entity_of(state: &ApiState, uri: &Uri, kind: TargetKind, id: &str) -> Result<(EntityKind, i64), ApiError> {
    Ok(match kind {
        TargetKind::Recording => (EntityKind::Recording, follow::<Recording>(state, uri, id).await?.raw()),
        TargetKind::ReleaseGroup => (EntityKind::ReleaseGroup, follow::<ReleaseGroup>(state, uri, id).await?.raw()),
        TargetKind::Release => (EntityKind::Release, follow::<Release>(state, uri, id).await?.raw()),
        TargetKind::Artist => (EntityKind::Artist, follow::<Artist>(state, uri, id).await?.raw()),
    })
}

fn record_of(r: &RecordRefDto) -> Result<RecordRef, ApiError> {
    let kind = RecordKind::parse(&r.kind).ok_or(ApiError::BadRequest("unknown record kind"))?;
    RecordRef::new(r.source, kind, r.external_id.trim()).map_err(|_| ApiError::BadRequest("the record id is blank"))
}

fn record_dto(r: &RecordRef) -> RecordRefDto {
    RecordRefDto { source: r.source, kind: r.kind.as_str().to_owned(), external_id: r.external_id().to_owned() }
}

fn sources_dto(kind: TargetKind, id: String, e: Explored) -> EntitySources {
    let fields = e
        .fields
        .into_iter()
        .map(|f| FieldSources {
            field: f.field.name().to_owned(),
            policy: f.policy.as_str().to_owned(),
            shown_from: f.shown_from,
            disagreement: f.disagreement,
            claims: f
                .claims
                .iter()
                .map(|c| ClaimDto {
                    value: c.value.clone(),
                    source: c.source,
                    record: c.record.as_ref().map(record_dto),
                    confidence: c.confidence.get(),
                    observed_at: c.observed_at,
                    superseded_at: c.superseded_at,
                })
                .collect(),
        })
        .collect();
    let links = e
        .links
        .iter()
        .map(|l| SourceLinkDto {
            record: record_dto(&l.link.record),
            method: l.link.method.as_str().to_owned(),
            confidence: l.link.confidence,
            blocked: l.blocked,
        })
        .collect();
    EntitySources { kind, id, fields, links }
}
