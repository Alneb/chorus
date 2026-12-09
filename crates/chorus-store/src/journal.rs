//! Reading curation state back (design/API-CURATION.md): the review inbox, the journal of
//! library events, and the background jobs' counts. Writes live elsewhere (`review` decides,
//! `merge` merges and undoes); this module only reads, on the read pool.
//!
//! **Ids:** events and review items name library entities by internal id (event payloads) or by
//! uuid (review subjects). Clients only ever see uuids, so a payload id is turned back into the
//! uuid that id was known by: its live row's, else its redirect's (merged away), else its
//! retired one (deleted). An undone merge's source is live again, so the same lookup holds.

use chorus_domain::curation::{ActorKind, EventKind, LibraryEntity, ReviewKind, ReviewState};
use chorus_domain::entity::{Event, Review};
use chorus_domain::id::{Id, Uid};
use chorus_domain::identity::Evidence;
use chorus_domain::outbox::{DeliveryState, Sink};
use chorus_domain::time::UnixMs;
use sqlx::Row;
use sqlx::sqlite::SqliteRow;

use crate::merge::Actor;
use crate::{Result, Store, StoreError};

/// Which review items to list.
#[derive(Debug, Clone, Copy, Default)]
pub struct ReviewFilter {
    pub kind: Option<ReviewKind>,
    pub state: Option<ReviewState>,
    pub limit: u32,
    pub offset: u32,
}

/// One review item as stored.
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewRow {
    pub id: Id<Review>,
    pub uid: Uid<Review>,
    pub kind: ReviewKind,
    pub state: ReviewState,
    /// The two subjects' uuids, as the item was opened (they may have been merged since).
    pub subjects: Vec<String>,
    pub evidence: Vec<Evidence>,
    pub confidence: Option<f64>,
    pub scorer: Option<String>,
    pub created_at: UnixMs,
    pub decided_at: Option<UnixMs>,
    /// The merge the item asks to confirm, or the event deciding it made.
    pub event: Option<Uid<Event>>,
}

/// One side of a review item, as the library holds it today.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideFacts {
    /// The uuid of the row that holds the subject now (itself, or what it was merged into).
    pub holder: String,
    pub title: String,
    pub artist: Option<String>,
    pub year: Option<i64>,
    pub duration_ms: Option<i64>,
    /// Recordings: the albums it is on (at most [`SIDE_ALBUMS`]). Releases and groups: empty.
    pub albums: Vec<String>,
    /// Releases and groups: their tracks. Recordings: their files.
    pub count: i64,
}

/// Albums listed per recording side.
const SIDE_ALBUMS: i64 = 5;

/// Which events to list (newest first).
#[derive(Debug, Clone, Default)]
pub struct EventFilter {
    pub actor: Option<ActorKind>,
    pub kind: Option<EventKind>,
    pub entity: Option<LibraryEntity>,
    /// Keyset paging: only events older than this one.
    pub before: Option<Id<Event>>,
    pub limit: u32,
}

/// One journal event, with the ids it names turned into uuids.
#[derive(Debug, Clone, PartialEq)]
pub struct EventRow {
    pub id: Id<Event>,
    pub uid: Uid<Event>,
    pub at: UnixMs,
    pub actor: Actor,
    /// The user's name, for a person's event.
    pub actor_name: Option<String>,
    pub kind: EventKind,
    /// A merge's entity kind, and the uuids of what was merged into what.
    pub entity: Option<LibraryEntity>,
    pub from: Option<String>,
    pub into: Option<String>,
    /// A split: the merge it undid.
    pub undoes: Option<Uid<Event>>,
    /// Undone by this split.
    pub undone_by: Option<Uid<Event>>,
    pub evidence: Vec<Evidence>,
    pub confidence: Option<f64>,
    pub scorer: Option<String>,
    /// It has an undo log and wasn't undone yet.
    pub undoable: bool,
}

