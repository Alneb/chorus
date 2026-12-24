//! Curation over the native API (design/API-CURATION.md): the review inbox, the journal and its
//! undo, merges by hand and library scans, all scope `curate` (admins, and users an admin granted
//! it to); plus the library stats (`library`) and the admin views (`admin`): background jobs and
//! granting `curate`.
//!
//! Every change here is library-wide and lands in the journal as an event with the caller as
//! its actor, so it can be undone (`POST /api/history/{event}/undo`).

use std::sync::Arc;

use crate::extract::Json;
use crate::extract::{Path, Query};
use axum::extract::State;
use axum::http::StatusCode;
use chorus_auth::ServerKey;
use chorus_domain::curation::{ActorKind, EventKind, LibraryEntity, ReviewKind, ReviewState};
use chorus_domain::entity::{Artist, Event, Genre, Recording, Release, ReleaseGroup, Review};
use chorus_domain::id::{EventUid, Id, ReviewUid, Uid, UserId};
use chorus_domain::identity::Evidence;
use chorus_domain::scope::{AdminScope, CurateScope, LibraryScope};
use chorus_services::discover::cover::record_path;
use chorus_services::model::{
    Actor, Decision, EventFilter, EventRow, HasUid, LinkCandidate, MergeKind, ReviewFilter, ReviewRow,
};
use chorus_wire::curation::{
    BatchDecided, CodecCount, CuratorDto, Decide, DecideBatch, Decided, EventDto, EventPage, IdentifySummary,
    JobsStatus, LibraryRef, LibraryStats, MbLookups, MergeRequest, OutboxCountDto, ProposalDto, ReviewDto, ReviewPage,
    ScanReportDto, ScanStatus, SetCurator, SideDto, SideFacts,
};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::found::{Found, live};
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

fn me(auth: &Authed<CurateScope>) -> UserId {
    auth.principal.user().id
}

/// A uuid the store holds as text, as a typed reference of `entity`'s kind.
fn library_ref(entity: LibraryEntity, uuid: &str) -> Option<LibraryRef> {
    Some(match entity {
        LibraryEntity::Artist => LibraryRef::Artist(Uid::parse(uuid).ok()?),
        LibraryEntity::ReleaseGroup => LibraryRef::ReleaseGroup(Uid::parse(uuid).ok()?),
        LibraryEntity::Release => LibraryRef::Release(Uid::parse(uuid).ok()?),
        LibraryEntity::Recording => LibraryRef::Recording(Uid::parse(uuid).ok()?),
        LibraryEntity::Genre => LibraryRef::Genre(Uid::parse(uuid).ok()?),
    })
}

/// The live row a reference names today (following merges), as the store's merge kind.
async fn merge_target(state: &ApiState, r: LibraryRef) -> Result<(MergeKind, i64), ApiError> {
    async fn row<T: HasUid>(state: &ApiState, uid: Uid<T>) -> Result<i64, ApiError> {
        Ok(live(state, uid).await?.raw())
    }
    Ok(match r {
        LibraryRef::Recording(u) => (MergeKind::Recording, row::<Recording>(state, u).await?),
        LibraryRef::Release(u) => (MergeKind::Release, row::<Release>(state, u).await?),
        LibraryRef::ReleaseGroup(u) => (MergeKind::ReleaseGroup, row::<ReleaseGroup>(state, u).await?),
        LibraryRef::Artist(u) => (MergeKind::Artist, row::<Artist>(state, u).await?),
        LibraryRef::Genre(u) => (MergeKind::Genre, row::<Genre>(state, u).await?),
    })
}

