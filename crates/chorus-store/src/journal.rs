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
use chorus_domain::id::{Id, ScrobbleAccountUid, Uid};
use chorus_domain::identity::Evidence;
use chorus_domain::outbox::{BaseUrl, DeliveryState, Sink};
use chorus_domain::time::UnixMs;
use sqlx::Row;
use sqlx::sqlite::SqliteRow;

use crate::merge::{Actor, LinkCandidate, link_candidates};
use crate::{Result, ScanFound, Store, StoreError};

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
    /// The source's records the subject may be, the likeliest first (`match_mb` only).
    pub candidates: Vec<LinkCandidate>,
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
    /// What tells an edition or a take apart, as its source words it ("Deluxe", "live").
    pub version: Option<String>,
    /// The codecs of its copies, the best first ("flac", "opus").
    pub codecs: Vec<String>,
    /// Where its best copy is: the file's folder, or the provider it streams from.
    pub folder: Option<String>,
    pub provider: Option<String>,
    /// The ids that tell two apart: a recording's ISRC, a release's barcode, and MusicBrainz's.
    pub code: Option<String>,
    pub mbid: Option<String>,
}

/// The codecs a side's copies have, as the queries below collect them.
fn codecs(json: &str) -> Result<Vec<String>> {
    serde_json::from_str(json).map_err(|_| corrupt("copy", "codec", json.to_owned()))
}

/// The folder a file lies in; `None` at the top of its library directory.
fn folder_of(path: Option<&str>) -> Option<String> {
    path.and_then(|p| p.rsplit_once('/')).map(|(folder, _)| folder.to_owned())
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
    /// Which of the user's accounts (several may speak one protocol).
    pub account: ScrobbleAccountUid,
    pub base_url: BaseUrl,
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
    /// What it made of the files; `None` until it is done, and for one that failed.
    pub found: Option<ScanFound>,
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
     r.created_at, r.decided_at, CASE r.kind WHEN 'match_mb' THEN r.features END AS candidates, (SELECT e.uuid FROM event e WHERE e.id = r.event_id) AS event_uuid";

fn review_row(row: &SqliteRow) -> Result<ReviewRow> {
    let kind: String = row.try_get("kind")?;
    let state: String = row.try_get("state")?;
    let subjects: String = row.try_get("subjects")?;
    let uuid: String = row.try_get("uuid")?;
    let candidates: Option<String> = row.try_get("candidates")?;
    Ok(ReviewRow {
        candidates: candidates.map_or_else(|| Ok(Vec::new()), |c| link_candidates(&c))?,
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
        let Ok(public) = Uid::<T>::parse(uuid) else { return Ok(None) };
        Ok(crate::uid::resolve_in(conn, public).await?.id().map(Id::raw))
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
                      (SELECT COUNT(*) FROM copy WHERE copy.recording_id = rec.id) AS "files!: i64",
                      rec.version AS "version: String", rec.isrc AS "isrc: String", rec.mbid AS "mbid: String",
                      (SELECT json_group_array(codec) FROM (SELECT codec FROM copy WHERE copy.recording_id = rec.id
                         AND copy.status = 'present' GROUP BY codec ORDER BY MAX(pick_rank) DESC)) AS "codecs!: String",
                      (SELECT f.path FROM copy JOIN file f ON f.id = copy.file_id WHERE copy.recording_id = rec.id
                         AND copy.status = 'present' ORDER BY copy.pick_rank DESC, copy.id LIMIT 1) AS "path: String",
                      (SELECT copy.provider FROM copy WHERE copy.recording_id = rec.id AND copy.status = 'present'
                         ORDER BY copy.pick_rank DESC, copy.id LIMIT 1) AS "provider: String"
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
                // The plain studio take is what everybody expects: only another kind is worth saying.
                version: r.version.filter(|v| !matches!(v.as_str(), "original" | "unknown" | "other")),
                codecs: codecs(&r.codecs)?,
                folder: folder_of(r.path.as_deref()),
                provider: r.provider,
                code: r.isrc,
                mbid: r.mbid,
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
                      (SELECT COUNT(*) FROM track t WHERE t.release_id = rel.id) AS "tracks!: i64",
                      rel.disambiguation AS "version: String", rel.barcode AS "barcode: String",
                      rel.mbid AS "mbid: String",
                      (SELECT json_group_array(codec) FROM (SELECT copy.codec FROM track t
                         JOIN copy ON copy.recording_id = t.recording_id AND copy.status = 'present'
                         WHERE t.release_id = rel.id AND (copy.track_id IS NULL OR copy.track_id = t.id)
                         GROUP BY copy.codec ORDER BY COUNT(*) DESC)) AS "codecs!: String",
                      (SELECT f.path FROM track t JOIN copy ON copy.track_id = t.id AND copy.status = 'present'
                         JOIN file f ON f.id = copy.file_id
                         WHERE t.release_id = rel.id ORDER BY t.id LIMIT 1) AS "path: String",
                      (SELECT copy.provider FROM track t JOIN copy ON copy.recording_id = t.recording_id
                         AND copy.status = 'present' WHERE t.release_id = rel.id
                         ORDER BY copy.pick_rank DESC, copy.id LIMIT 1) AS "provider: String"
               FROM release rel JOIN release_alias a ON a.release_id = rel.id AND a.is_primary = 1
               WHERE rel.id = ?"#,
            id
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
                albums: Vec::new(),
                count: r.tracks,
                version: r.version,
                codecs: codecs(&r.codecs)?,
                folder: folder_of(r.path.as_deref()),
                provider: r.provider,
                code: r.barcode,
                mbid: r.mbid,
            })
        })
        .transpose()
    }

    /// A release group, named and dated by its default release.
    async fn group_side(&self, id: i64) -> Result<Option<SideFacts>> {
        let r = sqlx::query!(
            r#"SELECT g.uuid AS "uuid!: String", a.text AS "title!: String", rel.date_year AS "year: i64",
                      (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position)
                         FROM artist_credit_part c WHERE c.credit_id = g.credit_id) AS "artist: String",
                      (SELECT COUNT(*) FROM track t JOIN release r2 ON r2.id = t.release_id
                         WHERE r2.release_group_id = g.id) AS "tracks!: i64",
                      g.mbid AS "mbid: String"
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
            version: None,
            codecs: Vec::new(),
            folder: None,
            provider: None,
            code: None,
            mbid: r.mbid,
        }))
    }
}