/// The MusicBrainz lookup cache (`mb_lookup`): the resolver's background job.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MbLookupCounts {
    pub matched: u64,
    /// No match yet; asked again later.
    pub waiting: u64,
    /// Of those, due for another try now.
    pub due: u64,
}

/// Deliveries to the services, per account, queue and state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxCount {
    pub user: String,
    pub sink: Sink,
    /// `true` for listens (`outbox`), `false` for other jobs (`sink_job`: likes, deletions).
    pub listens: bool,
    pub state: DeliveryState,
    pub count: u64,
}

/// The newest scan run (`scan`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanRow {
    pub started_at: UnixMs,
    pub finished_at: Option<UnixMs>,
    /// `running`, `finished` or `failed` (a server stopped mid-scan leaves `running`).
    pub state: String,
    pub seen: u64,
    pub read: u64,
    pub new: u64,
    pub gone: u64,
    pub errors: u64,
    pub note: Option<String>,
}

fn corrupt(table: &'static str, column: &'static str, value: impl Into<String>) -> StoreError {
    StoreError::Corrupt { table, column, value: value.into() }
}

fn count(n: i64) -> u64 {
    u64::try_from(n).unwrap_or(0)
}

fn evidence(text: &str, table: &'static str) -> Result<Vec<Evidence>> {
    serde_json::from_str(text).map_err(|_| corrupt(table, "evidence", text))
}

fn uid<T>(table: &'static str, text: Option<String>) -> Result<Option<Uid<T>>> {
    text.map(|t| Uid::parse(&t).map_err(|_| corrupt(table, "uuid", t))).transpose()
}

/// The review item columns every review query selects (`r` = `review_item`).
const REVIEW_COLUMNS: &str = "r.id, r.uuid, r.kind, r.state, r.subjects, r.evidence, r.confidence, r.scorer, \
     r.created_at, r.decided_at, (SELECT e.uuid FROM event e WHERE e.id = r.event_id) AS event_uuid";

fn review_row(row: &SqliteRow) -> Result<ReviewRow> {
    let kind: String = row.try_get("kind")?;
    let state: String = row.try_get("state")?;
    let subjects: String = row.try_get("subjects")?;
    let uuid: String = row.try_get("uuid")?;
    Ok(ReviewRow {
        id: Id::from_raw(row.try_get("id")?),
        uid: Uid::parse(&uuid).map_err(|_| corrupt("review_item", "uuid", uuid.clone()))?,
        kind: ReviewKind::parse(&kind).ok_or_else(|| corrupt("review_item", "kind", kind.clone()))?,
        state: ReviewState::parse(&state).ok_or_else(|| corrupt("review_item", "state", state.clone()))?,
        subjects: serde_json::from_str(&subjects).map_err(|_| corrupt("review_item", "subjects", subjects.clone()))?,
        evidence: evidence(&row.try_get::<String, _>("evidence")?, "review_item")?,
        confidence: row.try_get("confidence")?,
        scorer: row.try_get("scorer")?,
        created_at: UnixMs(row.try_get("created_at")?),
        decided_at: row.try_get::<Option<i64>, _>("decided_at")?.map(UnixMs),
        event: uid("event", row.try_get("event_uuid")?)?,
    })
}

/// SQL built here from the constants above (never from data).
fn audited(sql: String) -> sqlx::AssertSqlSafe<String> {
    sqlx::AssertSqlSafe(sql)
}

impl Store {
    /// Review items: open ones first, then oldest first (the owner's quiet inbox), with the
    /// number matching the filter.
    pub async fn reviews(&self, filter: ReviewFilter) -> Result<(Vec<ReviewRow>, u64)> {
        let (kind, state) = (filter.kind.map(ReviewKind::as_str), filter.state.map(ReviewState::as_str));
        let filter_sql = "(?1 IS NULL OR r.kind = ?1) AND (?2 IS NULL OR r.state = ?2)";
        let rows = sqlx::query(audited(format!(
            "SELECT {REVIEW_COLUMNS} FROM review_item r WHERE {filter_sql}
             ORDER BY r.state <> 'open', r.created_at, r.id LIMIT ?3 OFFSET ?4"
        )))
        .bind(kind)
        .bind(state)
        .bind(i64::from(filter.limit))
        .bind(i64::from(filter.offset))
        .fetch_all(self.reader())
        .await?;
        let total: i64 = sqlx::query_scalar(audited(format!("SELECT COUNT(*) FROM review_item r WHERE {filter_sql}")))
            .bind(kind)
            .bind(state)
            .fetch_one(self.reader())
            .await?;
        Ok((rows.iter().map(review_row).collect::<Result<_>>()?, count(total)))
    }