// ───────────────────────────── the review inbox ─────────────────────────────

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ReviewQuery {
    pub kind: Option<ReviewKind>,
    /// Only items in this state (default: all, open first).
    pub state: Option<ReviewState>,
    /// At most this many (default 50, at most 500).
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

fn proposal_dto(key: &ServerKey, c: &LinkCandidate) -> ProposalDto {
    let said = |k: &str| c.shown[k].as_str().map(str::to_owned);
    ProposalDto {
        record: crate::metadata::record_dto(&c.record),
        title: said("title"),
        artist: said("artist"),
        date: said("date"),
        country: said("country"),
        format: said("format"),
        tracks: c.shown["tracks"].as_u64().and_then(|n| u32::try_from(n).ok()),
        url: said("url"),
        cover_url: record_path(key, &c.record),
        confidence: c.confidence,
    }
}

async fn review_dto(state: &ApiState, row: ReviewRow) -> Result<ReviewDto, ApiError> {
    let mut sides = Vec::new();
    if let Some(entity) = row.kind.subject() {
        for subject in &row.subjects {
            let Some(subject_ref) = library_ref(entity, subject) else { continue };
            let now = state.svc().curation().review_side(entity, subject).await.map_err(service_err)?;
            sides.push(SideDto {
                subject: subject_ref,
                now: now.and_then(|f| {
                    Some(SideFacts {
                        id: library_ref(entity, &f.holder)?,
                        title: f.title,
                        artist: f.artist,
                        year: f.year,
                        duration_ms: f.duration_ms,
                        albums: f.albums,
                        count: f.count,
                        version: f.version,
                        codecs: f.codecs,
                        folder: f.folder,
                        provider: f.provider,
                        code: f.code,
                        mbid: f.mbid,
                    })
                }),
            });
        }
    }
    Ok(ReviewDto {
        id: row.uid,
        kind: row.kind,
        state: row.state,
        sides,
        candidates: row.candidates.iter().map(|c| proposal_dto(&state.key, c)).collect(),
        writes: row.writes.map(|w| w.tags).unwrap_or_default(),
        evidence: row.evidence,
        confidence: row.confidence,
        scorer: row.scorer,
        created_at: row.created_at,
        decided_at: row.decided_at,
        event: row.event,
        decidable: row.state == ReviewState::Open && chorus_services::curation::decidable(row.kind),
    })
}

/// The review inbox: open items first, oldest first, each with its evidence, confidence and both
/// sides as they are today.
#[utoipa::path(get, path = "/api/reviews", tag = "curation", operation_id = "list_reviews", params(ReviewQuery),
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = ReviewPage), (status = 403, body = ErrorBody)))]
pub async fn reviews(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<ReviewQuery>,
) -> Result<Json<ReviewPage>, ApiError> {
    let filter = ReviewFilter {
        kind: q.kind,
        state: q.state,
        limit: q.limit.unwrap_or(50).min(500),
        offset: q.offset.unwrap_or(0),
    };
    let (rows, total) = state.svc().curation().reviews(filter).await.map_err(service_err)?;
    let open = state.svc().curation().open_reviews().await.map_err(service_err)?;
    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        items.push(review_dto(&state, row).await?);
    }
    Ok(Json(ReviewPage { items, total, open }))
}

/// One review item.
#[utoipa::path(get, path = "/api/reviews/{id}", tag = "curation", operation_id = "get_review",
    params(("id" = ReviewUid, Path)), security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = ReviewDto), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn review(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Review>,
) -> Result<Json<ReviewDto>, ApiError> {
    let row = state.svc().curation().review(id).await.map_err(service_err)?.ok_or(ApiError::NotFound("review"))?;
    Ok(Json(review_dto(&state, row).await?))
}

/// Decide items in one transaction as `user` (all or none); each answer, and the event it made.
async fn decide_all(
    state: &ApiState,
    items: &[((Id<Review>, ReviewUid), chorus_domain::curation::Verdict)],
    user: UserId,
) -> Result<Vec<(Decided, Option<i64>)>, ApiError> {
    let rows: Vec<_> = items.iter().map(|&((id, _), verdict)| (id, verdict)).collect();
    let outcomes = state.scans.decide_reviews(&state.art, &rows, user).await.map_err(crate::tag_writes::op_err)?;
    Ok(items
        .iter()
        .zip(outcomes)
        .map(|(&((_, uid), _), o)| (Decided { id: uid, outcome: o.wire(), event: None }, o.event()))
        .collect())
}

/// The public id of an event made in a transaction that has committed.
async fn event_uid(state: &ApiState, event: Option<i64>) -> Result<Option<EventUid>, ApiError> {
    match event {
        Some(e) => Ok(Some(crate::found::uid_one::<Event>(state, Id::from_raw(e)).await?)),
        None => Ok(None),
    }
}

/// Accept (merge the two, link to the first candidate, or write the tags proposed into the file, as the
/// caller) or reject (keep apart for good) one review item. Tags are written in the background, as one change
/// to the files among `GET /api/tag-writes`, where it is taken back.
#[utoipa::path(post, path = "/api/reviews/{id}", tag = "curation", operation_id = "decide_review",
    params(("id" = ReviewUid, Path)), request_body = Decide, security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = Decided), (status = 400, body = ErrorBody, description = "already decided, or a kind that can't be decided yet"),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "the file has tags by now or can't be written, or the library is read-only; nothing was decided")))]
