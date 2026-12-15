//! The sources explorer over the native API (docs/design/METADATA.md §11): what every source says
//! about an artist, album, edition or recording, its links to the sources' records, and a
//! person's corrections. Reading is scope `library`; linking and unlinking change library-wide
//! facts, so they need `curate`.
//!
//! A source's own record and the on-demand lookup need the sources `chorusd` wired
//! ([`crate::ports::Ports::metadata`]); without them they answer 409.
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
use chorus_services::metadata::explore::{EntityKind, Explored, RecordKind, RecordRef, field_of};
use chorus_services::metadata::{Facts, Heard, Judged, LookedUp, Metadata, MetadataError, Query, Record};
use chorus_services::model::{Actor, Resolved};
use chorus_wire::metadata::{
    CandidateDto, ClaimDto, EntitySources, FactsDto, FieldSources, LookupIn, LookupOut, QueryIn, RecordDto,
    RecordRefDto, RelatedDto, SourceLinkDto, SourceLinkIn, SourceLinkOut, SourceStatus, StatedDto, UseClaimIn,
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
#[utoipa::path(post, path = "/api/metadata/{kind}/{id}/links", tag = "curation", operation_id = "link_entity_source", request_body = SourceLinkIn,
    params(("kind" = TargetKind, Path), ("id" = String, Path, description = "the uuid of a recording, release group, release or artist")),
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = SourceLinkOut), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"),
        (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn link_entity_source(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    uri: Uri,
    Path((kind, id)): Path<(TargetKind, String)>,
    Json(body): Json<SourceLinkIn>,
) -> Result<Json<SourceLinkOut>, ApiError> {
    let (entity, row) = entity_of(&state, &uri, kind, &id).await?;
    let record = record_of(&body.record)?;
    let done = state.svc().sources().link(entity, row, record, &actor(&auth)).await.map_err(service_err)?;
    Ok(Json(SourceLinkOut { changed: count(done.added), taken: count(done.taken) }))
}

/// "This match is wrong": lift the entity's links to `source` and keep them from coming back
/// (an album's links go together); with no link, refuse the candidates waiting in the review
/// inbox. `changed` counts the decisions this made.
#[utoipa::path(delete, path = "/api/metadata/{kind}/{id}/links/{source}", tag = "curation", operation_id = "unlink_entity_source",
    params(("kind" = TargetKind, Path), ("id" = String, Path, description = "the uuid of a recording, release group, release or artist"), ("source" = Source, Path)),
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = SourceLinkOut), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"),
        (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn unlink_entity_source(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    uri: Uri,
    Path((kind, id, source)): Path<(TargetKind, String, Source)>,
) -> Result<Json<SourceLinkOut>, ApiError> {
    let (entity, row) = entity_of(&state, &uri, kind, &id).await?;
    let events = state.svc().sources().unlink(entity, row, source, &actor(&auth)).await.map_err(service_err)?;
    Ok(Json(SourceLinkOut { changed: count(events.len()), taken: 0 }))
}

/// "Use this value": the field takes what the source says now, as a manual edit (it holds over
/// rescans; undo it in the history like any edit). The answer is the entity's sources afterwards.
#[utoipa::path(post, path = "/api/metadata/{kind}/{id}/fields/{field}/use", tag = "curation", operation_id = "use_entity_claim",
    request_body = UseClaimIn,
    params(("kind" = TargetKind, Path), ("id" = String, Path, description = "the uuid of a recording, release group, release or artist"),
        ("field" = String, Path, description = "a field's stored name, as the sources view gives it")),
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = EntitySources), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"),
        (status = 400, body = ErrorBody, description = "no such field; it has no manual edit; the value does not fit it"),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody, description = "no current claim of that source says that")))]