    /// One review item.
    pub async fn review(&self, id: Id<Review>) -> Result<Option<ReviewRow>> {
        let row = sqlx::query(audited(format!("SELECT {REVIEW_COLUMNS} FROM review_item r WHERE r.id = ?")))
            .bind(id.raw())
            .fetch_optional(self.reader())
            .await?;
        row.as_ref().map(review_row).transpose()
    }

    /// Open review items (the status bar's count).
    pub async fn open_reviews(&self) -> Result<u64> {
        let n = sqlx::query_scalar!(r#"SELECT COUNT(*) AS "n!: i64" FROM review_item WHERE state = 'open'"#)
            .fetch_one(self.reader())
            .await?;
        Ok(count(n))
    }

    /// One side of a review item as it is today; `None` when it no longer exists (or for an
    /// entity kind no review opens yet: artists).
    pub async fn review_side(&self, entity: LibraryEntity, uuid: &str) -> Result<Option<SideFacts>> {
        let mut conn = self.reader().acquire().await?;
        let holder = match entity {
            LibraryEntity::Recording => self.holder::<chorus_domain::entity::Recording>(&mut conn, uuid).await?,
            LibraryEntity::Release => self.holder::<chorus_domain::entity::Release>(&mut conn, uuid).await?,
            LibraryEntity::ReleaseGroup => self.holder::<chorus_domain::entity::ReleaseGroup>(&mut conn, uuid).await?,
            LibraryEntity::Artist => None,
        };
        let Some(id) = holder else { return Ok(None) };
        match entity {
            LibraryEntity::Recording => self.recording_side(id).await,
            LibraryEntity::Release => self.release_side(id).await,
            LibraryEntity::ReleaseGroup => self.group_side(id).await,
            LibraryEntity::Artist => Ok(None),
        }
    }

    async fn holder<T: crate::HasUid>(&self, conn: &mut sqlx::SqliteConnection, uuid: &str) -> Result<Option<i64>> {
        let Ok(uid) = Uid::<T>::parse(uuid) else { return Ok(None) };
        Ok(crate::uid::resolve_in(conn, uid).await?.id().map(Id::raw))
    }

    async fn recording_side(&self, id: i64) -> Result<Option<SideFacts>> {
        let r = sqlx::query!(
            r#"SELECT rec.uuid AS "uuid!: String", a.text AS "title!: String", rec.duration_ms,
                      (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position)
                         FROM artist_credit_part c WHERE c.credit_id = rec.credit_id) AS "artist: String",
                      (SELECT MIN(rel.date_year) FROM track t JOIN release rel ON rel.id = t.release_id
                         WHERE t.recording_id = rec.id) AS "year: i64",
                      (SELECT json_group_array(title) FROM (SELECT DISTINCT ra.text AS title FROM track t
                         JOIN release_alias ra ON ra.release_id = t.release_id AND ra.is_primary = 1
                         WHERE t.recording_id = rec.id ORDER BY ra.text LIMIT ?2)) AS "albums!: String",
                      (SELECT COUNT(*) FROM copy WHERE copy.recording_id = rec.id) AS "files!: i64"
               FROM recording rec JOIN recording_alias a ON a.recording_id = rec.id AND a.is_primary = 1
               WHERE rec.id = ?1"#,
            id,
            SIDE_ALBUMS
        )
        .fetch_optional(self.reader())
        .await?;
        r.map(|r| {
            Ok(SideFacts {
                holder: r.uuid,
                title: r.title,
                artist: r.artist,
                year: r.year,
                duration_ms: r.duration_ms,
                albums: serde_json::from_str(&r.albums).map_err(|_| corrupt("release_alias", "text", r.albums))?,
                count: r.files,
            })
        })
        .transpose()
    }