pub async fn decide(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, uid }: Found<Review>,
    Json(body): Json<Decide>,
) -> Result<Json<Decided>, ApiError> {
    let user = me(&auth);
    let (mut decided, event) =
        decide_all(&state, &[((id, uid), body.verdict)], user).await?.pop().ok_or(ApiError::Internal)?;
    decided.event = event_uid(&state, event).await?;
    Ok(Json(decided))
}

/// Decide many items in one transaction: all of them, or (on the first refusal) none.
#[utoipa::path(post, path = "/api/reviews/batch", tag = "curation", operation_id = "decide_reviews",
    request_body = DecideBatch, security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = BatchDecided), (status = 400, body = ErrorBody, description = "one item refused; nothing was decided"),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "a file has tags by now or can't be written, or the library is read-only; nothing was decided")))]
pub async fn decide_batch(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<DecideBatch>,
) -> Result<Json<BatchDecided>, ApiError> {
    let user = me(&auth);
    let mut items = Vec::with_capacity(body.decisions.len());
    for d in &body.decisions {
        items.push(((live(&state, d.id).await?, d.id), d.verdict));
    }
    let results = decide_all(&state, &items, user).await?;
    let mut decided = Vec::with_capacity(results.len());
    for (mut d, event) in results {
        d.event = event_uid(&state, event).await?;
        decided.push(d);
    }
    Ok(Json(BatchDecided { decided }))
}

// ───────────────────────────── the journal ─────────────────────────────

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct HistoryQuery {
    /// Only events by this kind of actor.
    pub actor: Option<ActorKind>,
    pub kind: Option<EventKind>,
    /// Only merges of this entity kind (and the splits that undid them).
    pub entity: Option<LibraryEntity>,
    /// Only events older than this one (the previous page's `next`).
    pub before: Option<EventUid>,
    /// At most this many (default 50, at most 500).
    pub limit: Option<u32>,
}

impl HistoryQuery {
    async fn filter(&self, state: &ApiState) -> Result<EventFilter, ApiError> {
        let before = match self.before {
            Some(u) => Some(live::<Event>(state, u).await?),
            None => None,
        };
        Ok(EventFilter {
            actor: self.actor,
            kind: self.kind,
            entity: self.entity,
            before,
            limit: self.limit.unwrap_or(50).clamp(1, 500),
        })
    }
}

fn event_dto(e: EventRow) -> EventDto {
    let side = |uuid: Option<String>| e.entity.zip(uuid).and_then(|(ent, u)| library_ref(ent, &u));
    EventDto {
        id: e.uid,
        at: e.at,
        actor: e.actor.kind(),
        actor_name: match &e.actor {
            Actor::User(_) => e.actor_name.clone(),
            Actor::Provider(p) => Some(p.clone()),
            Actor::Scan | Actor::Auto => None,
        },
        kind: e.kind,
        from: side(e.from.clone()),
        into: side(e.into.clone()),
        undoes: e.undoes,
        undone_by: e.undone_by,
        evidence: e.evidence,
        confidence: e.confidence,
        scorer: e.scorer,
        undoable: e.undoable,
    }
}

fn event_page(rows: Vec<EventRow>, limit: u32) -> EventPage {
    let next = (rows.len() == limit as usize).then(|| rows.last().map(|e| e.uid)).flatten();
    EventPage { items: rows.into_iter().map(event_dto).collect(), next }
}

/// The journal of library events (merges and the splits that undid them), newest first.
#[utoipa::path(get, path = "/api/history", tag = "curation", operation_id = "list_history", params(HistoryQuery),
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = EventPage), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn history(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<HistoryQuery>,
) -> Result<Json<EventPage>, ApiError> {
    let filter = q.filter(&state).await?;
    let rows = state.svc().curation().events(&filter).await.map_err(service_err)?;
    Ok(Json(event_page(rows, filter.limit)))
}