pub async fn use_entity_claim(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    uri: Uri,
    Path((kind, id, field)): Path<(TargetKind, String, String)>,
    Json(body): Json<UseClaimIn>,
) -> Result<Json<EntitySources>, ApiError> {
    let (entity, row) = entity_of(&state, &uri, kind, &id).await?;
    let field = field_of(entity, &field).ok_or(ApiError::BadRequest("no such field on this kind"))?;
    let sources = state.svc().sources();
    sources.use_claim((entity, row), field, body.source, &body.value, &actor(&auth)).await.map_err(service_err)?;
    Ok(Json(sources_dto(kind, id, sources.of(entity, row).await.map_err(service_err)?)))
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

/// A source's own record, normalised for display: the kept copy while it is fresh (30 days),
/// else asked for now (MusicBrainz follows its merges: the answer may name another id).
#[utoipa::path(get, path = "/api/metadata/records/{source}/{kind}/{external_id}", tag = "library", operation_id = "metadata_record",
    params(("source" = Source, Path), ("kind" = String, Path, description = "`artist`, `release_group`, `release`, `recording` or `track`"),
        ("external_id" = String, Path, description = "the source's own id")),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = RecordDto), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "the source is off on this server"),
        (status = 502, body = ErrorBody, description = "the source could not answer now")))]
pub async fn metadata_record(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Path((source, kind, external_id)): Path<(Source, String, String)>,
) -> Result<Json<RecordDto>, ApiError> {
    let record = record_of(&RecordRefDto { source, kind, external_id })?;
    let found = metadata(&state)?.record(&record).await.map_err(metadata_err)?;
    found.map(|r| Json(record_view(&r))).ok_or(ApiError::NotFound("record"))
}

/// Ask one source now, about one of our editions (asked as the background matching asks, every
/// candidate judged against it) or about what a person typed. Nothing is linked: link a candidate
/// with `link_entity_source`. The question goes out to the source (MusicBrainz: titles, artists,
/// barcodes, ISRCs; AcoustID: one song's audio fingerprint), at its rate limit.
#[utoipa::path(post, path = "/api/metadata/lookup", tag = "library", operation_id = "metadata_lookup", request_body = LookupIn,
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = LookupOut), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "the source is off on this server"),
        (status = 502, body = ErrorBody, description = "the source could not answer now")))]
pub async fn metadata_lookup(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<LookupIn>,
) -> Result<Json<LookupOut>, ApiError> {
    let metadata = metadata(&state)?;
    let looked = match (body.release, body.recording, &body.query) {
        (None, Some(uid), None) => {
            let recording = match crate::found::resolve(&state, uid).await? {
                Resolved::Live(id) | Resolved::Moved { id, .. } => id,
                Resolved::Unknown => return Err(ApiError::NotFound("recording")),
            };
            let heard = metadata.identify(recording, body.source).await.map_err(metadata_err)?;
            let candidates = heard.iter().map(heard_view).collect();
            return Ok(Json(LookupOut { source: body.source, decision: None, candidates }));
        }
        (Some(uid), None, None) => {
            let release = match crate::found::resolve(&state, uid).await? {
                Resolved::Live(id) | Resolved::Moved { id, .. } => id.raw(),
                Resolved::Unknown => return Err(ApiError::NotFound("release")),
            };
            metadata.lookup_release(release, body.source).await
        }
        (None, None, Some(q)) => {
            let limit = body.limit.map_or(10, |l| l.clamp(1, 25)) as usize;
            metadata.lookup_query(body.source, &query_of(q)?, limit).await
        }
        _ => return Err(ApiError::BadRequest("name one of a release, a recording and a query")),
    };
    Ok(Json(lookup_view(body.source, &looked.map_err(metadata_err)?)))
}

fn metadata(state: &ApiState) -> Result<&Metadata, ApiError> {
    state.ports.metadata.as_ref().ok_or_else(|| ApiError::Conflict("no metadata source is on on this server".into()))
}

fn metadata_err(e: MetadataError) -> ApiError {
    match e {
        MetadataError::Off(source) => ApiError::Conflict(format!("the source {source} is off on this server")),
        MetadataError::NotFound(what) => ApiError::NotFound(what),
        MetadataError::Source(e) => ApiError::Upstream(e.message),
        MetadataError::Hearing(e) => ApiError::Conflict(e.to_string()),
        MetadataError::Store(e) => crate::service_call::internal("a metadata read")(&e),
    }
}