    async fn release_side(&self, id: i64) -> Result<Option<SideFacts>> {
        let r = sqlx::query!(
            r#"SELECT rel.uuid AS "uuid!: String", a.text AS "title!: String", rel.date_year AS "year: i64",
                      (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position)
                         FROM artist_credit_part c WHERE c.credit_id = rel.credit_id) AS "artist: String",
                      (SELECT SUM(rec.duration_ms) FROM track t JOIN recording rec ON rec.id = t.recording_id
                         WHERE t.release_id = rel.id) AS "duration_ms: i64",
                      (SELECT COUNT(*) FROM track t WHERE t.release_id = rel.id) AS "tracks!: i64"
               FROM release rel JOIN release_alias a ON a.release_id = rel.id AND a.is_primary = 1
               WHERE rel.id = ?"#,
            id
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(r.map(|r| SideFacts {
            holder: r.uuid,
            title: r.title,
            artist: r.artist,
            year: r.year,
            duration_ms: r.duration_ms,
            albums: Vec::new(),
            count: r.tracks,
        }))
    }

    /// A release group, named and dated by its default release.
    async fn group_side(&self, id: i64) -> Result<Option<SideFacts>> {
        let r = sqlx::query!(
            r#"SELECT g.uuid AS "uuid!: String", a.text AS "title!: String", rel.date_year AS "year: i64",
                      (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position)
                         FROM artist_credit_part c WHERE c.credit_id = g.credit_id) AS "artist: String",
                      (SELECT COUNT(*) FROM track t JOIN release r2 ON r2.id = t.release_id
                         WHERE r2.release_group_id = g.id) AS "tracks!: i64"
               FROM release_group g JOIN release rel ON rel.id = g.default_release_id
               JOIN release_alias a ON a.release_id = rel.id AND a.is_primary = 1
               WHERE g.id = ?"#,
            id
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(r.map(|r| SideFacts {
            holder: r.uuid,
            title: r.title,
            artist: r.artist,
            year: r.year,
            duration_ms: None,
            albums: Vec::new(),
            count: r.tracks,
        }))
    }
}

/// The journal's base query: one row per event with its payload's ids turned into uuids.
/// `?1` actor kind, `?2` event kind, `?3` entity, `?4` before id, `?5` subject ids (a JSON
/// list, or NULL for any), `?6` limit.
const EVENTS_SQL: &str = r"
WITH ev AS (
    SELECT e.*, json_extract(e.payload, '$.entity') AS ent, json_extract(e.payload, '$.from') AS f,
           json_extract(e.payload, '$.into') AS t, json_extract(e.payload, '$.undoes') AS u
    FROM event e
)
SELECT ev.id, ev.uuid, ev.at, ev.actor, ev.kind, ev.ent, ev.evidence, ev.confidence, ev.scorer,
       ev.undo IS NOT NULL AND ev.undone_by IS NULL AS undoable,
       (SELECT name FROM user WHERE ev.actor = 'user:' || user.id) AS actor_name,
       (SELECT uuid FROM event x WHERE x.id = ev.u) AS undoes_uuid,
       (SELECT uuid FROM event x WHERE x.id = ev.undone_by) AS undone_by_uuid,
       COALESCE((SELECT uuid FROM recording WHERE ev.ent = 'recording' AND id = ev.f),
                (SELECT uuid FROM release WHERE ev.ent = 'release' AND id = ev.f),
                (SELECT uuid FROM release_group WHERE ev.ent = 'release_group' AND id = ev.f),
                (SELECT old_uuid FROM redirect WHERE entity = ev.ent AND old_id = ev.f),
                (SELECT uuid FROM retired_uid WHERE entity = ev.ent AND id = ev.f)) AS from_uuid,
       COALESCE((SELECT uuid FROM recording WHERE ev.ent = 'recording' AND id = ev.t),
                (SELECT uuid FROM release WHERE ev.ent = 'release' AND id = ev.t),
                (SELECT uuid FROM release_group WHERE ev.ent = 'release_group' AND id = ev.t),
                (SELECT old_uuid FROM redirect WHERE entity = ev.ent AND old_id = ev.t),
                (SELECT uuid FROM retired_uid WHERE entity = ev.ent AND id = ev.t)) AS into_uuid