/// The journal's base query: one row per event with its payload's ids turned into uuids.
/// `?1` actor kind, `?2` event kind, `?3` entity, `?4` before id, `?5` subject ids (a JSON
/// list, or NULL for any), `?6` limit.
const EVENTS_SQL: &str = r"
WITH ev AS (
    SELECT e.*, json_extract(e.payload, '$.entity') AS ent,
           COALESCE(json_extract(e.payload, '$.from'), json_extract(e.payload, '$.id')) AS f,
           json_extract(e.payload, '$.into') AS t, json_extract(e.payload, '$.undoes') AS u
    FROM event e
    -- A user's own marks are their private journal (mark.rs), never the library's.
    WHERE e.kind NOT IN ('mark', 'setting', 'playlist')
)
SELECT ev.id, ev.uuid, ev.at, ev.actor, ev.kind, ev.ent, ev.evidence, ev.confidence, ev.scorer,
       ev.undo IS NOT NULL AND ev.undone_by IS NULL AS undoable,
       (SELECT name FROM user WHERE ev.actor = 'user:' || user.id) AS actor_name,
       (SELECT uuid FROM event x WHERE x.id = ev.u) AS undoes_uuid,
       (SELECT uuid FROM event x WHERE x.id = ev.undone_by) AS undone_by_uuid,
       COALESCE((SELECT uuid FROM recording WHERE ev.ent = 'recording' AND id = ev.f),
                (SELECT uuid FROM artist WHERE ev.ent = 'artist' AND id = ev.f),
                (SELECT uuid FROM release WHERE ev.ent = 'release' AND id = ev.f),
                (SELECT uuid FROM release_group WHERE ev.ent = 'release_group' AND id = ev.f),
                (SELECT old_uuid FROM redirect WHERE entity = ev.ent AND old_id = ev.f),
                (SELECT uuid FROM retired_uid WHERE entity = ev.ent AND id = ev.f)) AS from_uuid,
       COALESCE((SELECT uuid FROM recording WHERE ev.ent = 'recording' AND id = ev.t),
                (SELECT uuid FROM artist WHERE ev.ent = 'artist' AND id = ev.t),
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
    let (actor, kind, uuid): (String, String, String) =
        (row.try_get("actor")?, row.try_get("kind")?, row.try_get("uuid")?);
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
    pub async fn entity_events(
        &self,
        entity: LibraryEntity,
        uuid: &str,
        filter: &EventFilter,
    ) -> Result<Vec<EventRow>> {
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
            r#"SELECT u.name AS "user!: String", a.protocol AS "sink!: String", a.uuid AS "account!: String",
                      a.base_url AS "base_url!: String", q.listens AS "listens!: bool", q.state AS "state!: String",
                      q.n AS "n!: i64"
               FROM (SELECT account_id, 1 AS listens, state, COUNT(*) AS n FROM outbox GROUP BY account_id, state
                     UNION ALL
                     SELECT account_id, 0, state, COUNT(*) FROM sink_job GROUP BY account_id, state) q
               JOIN scrobble_account a ON a.id = q.account_id JOIN user u ON u.id = a.user_id
               ORDER BY u.name, a.protocol, a.base_url, q.listens DESC, q.state"#
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(OutboxCount {
                    user: r.user,
                    sink: Sink::parse(&r.sink).ok_or_else(|| corrupt("outbox", "sink", r.sink.clone()))?,
                    account: Uid::parse(&r.account)
                        .map_err(|_| corrupt("scrobble_account", "uuid", r.account.clone()))?,
                    base_url: BaseUrl::parse(&r.base_url)
                        .map_err(|_| corrupt("scrobble_account", "base_url", r.base_url.clone()))?,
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
            r#"SELECT started_at, finished_at, state, files_seen, files_read, files_new, files_gone, errors, note, found
               FROM scan ORDER BY id DESC LIMIT 1"#
        )
        .fetch_optional(self.reader())
        .await?;
        let Some(r) = r else { return Ok(None) };
        let found = r.found.map(|f| serde_json::from_str(&f).map_err(|_| corrupt("scan", "found", f))).transpose()?;
        Ok(Some(ScanRow {
            started_at: UnixMs(r.started_at),
            finished_at: r.finished_at.map(UnixMs),
            state: r.state,
            seen: count(r.files_seen),
            read: count(r.files_read),
            new: count(r.files_new),
            gone: count(r.files_gone),
            errors: count(r.errors),
            note: r.note,
            found,
        }))
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::entity::Recording;
    use chorus_domain::id::RecordingId;

    use super::*;
    use crate::merge::{Decision, MergeKind};
    use crate::review::tests::doubtful_pair;
    use crate::testutil::{add_file, file, store};

    fn by_scan() -> Decision {
        Decision { actor: Actor::Scan, evidence: vec![], confidence: Some(0.9), scorer: Some("test"), features: None }
    }

    async fn recordings(store: &Store, n: u32) -> Vec<RecordingId> {
        let mut out = Vec::new();
        for i in 1..=n {
            let (rec, _) =
                add_file(store, &file(&format!("Sync/B/U/{i}.opus"), &format!("Song {i}"), i, Codec::Opus)).await;
            out.push(rec);
        }
        out
    }

    async fn merge(store: &Store, from: RecordingId, into: RecordingId) -> i64 {
        let mut tx = store.write().await.unwrap();
        let event = tx.merge(MergeKind::Recording, from.raw(), into.raw(), &by_scan()).await.unwrap();
        tx.commit().await.unwrap();
        event
    }

    async fn undo(store: &Store, event: i64) -> Result<i64> {
        let mut tx = store.write().await.unwrap();
        let out = tx.undo_event(event, &Actor::Auto).await;
        if out.is_ok() {
            tx.commit().await.unwrap();
        }
        out
    }

    async fn uuid_of(store: &Store, id: RecordingId) -> String {
        sqlx::query_scalar("SELECT uuid FROM recording WHERE id = ?")
            .bind(id.raw())
            .fetch_one(store.reader())
            .await
            .unwrap()
    }

    fn all() -> EventFilter {
        EventFilter { limit: 50, ..EventFilter::default() }
    }

    #[tokio::test]
    async fn the_journal_names_merges_by_uuid_and_follows_their_undo() {
        let (store, _dir) = store().await;
        let recs = recordings(&store, 2).await;
        let (from, into) = (uuid_of(&store, recs[0]).await, uuid_of(&store, recs[1]).await);
        let merged = merge(&store, recs[0], recs[1]).await;

        let events = store.events(&all()).await.unwrap();
        assert_eq!(events.len(), 1);
        let m = &events[0];
        assert_eq!(
            (m.kind, m.entity, m.actor.kind()),
            (EventKind::Merge, Some(LibraryEntity::Recording), ActorKind::Scan)
        );
        assert_eq!(
            (m.from.as_deref(), m.into.as_deref()),
            (Some(from.as_str()), Some(into.as_str())),
            "the merged-away id reads back via its redirect"
        );
        assert!(m.undoable);

        let split = undo(&store, merged).await.unwrap();
        let events = store.events(&all()).await.unwrap();
        assert_eq!(events.iter().map(|e| e.id.raw()).collect::<Vec<_>>(), [split, merged], "newest first");
        assert_eq!(events[0].kind, EventKind::Split);
        assert_eq!(events[0].undoes, Some(m.uid));
        assert_eq!(events[1].undone_by, Some(events[0].uid));
        assert!(!events[1].undoable && !events[0].undoable, "an undone merge and a split have nothing to undo");

        // Both sides' histories hold the merge and its split; the filters narrow them.
        for side in [&from, &into] {
            let h = store.entity_events(LibraryEntity::Recording, side, &all()).await.unwrap();
            assert_eq!(h.len(), 2, "{side}");
        }
        let splits = EventFilter { kind: Some(EventKind::Split), ..all() };
        assert_eq!(store.events(&splits).await.unwrap().len(), 1);
        let by_users = EventFilter { actor: Some(ActorKind::User), ..all() };
        assert_eq!(store.events(&by_users).await.unwrap().len(), 0, "the merge was the scan's, the split auto's");
        let groups = EventFilter { entity: Some(LibraryEntity::ReleaseGroup), ..all() };
        assert_eq!(store.events(&groups).await.unwrap(), []);
        let older = EventFilter { before: Some(Id::from_raw(split)), ..all() };
        assert_eq!(store.events(&older).await.unwrap().len(), 1, "keyset paging");
        assert_eq!(store.event(Id::from_raw(merged)).await.unwrap().map(|e| e.id.raw()), Some(merged));
        let unknown = Uid::<Recording>::from_u128(0x7e57_000b).to_string();
        assert_eq!(store.entity_events(LibraryEntity::Recording, &unknown, &all()).await.unwrap(), []);
    }

    #[tokio::test]
    async fn undo_refuses_what_it_cannot_undo() {
        let (store, _dir) = store().await;
        let recs = recordings(&store, 3).await;
        let first = merge(&store, recs[0], recs[1]).await;
        let second = merge(&store, recs[1], recs[2]).await;

        let moved = undo(&store, first).await;
        assert!(matches!(&moved, Err(StoreError::Refused(m)) if m.contains("merged away")), "{moved:?}");
        let split = undo(&store, second).await.unwrap();
        assert!(matches!(undo(&store, second).await, Err(StoreError::Refused(_))), "already undone");
        assert!(matches!(undo(&store, split).await, Err(StoreError::Refused(_))), "a split has nothing to undo");
        assert!(matches!(undo(&store, 9999).await, Err(StoreError::NotFound(_))));
        undo(&store, first).await.expect("the later merge is undone: the first one can go too");
        let live: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM recording").fetch_one(store.reader()).await.unwrap();
        assert_eq!(live, 3);
    }

    #[tokio::test]
    async fn the_inbox_lists_open_items_with_both_sides() {
        let (store, _dir) = store().await;
        let item = doubtful_pair(&store).await;
        assert_eq!(store.open_reviews().await.unwrap(), 1);
        let (rows, total) = store.reviews(ReviewFilter { limit: 10, ..ReviewFilter::default() }).await.unwrap();
        assert_eq!((rows.len(), total), (1, 1));
        let row = &rows[0];
        assert_eq!((row.id, row.state, row.kind), (item, ReviewState::Open, ReviewKind::MergeRecordings));
        assert_eq!(row.subjects.len(), 2);
        for subject in &row.subjects {
            let side = store.review_side(LibraryEntity::Recording, subject).await.unwrap().expect("a live side");
            assert_eq!(
                (side.title.as_str(), side.artist.as_deref(), side.count),
                ("Cloudbusting", Some("Kate Bush"), 1)
            );
            assert_eq!(side.albums.len(), 1);
        }
        assert_eq!(store.review(item).await.unwrap().as_ref(), Some(row));
        let decided = ReviewFilter { state: Some(ReviewState::Accepted), limit: 10, ..ReviewFilter::default() };
        assert_eq!(store.reviews(decided).await.unwrap().1, 0);
        assert!(store.review_side(LibraryEntity::Recording, "not-a-uuid").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn job_counts_start_empty() {
        let (store, _dir) = store().await;
        assert_eq!(store.mb_lookup_counts(UnixMs(0)).await.unwrap(), MbLookupCounts::default());
        assert_eq!(store.outbox_counts_by_account().await.unwrap(), []);
        assert!(store.last_scan().await.unwrap().is_none());
        recordings(&store, 1).await;
        assert!(store.last_scan().await.unwrap().is_some(), "add_file runs a scan");
    }
}