fn query_of(q: &QueryIn) -> Result<Query, ApiError> {
    let kind = RecordKind::parse(&q.kind).ok_or(ApiError::BadRequest("unknown record kind"))?;
    let some = |v: &Option<String>| v.as_deref().map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned);
    let artist = some(&q.artist);
    let facts = Facts {
        title: some(&q.title),
        credit: artist.clone(),
        artists: artist.into_iter().collect(),
        barcode: some(&q.barcode),
        isrcs: some(&q.isrc).map(|i| i.to_uppercase()).into_iter().collect(),
        ..Facts::default()
    };
    if facts.title.is_none() && facts.barcode.is_none() && facts.isrcs.is_empty() {
        return Err(ApiError::BadRequest("a query needs a title, a barcode or an ISRC"));
    }
    Ok(Query { kind, facts, tracks: Vec::new(), partial: false })
}

fn lookup_view(source: Source, looked: &LookedUp) -> LookupOut {
    let candidates = looked.candidates.iter().map(|(r, j)| candidate_view(r, j.as_ref())).collect();
    LookupOut { source, decision: looked.decision.map(str::to_owned), candidates }
}

fn candidate_view(record: &Record, judged: Option<&Judged>) -> CandidateDto {
    let verdict = judged.map(|j| match j.judgement.verdict {
        chorus_domain::identity::Verdict::Merge { .. } => "merge",
        chorus_domain::identity::Verdict::Review { .. } => "review",
        chorus_domain::identity::Verdict::Distinct => "distinct",
    });
    CandidateDto {
        record: record_view(record),
        verdict: verdict.map(str::to_owned),
        confidence: judged.map(|j| j.judgement.confidence()),
        why: judged.map(|j| j.judgement.why.text().to_owned()),
        tracks_agreeing: judged.map(|j| count(j.alignment.agreeing())),
        tracks_compared: judged.map(|j| count(j.alignment.ours)),
    }
}

/// A recording that sounds like ours. No verdict: a score isn't identity, a person decides.
fn heard_view(h: &Heard) -> CandidateDto {
    CandidateDto {
        record: record_view(&h.record),
        verdict: None,
        confidence: Some(h.score),
        why: Some(format!("the audio matches {:.0} %", h.score * 100.0)),
        tracks_agreeing: None,
        tracks_compared: None,
    }
}

fn record_view(r: &Record) -> RecordDto {
    RecordDto {
        record: record_dto(&r.reference),
        facts: facts_view(&r.facts),
        tracks: r.tracks.iter().map(facts_view).collect(),
        stated: r
            .stated
            .iter()
            .map(|s| StatedDto {
                entity: s.field.entity().as_str().to_owned(),
                field: s.field.name().to_owned(),
                value: s.value.clone(),
            })
            .collect(),
        related: r
            .related
            .iter()
            .map(|x| RelatedDto {
                relation: x.relation.as_str().to_owned(),
                record: record_dto(&x.reference),
                name: x.name.clone(),
                credited_as: x.credited_as.clone(),
            })
            .collect(),
        url: url_of(&r.reference),
    }
}

fn facts_view(f: &Facts) -> FactsDto {
    FactsDto {
        title: f.title.clone(),
        credit: f.credit.clone(),
        artists: f.artists.clone(),
        release_title: f.release_title.clone(),
        mbid: f.mbid.clone(),
        isrcs: f.isrcs.clone(),
        barcode: f.barcode.clone(),
        length_ms: f.length.map(|l| l.ms),
        date: f.date.map(|d| d.to_string()),
        disc: f.disc,
        track_position: f.track_position,
        track_count: f.track_count,
    }
}

/// The record on the source's own site.
fn url_of(r: &RecordRef) -> Option<String> {
    let id = r.external_id();
    match (r.source, r.kind) {
        (Source::MusicBrainz, kind) => {
            Some(format!("https://musicbrainz.org/{}/{id}", kind.as_str().replace('_', "-")))
        }
        (Source::Wikidata, _) => Some(format!("https://www.wikidata.org/wiki/{id}")),
        (Source::Catalogue | Source::Spotify, RecordKind::Release | RecordKind::Album) => {
            Some(format!("https://open.spotify.com/album/{id}"))
        }
        (Source::Catalogue | Source::Spotify, RecordKind::Recording | RecordKind::Track) => {
            Some(format!("https://open.spotify.com/track/{id}"))
        }
        (Source::Catalogue | Source::Spotify, RecordKind::Artist) => {
            Some(format!("https://open.spotify.com/artist/{id}"))
        }
        _ => None,
    }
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

pub(crate) fn record_dto(r: &RecordRef) -> RecordRefDto {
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