FROM ev
WHERE (?1 IS NULL OR (?1 IN ('scan', 'auto') AND ev.actor = ?1) OR ev.actor LIKE ?1 || ':%')
  AND (?2 IS NULL OR ev.kind = ?2)
  AND (?3 IS NULL OR ev.ent = ?3
       OR ev.u IN (SELECT m.id FROM event m WHERE json_extract(m.payload, '$.entity') = ?3))
  AND (?4 IS NULL OR ev.id < ?4)
  AND (?5 IS NULL
       OR (ev.ent = ?3 AND (ev.f IN (SELECT value FROM json_each(?5)) OR ev.t IN (SELECT value FROM json_each(?5))))
       OR ev.u IN (SELECT m.id FROM event m WHERE json_extract(m.payload, '$.entity') = ?3
                     AND (json_extract(m.payload, '$.from') IN (SELECT value FROM json_each(?5))
                          OR json_extract(m.payload, '$.into') IN (SELECT value FROM json_each(?5)))))
ORDER BY ev.id DESC
LIMIT ?6";

fn event_row(row: &SqliteRow) -> Result<EventRow> {
    let (actor, kind, uuid): (String, String, String) = (row.try_get("actor")?, row.try_get("kind")?, row.try_get("uuid")?);
    let ent: Option<String> = row.try_get("ent")?;
    Ok(EventRow {
        id: Id::from_raw(row.try_get("id")?),
        uid: Uid::parse(&uuid).map_err(|_| corrupt("event", "uuid", uuid.clone()))?,
        at: UnixMs(row.try_get("at")?),
        actor: Actor::parse(&actor).ok_or_else(|| corrupt("event", "actor", actor.clone()))?,
        actor_name: row.try_get("actor_name")?,
        kind: EventKind::parse(&kind).ok_or_else(|| corrupt("event", "kind", kind.clone()))?,
        entity: ent.map(|e| LibraryEntity::parse(&e).ok_or_else(|| corrupt("event", "payload", e))).transpose()?,
        from: row.try_get("from_uuid")?,
        into: row.try_get("into_uuid")?,
        undoes: uid("event", row.try_get("undoes_uuid")?)?,
        undone_by: uid("event", row.try_get("undone_by_uuid")?)?,
        evidence: evidence(&row.try_get::<String, _>("evidence")?, "event")?,
        confidence: row.try_get("confidence")?,
        scorer: row.try_get("scorer")?,
        undoable: row.try_get("undoable")?,
    })
}

impl Store {
    /// The journal, newest first.
    pub async fn events(&self, filter: &EventFilter) -> Result<Vec<EventRow>> {
        self.events_query(filter, None).await
    }

    /// One event.
    pub async fn event(&self, id: Id<Event>) -> Result<Option<EventRow>> {
        // `before` is exclusive: the next id up lists exactly this one first.
        let filter = EventFilter { before: Some(Id::from_raw(id.raw() + 1)), limit: 1, ..EventFilter::default() };
        Ok(self.events_query(&filter, None).await?.into_iter().find(|e| e.id == id))
    }