/// The events that touched one entity, under any id it was known by (merges into and out of it,
/// and their undoing). A merged-away uuid keeps its history: no redirect here.
#[utoipa::path(get, path = "/api/library/{kind}/{id}/history", tag = "curation", operation_id = "entity_history",
    params(("kind" = LibraryEntity, Path), ("id" = String, Path, description = "The entity's uuid"), HistoryQuery),
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = EventPage), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn entity_history(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Path((kind, id)): Path<(LibraryEntity, String)>,
    Query(q): Query<HistoryQuery>,
) -> Result<Json<EventPage>, ApiError> {
    let uuid = library_ref(kind, &id).ok_or(ApiError::BadRequest("the id in the path is not a uuid"))?;
    let filter = q.filter(&state).await?;
    let text = match uuid {
        LibraryRef::Artist(u) => u.to_string(),
        LibraryRef::ReleaseGroup(u) => u.to_string(),
        LibraryRef::Release(u) => u.to_string(),
        LibraryRef::Recording(u) => u.to_string(),
        LibraryRef::Genre(u) => u.to_string(),
    };
    let rows = state.svc().curation().entity_events(kind, &text, &filter).await.map_err(service_err)?;
    Ok(Json(event_page(rows, filter.limit)))
}

pub(crate) async fn event_by_id(state: &ApiState, id: i64) -> Result<EventDto, ApiError> {
    let row = state
        .svc()
        .curation()
        .event(Id::from_raw(id))
        .await
        .map_err(service_err)?
        .ok_or(ApiError::NotFound("event"))?;
    Ok(event_dto(row))
}

/// Undo a library event (a merge) as the caller: everything it moved goes back, the merged-away
/// entity returns under its own uuid, and the pair is never merged automatically again.
/// Answers the split event that records the undo.
#[utoipa::path(post, path = "/api/history/{id}/undo", tag = "curation", operation_id = "undo_event",
    params(("id" = EventUid, Path)), security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = EventDto),
        (status = 400, body = ErrorBody, description = "already undone, nothing to undo, or its survivor was merged away since (undo that first)"),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn undo(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Event>,
) -> Result<Json<EventDto>, ApiError> {
    let actor = Actor::User(me(&auth));
    let split = state.svc().curation().undo_event(id.raw(), &actor).await.map_err(service_err)?;
    Ok(Json(event_by_id(&state, split).await?))
}

/// Merge two recordings, release groups, releases, artists or genres by hand (`from` goes into `into`; `from`'s
/// uuid keeps resolving to `into`). An undoable event like any other.
#[utoipa::path(post, path = "/api/merges", tag = "curation", operation_id = "merge_entities",
    request_body = MergeRequest, security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 201, body = EventDto),
        (status = 400, body = ErrorBody, description = "different kinds, or already one"),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn merge(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<MergeRequest>,
) -> Result<(StatusCode, Json<EventDto>), ApiError> {
    if body.from.entity() != body.into.entity() {
        return Err(ApiError::Invalid("`from` and `into` must be the same kind".into()));
    }
    let ((kind, from), (_, into)) = (merge_target(&state, body.from).await?, merge_target(&state, body.into).await?);
    if from == into {
        return Err(ApiError::Invalid("these are already one".into()));
    }
    let why = Decision {
        actor: Actor::User(me(&auth)),
        evidence: vec![Evidence::User],
        confidence: Some(1.0),
        scorer: None,
        features: None,
    };
    let event = state.svc().curation().merge(kind, from, into, &why).await.map_err(service_err)?;
    Ok((StatusCode::CREATED, Json(event_by_id(&state, event).await?)))
}

// ───────────────────────────── scans, stats and jobs ─────────────────────────────

async fn scan_status(state: &ApiState) -> Result<ScanStatus, ApiError> {
    let last = state.svc().curation().last_scan().await.map_err(service_err)?;
    Ok(ScanStatus {
        running: state.scans.progress(),
        last: last.map(|s| ScanReportDto {
            started_at: s.started_at,
            finished_at: s.finished_at,
            state: s.state,
            seen: s.seen,
            read: s.read,
            new: s.new,
            gone: s.gone,
            errors: s.errors,
            note: s.note,
            identify: s.found.map(|f| IdentifySummary {
                recordings_merged: f.recordings_merged,
                releases_merged: f.releases_merged,
                groups_merged: f.groups_merged,
                reviews_opened: f.reviews_opened,
                listens_linked: f.listens_linked,
            }),
        }),
    })
}