    /// Every event that touched the entity `uuid` names, under any id it was known by: merges
    /// into or out of it, and the splits that undid those. Newest first.
    pub async fn entity_events(&self, entity: LibraryEntity, uuid: &str, filter: &EventFilter) -> Result<Vec<EventRow>> {
        let ent = entity.as_str();
        let ids: Vec<i64> = sqlx::query_scalar(audited(format!(
            "SELECT id FROM {ent} WHERE uuid = ?1
             UNION SELECT old_id FROM redirect WHERE entity = ?2 AND old_uuid = ?1
             UNION SELECT id FROM retired_uid WHERE entity = ?2 AND uuid = ?1"
        )))
        .bind(uuid)
        .bind(ent)
        .fetch_all(self.reader())
        .await?;
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let filter = EventFilter { entity: Some(entity), ..filter.clone() };
        self.events_query(&filter, Some(&ids)).await
    }

    async fn events_query(&self, filter: &EventFilter, subjects: Option<&[i64]>) -> Result<Vec<EventRow>> {
        let subjects = subjects.map(|s| serde_json::to_string(s).unwrap_or_default());
        let rows = sqlx::query(EVENTS_SQL)
            .bind(filter.actor.map(ActorKind::as_str))
            .bind(filter.kind.map(EventKind::as_str))
            .bind(filter.entity.map(LibraryEntity::as_str))
            .bind(filter.before.map(Id::raw))
            .bind(subjects)
            .bind(i64::from(filter.limit))
            .fetch_all(self.reader())
            .await?;
        rows.iter().map(event_row).collect()
    }

    /// The MusicBrainz lookup cache's counts at `now`.
    pub async fn mb_lookup_counts(&self, now: UnixMs) -> Result<MbLookupCounts> {
        let at = now.0;
        let r = sqlx::query!(
            r#"SELECT COALESCE(SUM(outcome = 'matched'), 0) AS "matched!: i64",
                      COALESCE(SUM(outcome = 'no_match'), 0) AS "waiting!: i64",
                      COALESCE(SUM(outcome = 'no_match' AND check_again_at <= ?), 0) AS "due!: i64"
               FROM mb_lookup"#,
            at
        )
        .fetch_one(self.reader())
        .await?;
        Ok(MbLookupCounts { matched: count(r.matched), waiting: count(r.waiting), due: count(r.due) })
    }

    /// Deliveries to the services per account, queue and state (every user: an admin view).
    pub async fn outbox_counts_by_account(&self) -> Result<Vec<OutboxCount>> {
        let rows = sqlx::query!(
            r#"SELECT u.name AS "user!: String", q.sink AS "sink!: String", q.listens AS "listens!: bool",
                      q.state AS "state!: String", q.n AS "n!: i64"
               FROM (SELECT l.user_id, o.sink, 1 AS listens, o.state, COUNT(*) AS n
                       FROM outbox o JOIN listen l ON l.id = o.listen_id GROUP BY l.user_id, o.sink, o.state
                     UNION ALL
                     SELECT user_id, sink, 0, state, COUNT(*) FROM sink_job GROUP BY user_id, sink, state) q
               JOIN user u ON u.id = q.user_id
               ORDER BY u.name, q.sink, q.listens DESC, q.state"#
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(OutboxCount {
                    user: r.user,
                    sink: Sink::parse(&r.sink).ok_or_else(|| corrupt("outbox", "sink", r.sink.clone()))?,
                    listens: r.listens,
                    state: DeliveryState::parse(&r.state).ok_or_else(|| corrupt("outbox", "state", r.state.clone()))?,
                    count: count(r.n),
                })
            })
            .collect()
    }

    /// The newest scan run, if any.
    pub async fn last_scan(&self) -> Result<Option<ScanRow>> {
        let r = sqlx::query!(
            r#"SELECT started_at, finished_at, state, files_seen, files_read, files_new, files_gone, errors, note
               FROM scan ORDER BY id DESC LIMIT 1"#
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(r.map(|r| ScanRow {
            started_at: UnixMs(r.started_at),
            finished_at: r.finished_at.map(UnixMs),
            state: r.state,
            seen: count(r.files_seen),
            read: count(r.files_read),
            new: count(r.files_new),
            gone: count(r.files_gone),
            errors: count(r.errors),
            note: r.note,
        }))
    }
}