/// Start a scan of the library root in the background (one at a time); progress is on this
/// route's `GET` and pushed over `/api/events`.
#[utoipa::path(post, path = "/api/admin/scans", tag = "curation", operation_id = "start_scan",
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 202, body = ScanStatus), (status = 403, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "a scan is already running")))]
pub async fn start_scan(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<(StatusCode, Json<ScanStatus>), ApiError> {
    state.scans.start().map_err(|e| ApiError::Conflict(e.to_string()))?;
    Ok((StatusCode::ACCEPTED, Json(scan_status(&state).await?)))
}

/// End the running scan: it stops at its next file or batch. What it read stays and nothing is marked missing;
/// the next scan goes on from there.
#[utoipa::path(delete, path = "/api/admin/scans", tag = "curation", operation_id = "cancel_scan",
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 202, body = ScanStatus), (status = 403, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "no scan is running (files being moved are not a scan)")))]
pub async fn cancel_scan(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<(StatusCode, Json<ScanStatus>), ApiError> {
    state.scans.cancel().map_err(|e| ApiError::Conflict(e.to_string()))?;
    Ok((StatusCode::ACCEPTED, Json(scan_status(&state).await?)))
}

/// The running scan's progress and the last scan's report.
#[utoipa::path(get, path = "/api/admin/scans", tag = "curation", operation_id = "scan_status",
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = ScanStatus), (status = 403, body = ErrorBody)))]
pub async fn scans(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<ScanStatus>, ApiError> {
    Ok(Json(scan_status(&state).await?))
}

/// Library totals and files per codec (what `chorusd stats` prints).
#[utoipa::path(get, path = "/api/library/stats", tag = "library", operation_id = "library_stats",
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = LibraryStats), (status = 403, body = ErrorBody)))]
pub async fn stats(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<LibraryStats>, ApiError> {
    let c = state.svc().curation().counts().await.map_err(service_err)?;
    let mut by_codec: Vec<CodecCount> =
        c.by_codec.into_iter().map(|(codec, files)| CodecCount { codec, files }).collect();
    by_codec.sort_by(|a, b| b.files.cmp(&a.files).then_with(|| a.codec.cmp(&b.codec)));
    Ok(Json(LibraryStats {
        artists: c.artists,
        releases: c.releases,
        recordings: c.recordings,
        files: c.files,
        by_codec,
    }))
}

/// The background jobs, read-only: MusicBrainz lookups, deliveries to the services per account,
/// and the scan.
#[utoipa::path(get, path = "/api/admin/jobs", tag = "admin", operation_id = "jobs_status",
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = JobsStatus), (status = 403, body = ErrorBody)))]
pub async fn jobs(_auth: Authed<AdminScope>, State(state): State<Arc<ApiState>>) -> Result<Json<JobsStatus>, ApiError> {
    let now = chorus_domain::time::UnixMs(crate::now_ms());
    let mb = state.svc().curation().mb_lookup_counts(now).await.map_err(service_err)?;
    let outbox = state.svc().curation().outbox_counts_by_account().await.map_err(service_err)?;
    Ok(Json(JobsStatus {
        musicbrainz: MbLookups { matched: mb.matched, waiting: mb.waiting, due: mb.due },
        outbox: outbox
            .into_iter()
            .map(|o| OutboxCountDto {
                user: o.user,
                sink: o.sink,
                account: o.account,
                base_url: o.base_url,
                listens: o.listens,
                state: o.state,
                count: o.count,
            })
            .collect(),
        scan: state.scans.progress(),
    }))
}

/// Grant or revoke a user's `curate` scope (admins curate regardless).
#[utoipa::path(put, path = "/api/admin/users/{user}/curate", tag = "admin", operation_id = "set_curator",
    params(("user" = chorus_domain::id::UserUid, Path, description = "The user")), request_body = SetCurator,
    security(("device_key" = ["admin"]), ("session" = [])),
    responses((status = 200, body = CuratorDto), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn set_curator(
    _auth: Authed<AdminScope>,
    State(state): State<Arc<ApiState>>,
    Path(uid): Path<chorus_domain::id::UserUid>,
    Json(body): Json<SetCurator>,
) -> Result<Json<CuratorDto>, ApiError> {
    let user = crate::accounts::named(&state, uid).await?;
    state.svc().accounts().set_curator(user.id, body.curator).await.map_err(service_err)?;
    let user =
        state.svc().accounts().user_by_id(user.id).await.map_err(service_err)?.ok_or(ApiError::NotFound("user"))?;
    Ok(Json(CuratorDto { id: user.uid, curates: user.curates(), curator: user.curator, user: user.name }))
}
