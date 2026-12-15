//! Links between library entities and the sources' records (`source_link`, METADATA.md §10–§11).
//!
//! * One decision links several things at once (an album, its edition, its recordings): **one
//!   event**, one undo ([`WriteTx::link_source`]).
//! * An undone or lifted link leaves `blocked` rows: no rule makes that pair again (a person may),
//!   and the pair becomes a negative training label.
//! * Linking to MusicBrainz also fills an empty `mbid` column. One another entity already has is
//!   left alone (counted as `taken`): that is a duplicate in the library, a question for identify.
//! * Claims follow links ([`WriteTx::put_record_claims`]): a record states things only about what
//!   is linked to it, so lifting a link supersedes them.

use chorus_domain::change::{Change, Op};
use chorus_domain::id::Id;
use chorus_metadata::lookup::Record;
use chorus_metadata::model::{EntityKind, FieldId, LinkMethod, RecordKind, RecordRef, RecordingField, Share, Source};
use serde_json::{Value, json};

use super::edit::obj;
use super::{Actor, Decision, Evidence, Step, WriteTx, audited, corrupt};
use crate::claim::{NewClaim, Origin, record_ref, target};
use crate::{Result, Store, StoreError};

/// One of our entities and a source's record of it.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceLink {
    pub entity: EntityKind,
    pub id: i64,
    pub record: RecordRef,
    pub method: LinkMethod,
    pub confidence: f64,
}

/// What linking did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Linked {
    /// The journal event; `None` when there was nothing new to link.
    pub event: Option<i64>,
    pub added: usize,
    /// Left out: a person said no to this pair before.
    pub blocked: usize,
    /// MBIDs another library entity already has (a duplicate here).
    pub taken: usize,
}

/// A stored link.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredSourceLink {
    pub link: SourceLink,
    /// A person (or an undo) said these two are not the same.
    pub blocked: bool,
}

/// A candidate kept with a `match_mb` review item, so the inbox shows it without asking again.
#[derive(Debug, Clone, PartialEq)]
pub struct LinkCandidate {
    pub record: RecordRef,
    pub confidence: f64,
    /// For a person: title, artist, why, what was compared.
    pub shown: Value,
}

const LINK: &str = "link";
const UNLINK: &str = "unlink";
const BLOCKED: &str = "blocked";

impl WriteTx {
    /// Link entities to a source's records as one decision about `(entity, id)`. A pair that is
    /// already linked is skipped, and so is a blocked one unless a person asks for it.
    pub async fn link_source(
        &mut self,
        (entity, id): (EntityKind, i64),
        links: &[SourceLink],
        why: &Decision,
    ) -> Result<Linked> {
        let by_person = matches!(why.actor, Actor::User(_));
        let mut done = Linked::default();
        let mut new: Vec<&SourceLink> = Vec::new();
        for l in links {
            // One decision may name a pair twice (a release listing a recording on two tracks).
            if new.iter().any(|n| n.entity == l.entity && n.id == l.id && n.record == l.record) {
                continue;
            }
            match self.link_state(l).await? {
                Some((_, false)) => {}
                Some((_, true)) if !by_person => done.blocked += 1,
                _ => new.push(l),
            }
        }
        let Some(first) = new.first() else { return Ok(done) };
        let source = first.record.source;
        let named: Vec<Value> = new
            .iter()
            .map(|l| json!([l.entity.as_str(), l.id, l.record.kind.as_str(), l.record.external_id()]))
            .collect();
        let payload = json!({"entity": entity.as_str(), "id": id, "action": LINK, "source": source.as_str(),
                             "links": named, "at": self.now().0});
        let event = self.link_event(&payload, why).await?;
        let mut steps = Vec::new();
        for l in &new {
            if let Some((row, true)) = self.link_state(l).await? {
                self.delete_link_row(row, &mut steps).await?;
            }
            self.insert_link(l, event, why, &mut steps).await?;
            done.taken += usize::from(!self.fill_mbid(l, &mut steps).await?);
            self.record_linked(l.entity, l.id);
        }
        self.save_steps(event, &steps).await?;
        self.close_link_review(entity, id, if by_person { "accepted" } else { "expired" }).await?;
        done.event = Some(event);
        done.added = new.len();
        Ok(done)
    }

    /// Link without a journal event: for links that are made in bulk, change no identity, and that a
    /// rebuild makes again (the catalogue's). A known or refused pair is left as it is.
    pub async fn link_unjournaled(&mut self, l: &SourceLink) -> Result<()> {
        if self.link_state(l).await?.is_none() {
            self.write_link(l, "linked", None, None).await?;
        }
        Ok(())
    }

    /// "This match is wrong": lift every link of this entity to `source` and block the pairs. An
    /// album's links go together (the event that made them is undone); a song's or an artist's
    /// alone. Without a link, the candidates waiting in the inbox are refused instead. Returns
    /// the events this made.
    pub async fn unlink_source(
        &mut self,
        entity: EntityKind,
        id: i64,
        source: Source,
        actor: &Actor,
    ) -> Result<Vec<i64>> {
        let links = self.links_of(entity, id, source).await?;
        if links.is_empty() {
            let refused = self.refuse_candidates(entity, id, actor).await?;
            return if refused { Ok(Vec::new()) } else { Err(StoreError::NotFound("link")) };
        }
        let whole = matches!(entity, EntityKind::Release | EntityKind::ReleaseGroup);
        let mut made = Vec::new();
        for (row, record, event) in links {
            // Undoing one album event lifts several of these rows.
            if self.link_gone(row).await? {
                continue;
            }
            match event {
                Some(e) if whole => made.push(self.undo_event(e, actor).await?),
                _ => made.push(self.lift_link(entity, id, row, &record, actor).await?),
            }
        }
        Ok(made)
    }

    async fn lift_link(
        &mut self,
        entity: EntityKind,
        id: i64,
        row: i64,
        record: &RecordRef,
        actor: &Actor,
    ) -> Result<i64> {
        let why = Decision::by_hand(actor);
        let named = json!([[entity.as_str(), id, record.kind.as_str(), record.external_id()]]);
        let payload = json!({"entity": entity.as_str(), "id": id, "action": UNLINK, "source": record.source.as_str(),
                             "links": named, "at": self.now().0});
        let event = self.link_event(&payload, &why).await?;
        let mut steps = Vec::new();
        self.delete_link_row(row, &mut steps).await?;
        self.clear_mbid(entity, id, record, &mut steps).await?;
        // The refusal is part of the event: undoing it makes room for the link again.
        let refusal = SourceLink { entity, id, record: record.clone(), method: LinkMethod::User, confidence: 0.0 };
        let blocked = self.write_link(&refusal, BLOCKED, None, None).await?;
        steps.push(Step::Inserted { table: "source_link".into(), keys: vec![obj(&[("id", json!(blocked))])] });
        self.save_steps(event, &steps).await?;
        self.after_lifted(&payload).await?;
        Ok(event)
    }

    /// After the undo of a link or of an unlink (the steps are already reversed).
    pub(super) async fn after_link_undo(&mut self, payload: &Value) -> Result<()> {
        if payload["action"] == UNLINK {
            return self.after_restored(payload).await;
        }
        for l in named_links(payload)? {
            self.write_link(&l, BLOCKED, None, None).await?;
        }
        self.after_lifted(payload).await
    }

    /// The links of `payload` are gone and their pairs blocked: drop what the source said, label them.
    async fn after_lifted(&mut self, payload: &Value) -> Result<()> {
        let now = self.now().0;
        for row in named_links(payload)? {
            let sql = format!(
                "UPDATE claim SET superseded_at = ? WHERE {} = ? AND source = ? AND record_id IS NOT NULL AND superseded_at IS NULL",
                target(row.entity)
            );
            sqlx::query(audited(sql))
                .bind(now)
                .bind(row.id)
                .bind(row.record.source.as_str())
                .execute(self.conn())
                .await?;
            self.drop_derived(row.entity, row.id, row.record.source).await?;
            self.touch_claimed(row.entity, row.id).await?;
            self.record_linked(row.entity, row.id);
        }
        self.label_link(payload, false, "undo").await
    }

    /// An unlink was undone: what it superseded is current again.
    async fn after_restored(&mut self, payload: &Value) -> Result<()> {
        let at = payload["at"].as_i64().ok_or_else(|| corrupt("event", payload))?;
        for l in named_links(payload)? {
            let sql = format!(
                "UPDATE claim SET superseded_at = NULL WHERE {} = ? AND source = ? AND superseded_at = ?",
                target(l.entity)
            );
            sqlx::query(audited(sql)).bind(l.id).bind(l.record.source.as_str()).bind(at).execute(self.conn()).await?;
            self.touch_claimed(l.entity, l.id).await?;
            self.record_linked(l.entity, l.id);
        }
        Ok(())
    }

    /// What `record` says about everything linked to it (module docs). The whole set is replaced:
    /// call it after linking, and when a record was fetched again.
    pub async fn put_record_claims(&mut self, record: &Record) -> Result<()> {
        let row = self.put_record(record).await?;
        let links = self.links_to(record).await?;
        let mut claims = Vec::new();
        for (entity, id, external) in links {
            let stated = record.stated.iter().filter(|s| s.field.entity() == entity);
            // A release also speaks for its recordings, through its tracks.
            let track =
                record.tracks.iter().find(|t| entity == EntityKind::Recording && t.mbid.as_ref() == Some(&external));
            claims.extend(
                stated.map(|s| (s.field, s.value.clone(), s.share)).chain(track.into_iter().flat_map(track_says)).map(
                    |(field, value, share)| NewClaim {
                        field,
                        entity: id,
                        value,
                        source: record.reference.source,
                        share,
                    },
                ),
            );
        }
        self.put_claims(Origin::Record(row), &claims).await
    }

    /// Keep a source's record, with the neighbours an artist's names; a newer answer replaces the
    /// older one. Returns its row id.
    pub async fn put_record(&mut self, record: &Record) -> Result<i64> {
        let row = self.put_payload(&record.reference, &record.payload).await?;
        self.put_edges(row, record).await?;
        Ok(row)
    }

    pub(crate) async fn put_payload(&mut self, reference: &RecordRef, payload: &str) -> Result<i64> {
        let (source, kind, id) = (reference.source.as_str(), reference.kind.as_str(), reference.external_id());
        let (packed, now) = (crate::packed::pack(payload), self.now().0);
        Ok(sqlx::query_scalar!(
            r#"INSERT INTO source_record (source, kind, external_id, payload, fetched_at) VALUES (?, ?, ?, ?, ?)
               ON CONFLICT (source, kind, external_id) DO UPDATE SET payload = excluded.payload, fetched_at = excluded.fetched_at
               RETURNING id AS "id!: i64""#,
            source,
            kind,
            id,
            packed,
            now
        )
        .fetch_one(self.conn())
        .await?)
    }

    /// Ask a person which record (if any) this entity is: one open item per entity, its
    /// candidates replaced. Candidates refused before are left out; with none left nothing is open.
    pub async fn open_link_review(
        &mut self,
        (entity, id): (EntityKind, i64),
        candidates: &[LinkCandidate],
        evidence: &[Evidence],
    ) -> Result<bool> {
        let mut kept = Vec::new();
        for c in candidates {
            let l = SourceLink { entity, id, record: c.record.clone(), method: LinkMethod::User, confidence: 0.0 };
            if !matches!(self.link_state(&l).await?, Some((_, true))) {
                kept.push(c);
            }
        }
        self.close_link_review(entity, id, "expired").await?;
        let Some(best) = kept.first() else { return Ok(false) };
        let features = json!({"candidates": kept.iter().map(|c| json!({
            "source": c.record.source.as_str(), "kind": c.record.kind.as_str(), "id": c.record.external_id(),
            "confidence": c.confidence, "shown": c.shown})).collect::<Vec<_>>()});
        let subject = json!([self.public_id_of(entity, id).await?]).to_string();
        let evidence = serde_json::to_string(evidence).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        let (uuid, features, confidence, now) =
            (crate::library::public_id(), features.to_string(), best.confidence, self.now().0);
        sqlx::query!(
            "INSERT INTO review_item (uuid, kind, subjects, evidence, features, scorer, confidence, created_at)
             VALUES (?, 'match_mb', ?, ?, ?, ?, ?, ?)",
            uuid,
            subject,
            evidence,
            features,
            chorus_metadata::rules::RULE_SET,
            confidence,
            now
        )
        .execute(self.conn())
        .await?;
        Ok(true)
    }

    /// Remember what a source answered to a question. Nothing found is asked again after a week,
    /// doubling up to 56 days; an answer stays until the question changes.
    pub async fn put_lookup(&mut self, source: Source, key: &str, outcome: LookupAnswer) -> Result<()> {
        const WEEK_MS: i64 = 7 * 24 * 3_600_000;
        let (source, now) = (source.as_str(), self.now().0);
        let before = sqlx::query_scalar!(
            r#"SELECT misses AS "n!: i64" FROM lookup_cache WHERE source = ? AND query_key = ?"#,
            source,
            key
        )
        .fetch_optional(self.conn())
        .await?
        .unwrap_or(0);
        let misses = if outcome == LookupAnswer::NotFound { before + 1 } else { 0 };
        let again = (misses > 0).then(|| now + (WEEK_MS << (misses - 1).min(3)));
        let outcome = outcome.as_str();
        sqlx::query!(
            "INSERT OR REPLACE INTO lookup_cache (source, query_key, outcome, misses, looked_up_at, check_again_at)
             VALUES (?, ?, ?, ?, ?, ?)",
            source,
            key,
            outcome,
            misses,
            now,
            again
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    // ───────────── rows ─────────────

    async fn link_event(&mut self, payload: &Value, why: &Decision) -> Result<i64> {
        self.write_event(&crate::library::public_id(), "link_source", &why.actor, payload, why, None).await
    }

    /// The row of this pair, and whether it is blocked.
    async fn link_state(&mut self, l: &SourceLink) -> Result<Option<(i64, bool)>> {
        let sql = format!(
            "SELECT id, state = 'blocked' FROM source_link WHERE source = ? AND kind = ? AND external_id = ? AND {} = ?",
            target(l.entity)
        );
        Ok(sqlx::query_as(audited(sql))
            .bind(l.record.source.as_str())
            .bind(l.record.kind.as_str())
            .bind(l.record.external_id())
            .bind(l.id)
            .fetch_optional(self.conn())
            .await?)
    }

    async fn insert_link(&mut self, l: &SourceLink, event: i64, why: &Decision, steps: &mut Vec<Step>) -> Result<()> {
        let row = self.write_link(l, "linked", Some(event), why.features.as_ref()).await?;
        steps.push(Step::Inserted { table: "source_link".into(), keys: vec![obj(&[("id", json!(row))])] });
        Ok(())
    }

    async fn write_link(
        &mut self,
        l: &SourceLink,
        state: &str,
        event: Option<i64>,
        features: Option<&Value>,
    ) -> Result<i64> {
        let sql = format!(
            "INSERT INTO source_link ({}, source, kind, external_id, state, method, confidence, features, event_id, decided_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
            target(l.entity)
        );
        let now = self.now().0;
        Ok(sqlx::query_scalar(audited(sql))
            .bind(l.id)
            .bind(l.record.source.as_str())
            .bind(l.record.kind.as_str())
            .bind(l.record.external_id())
            .bind(state)
            .bind(l.method.as_str())
            .bind(l.confidence)
            .bind(features.map(Value::to_string))
            .bind(event)
            .bind(now)
            .fetch_one(self.conn())
            .await?)
    }

    async fn delete_link_row(&mut self, id: i64, steps: &mut Vec<Step>) -> Result<()> {
        let shape = self.shape("source_link").await?;
        let sql = format!("DELETE FROM source_link WHERE id = ? RETURNING {}", shape.row_json());
        for row in self.fetch_objects(&sql, &[json!(id)]).await? {
            steps.push(Step::Deleted { table: "source_link".into(), row });
        }
        Ok(())
    }

    async fn link_gone(&mut self, id: i64) -> Result<bool> {
        let n = sqlx::query_scalar!(
            r#"SELECT COUNT(*) AS "n!: i64" FROM source_link WHERE id = ? AND state = 'linked'"#,
            id
        )
        .fetch_one(self.conn())
        .await?;
        Ok(n == 0)
    }

    async fn links_of(
        &mut self,
        entity: EntityKind,
        id: i64,
        source: Source,
    ) -> Result<Vec<(i64, RecordRef, Option<i64>)>> {
        let sql = format!(
            "SELECT id, kind, external_id, event_id FROM source_link WHERE {} = ? AND source = ? AND state = 'linked' ORDER BY id",
            target(entity)
        );
        let rows: Vec<(i64, String, String, Option<i64>)> =
            sqlx::query_as(audited(sql)).bind(id).bind(source.as_str()).fetch_all(self.conn()).await?;
        rows.into_iter()
            .map(|(row, kind, ext, event)| Ok((row, record_ref(source.as_str(), &kind, ext)?, event)))
            .collect()
    }

    /// Our entities linked to this record, its release group or one of its tracks' recordings.
    async fn links_to(&mut self, record: &Record) -> Result<Vec<(EntityKind, i64, String)>> {
        let mut ids: Vec<(RecordKind, &str)> = vec![(record.reference.kind, record.reference.external_id())];
        if record.reference.kind == RecordKind::Release {
            ids.extend(record.group().map(|g| (RecordKind::ReleaseGroup, g.reference.external_id())));
            ids.extend(record.tracks.iter().filter_map(|t| Some((RecordKind::Recording, t.mbid.as_deref()?))));
        }
        let ids: Vec<Value> = ids.into_iter().map(|(k, id)| json!([k.as_str(), id])).collect();
        let (ids, source) = (Value::Array(ids).to_string(), record.reference.source.as_str());
        let rows = sqlx::query!(
            r#"SELECT DISTINCT l.external_id, l.artist_id, l.release_group_id, l.release_id, l.recording_id
               FROM json_each(?) j JOIN source_link l
                 ON l.source = ? AND l.kind = j.value ->> 0 AND l.external_id = j.value ->> 1
               WHERE l.state = 'linked'"#,
            ids,
            source
        )
        .fetch_all(self.conn())
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|r| {
                let (kind, id) = [
                    (EntityKind::Artist, r.artist_id),
                    (EntityKind::ReleaseGroup, r.release_group_id),
                    (EntityKind::Release, r.release_id),
                    (EntityKind::Recording, r.recording_id),
                ]
                .into_iter()
                .find_map(|(k, id)| Some((k, id?)))?;
                Some((kind, id, r.external_id))
            })
            .collect())
    }

    // ───────────── the MBID column ─────────────

    /// Whether a link to this record names the entity's own MBID column.
    const fn names_mbid(entity: EntityKind, record: &RecordRef) -> bool {
        matches!(record.source, Source::MusicBrainz)
            && matches!(
                (entity, record.kind),
                (EntityKind::Artist, RecordKind::Artist)
                    | (EntityKind::ReleaseGroup, RecordKind::ReleaseGroup)
                    | (EntityKind::Release, RecordKind::Release)
                    | (EntityKind::Recording, RecordKind::Recording)
            )
    }

    /// Fill an empty MBID column. `false`: another entity has this MBID.
    async fn fill_mbid(&mut self, l: &SourceLink, steps: &mut Vec<Step>) -> Result<bool> {
        if !Self::names_mbid(l.entity, &l.record) {
            return Ok(true);
        }
        let (table, mbid) = (l.entity.as_str(), l.record.external_id());
        let holder: Option<i64> = sqlx::query_scalar(audited(format!("SELECT id FROM {table} WHERE mbid = ?")))
            .bind(mbid)
            .fetch_optional(self.conn())
            .await?;
        if let Some(holder) = holder {
            return Ok(holder == l.id);
        }
        let sql = format!("UPDATE {table} SET mbid = ? WHERE id = ? AND mbid IS NULL");
        if sqlx::query(audited(sql)).bind(mbid).bind(l.id).execute(self.conn()).await?.rows_affected() > 0 {
            steps.push(mbid_step(table, l.id, Value::Null));
        }
        Ok(true)
    }

    /// A lifted link takes its MBID along.
    async fn clear_mbid(
        &mut self,
        entity: EntityKind,
        id: i64,
        record: &RecordRef,
        steps: &mut Vec<Step>,
    ) -> Result<()> {
        if !Self::names_mbid(entity, record) {
            return Ok(());
        }
        let (table, mbid) = (entity.as_str(), record.external_id());
        let sql = format!("UPDATE {table} SET mbid = NULL WHERE id = ? AND mbid = ?");
        if sqlx::query(audited(sql)).bind(id).bind(mbid).execute(self.conn()).await?.rows_affected() > 0 {
            steps.push(mbid_step(table, id, json!(mbid)));
        }
        Ok(())
    }

    fn record_linked(&mut self, entity: EntityKind, id: i64) {
        match entity {
            EntityKind::Artist => self.record(Change::Artist { id: Id::from_raw(id), op: Op::Upsert }),
            EntityKind::Release => self.record(Change::Release { id: Id::from_raw(id), op: Op::Upsert }),
            EntityKind::Recording => self.record(Change::Recording { id: Id::from_raw(id), op: Op::Upsert }),
            // An album's change reaches clients with its claims (`settle_claims`).
            EntityKind::ReleaseGroup | EntityKind::Track => {}
        }
    }

    // ───────────── the inbox and the labels ─────────────

    async fn public_id_of(&mut self, entity: EntityKind, id: i64) -> Result<String> {
        let sql = format!("SELECT uuid FROM {} WHERE id = ?", entity.as_str());
        sqlx::query_scalar(audited(sql))
            .bind(id)
            .fetch_optional(self.conn())
            .await?
            .ok_or(StoreError::NotFound("entity"))
    }

    async fn close_link_review(&mut self, entity: EntityKind, id: i64, state: &str) -> Result<u64> {
        let subject = json!([self.public_id_of(entity, id).await?]).to_string();
        let now = self.now().0;
        Ok(sqlx::query!(
            "UPDATE review_item SET state = ?, decided_at = ? WHERE kind = 'match_mb' AND subjects = ? AND state = 'open'",
            state,
            now,
            subject
        )
        .execute(self.conn())
        .await?
        .rows_affected())
    }

    /// Refuse what the open item proposes: every candidate is blocked. `false`: nothing is open.
    pub(crate) async fn refuse_candidates(&mut self, entity: EntityKind, id: i64, actor: &Actor) -> Result<bool> {
        let subject = json!([self.public_id_of(entity, id).await?]).to_string();
        let features = sqlx::query_scalar!(
            r#"SELECT features AS "f!: String" FROM review_item WHERE kind = 'match_mb' AND subjects = ? AND state = 'open'"#,
            subject
        )
        .fetch_optional(self.conn())
        .await?;
        let Some(features) = features else { return Ok(false) };
        for c in link_candidates(&features)? {
            let l = SourceLink { entity, id, record: c.record, method: LinkMethod::User, confidence: 0.0 };
            if self.link_state(&l).await?.is_none() {
                self.write_link(&l, "blocked", None, None).await?;
            }
            let named = json!([[entity.as_str(), id, l.record.kind.as_str(), l.record.external_id()]]);
            let source = if matches!(actor, Actor::User(_)) { "review" } else { "undo" };
            self.label_link(&json!({"source": l.record.source.as_str(), "links": named}), false, source).await?;
        }
        self.close_link_review(entity, id, "rejected").await?;
        Ok(true)
    }

    /// Training data: our entity's public id and the record, the same or not.
    async fn label_link(&mut self, payload: &Value, same: bool, source: &str) -> Result<()> {
        for l in named_links(payload)? {
            let subjects = json!([self.public_id_of(l.entity, l.id).await?, l.record.external_id()]).to_string();
            let kind = format!("link_{}_{}", l.record.source.as_str(), l.entity.as_str());
            let (label, now) = (i64::from(same), self.now().0);
            sqlx::query!(
                "INSERT INTO match_label (kind, subjects, features, label, source, created_at) VALUES (?, ?, '{}', ?, ?, ?)",
                kind,
                subjects,
                label,
                source,
                now
            )
            .execute(self.conn())
            .await?;
        }
        Ok(())
    }
}

chorus_domain::wire_enum! {
    /// What a source answered (`lookup_cache.outcome`).
    pub enum LookupAnswer {
        Linked = "linked",
        Review = "review",
        NotFound = "not_found",
    }
}

fn mbid_step(table: &str, id: i64, before: Value) -> Step {
    Step::Updated { table: table.into(), key: obj(&[("id", json!(id))]), before: obj(&[("mbid", before)]) }
}

/// The links an event names.
fn named_links(payload: &Value) -> Result<Vec<SourceLink>> {
    let bad = || corrupt("event", payload);
    let source = payload["source"].as_str().ok_or_else(bad)?;
    payload["links"]
        .as_array()
        .ok_or_else(bad)?
        .iter()
        .map(|l| {
            let text = |i: usize| l[i].as_str().ok_or_else(bad);
            Ok(SourceLink {
                entity: EntityKind::parse(text(0)?).ok_or_else(bad)?,
                id: l[1].as_i64().ok_or_else(bad)?,
                record: record_ref(source, text(2)?, text(3)?.to_owned())?,
                method: LinkMethod::User,
                confidence: 0.0,
            })
        })
        .collect()
}

/// A review item's stored candidate back as a reference.
pub(crate) fn candidate_ref(c: &Value) -> Result<RecordRef> {
    let text = |k: &str| c[k].as_str().unwrap_or_default();
    record_ref(text("source"), text("kind"), text("id").to_owned())
}

/// The candidates kept in a review item's `features`, the best first.
pub(crate) fn link_candidates(features: &str) -> Result<Vec<LinkCandidate>> {
    let features: Value = serde_json::from_str(features).map_err(|e| corrupt("review_item", &e))?;
    let all = features["candidates"].as_array().into_iter().flatten();
    all.map(|c| {
        let confidence = c["confidence"].as_f64().unwrap_or(0.0);
        Ok(LinkCandidate { record: candidate_ref(c)?, confidence, shown: c["shown"].clone() })
    })
    .collect()
}

/// What a release's track says about its recording.
fn track_says(t: &chorus_metadata::model::Facts) -> Vec<(FieldId, String, Share)> {
    let mut out = Vec::new();
    let mut say = |f, v: Option<String>| out.extend(v.map(|v| (FieldId::Recording(f), v, Share::FULL)));
    say(RecordingField::Title, t.title.clone());
    say(RecordingField::Credit, t.credit.clone());
    say(RecordingField::Length, t.length.map(|l| l.ms.to_string()));
    say(RecordingField::Mbid, t.mbid.clone());
    for i in &t.isrcs {
        say(RecordingField::Isrc, Some(i.clone()));
    }
    out.extend(t.genres.iter().map(|(name, share)| (FieldId::Recording(RecordingField::Genre), name.clone(), *share)));
    out
}

/// What the library holds of one source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceCounts {
    pub source: Source,
    pub linked: u64,
    pub blocked: u64,
    pub records: u64,
    /// Open `match_mb` items (MusicBrainz's only).
    pub reviews: u64,
}

impl Store {
    /// Links, refusals, kept records and open questions per source.
    pub async fn source_counts(&self) -> Result<Vec<SourceCounts>> {
        let rows = sqlx::query!(
            r#"SELECT source AS "source!: String", SUM(linked) AS "linked!: i64", SUM(blocked) AS "blocked!: i64",
                      SUM(records) AS "records!: i64",
                      CASE source WHEN 'musicbrainz' THEN
                        (SELECT COUNT(*) FROM review_item WHERE kind = 'match_mb' AND state = 'open') ELSE 0 END AS "reviews!: i64"
               FROM (SELECT source, SUM(state = 'linked') AS linked, SUM(state = 'blocked') AS blocked, 0 AS records
                       FROM source_link GROUP BY source
                     UNION ALL SELECT source, 0, 0, COUNT(*) FROM source_record GROUP BY source)
               GROUP BY source ORDER BY source"#
        )
        .fetch_all(self.reader())
        .await?;
        let n = |v: i64| u64::try_from(v).unwrap_or(0);
        rows.into_iter()
            .map(|r| {
                let source = Source::parse(&r.source).ok_or_else(|| corrupt("source_link", &r.source))?;
                Ok(SourceCounts {
                    source,
                    linked: n(r.linked),
                    blocked: n(r.blocked),
                    records: n(r.records),
                    reviews: n(r.reviews),
                })
            })
            .collect()
    }

    /// An entity's links and blocked pairs, every source's.
    pub async fn source_links(&self, entity: EntityKind, id: i64) -> Result<Vec<StoredSourceLink>> {
        let sql = format!(
            "SELECT source, kind, external_id, state = 'blocked', method, confidence FROM source_link WHERE {} = ? ORDER BY id",
            target(entity)
        );
        let rows: Vec<(String, String, String, bool, String, f64)> =
            sqlx::query_as(audited(sql)).bind(id).fetch_all(self.reader()).await?;
        rows.into_iter()
            .map(|(source, kind, ext, blocked, method, confidence)| {
                let record = record_ref(&source, &kind, ext)?;
                let method = LinkMethod::parse(&method).ok_or_else(|| corrupt("source_link", &method))?;
                Ok(StoredSourceLink { link: SourceLink { entity, id, record, method, confidence }, blocked })
            })
            .collect()
    }

    /// Every kept record of one kind, every source's.
    pub async fn source_records(&self, kind: RecordKind) -> Result<Vec<(RecordRef, String)>> {
        let name = kind.as_str();
        let rows =
            sqlx::query!("SELECT source, external_id, payload FROM source_record WHERE kind = ? ORDER BY id", name)
                .fetch_all(self.reader())
                .await?;
        rows.into_iter()
            .map(|r| {
                let text = crate::packed::unpack(&r.payload).ok_or_else(|| corrupt("source_record", &r.external_id))?;
                Ok((record_ref(&r.source, name, r.external_id)?, text))
            })
            .collect()
    }

    /// Records things are linked to, but that were never fetched.
    pub async fn links_without_record(&self, source: Source, kind: RecordKind, limit: u32) -> Result<Vec<RecordRef>> {
        let (src, k, limit) = (source.as_str(), kind.as_str(), i64::from(limit));
        let ids = sqlx::query_scalar!(
            "SELECT DISTINCT l.external_id FROM source_link l
             WHERE l.source = ?1 AND l.kind = ?2 AND l.state = 'linked' AND NOT EXISTS (
               SELECT 1 FROM source_record r WHERE r.source = ?1 AND r.kind = ?2 AND r.external_id = l.external_id)
             ORDER BY l.external_id LIMIT ?3",
            src,
            k,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        ids.into_iter().map(|id| record_ref(src, k, id)).collect()
    }

    /// A kept record: its payload, and when it was fetched.
    pub async fn source_record(&self, r: &RecordRef) -> Result<Option<(String, chorus_domain::time::UnixMs)>> {
        let (source, kind, id) = (r.source.as_str(), r.kind.as_str(), r.external_id());
        let row = sqlx::query!(
            "SELECT payload, fetched_at FROM source_record WHERE source = ? AND kind = ? AND external_id = ?",
            source,
            kind,
            id
        )
        .fetch_optional(self.reader())
        .await?;
        row.map(|r| {
            let text = crate::packed::unpack(&r.payload).ok_or_else(|| corrupt("source_record", &id))?;
            Ok((text, chorus_domain::time::UnixMs(r.fetched_at)))
        })
        .transpose()
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_metadata::lookup::{Related, RelatedRecord, Stated};
    use chorus_metadata::model::{Facts, ReleaseField, ReleaseGroupField, Share};

    use super::*;
    use crate::testutil::{add_file, file, store};

    const GROUP: &str = "33333333-3333-4333-8333-333333333333";
    const RELEASE: &str = "11111111-1111-4111-8111-111111111111";
    const MBID_OTHER: &str = "22222222-2222-4222-8222-222222222222";
    const SONG: &str = "44444444-4444-4444-8444-444444444444";

    fn mb(kind: RecordKind, id: &str) -> RecordRef {
        RecordRef::new(Source::MusicBrainz, kind, id).unwrap()
    }

    /// A MusicBrainz release that says the album came out in Belgium and the song lasts 3:21.
    fn record() -> Record {
        Record {
            reference: mb(RecordKind::Release, RELEASE),
            facts: Facts::default(),
            tracks: vec![Facts {
                title: Some("Archangel (MB)".into()),
                length: Some(chorus_metadata::normal::Length::millis(201_000)),
                mbid: Some(SONG.into()),
                ..Facts::default()
            }],
            stated: vec![Stated {
                field: FieldId::Release(ReleaseField::Country),
                value: "BE".into(),
                share: Share::FULL,
            }],
            related: vec![RelatedRecord {
                relation: Related::Group,
                reference: mb(RecordKind::ReleaseGroup, GROUP),
                name: "Untrue".into(),
                credited_as: None,
                share: Share::FULL,
            }],
            payload: r#"{"id":"x"}"#.into(),
        }
    }

    struct Album {
        release: i64,
        song: i64,
    }

    async fn album(store: &Store) -> Album {
        let (song, _) = add_file(store, &file("Sync/U/1.opus", "Archangel", 1, Codec::Opus)).await;
        Album { release: text(store, "SELECT id FROM release").await.parse().unwrap(), song: song.raw() }
    }

    async fn text(store: &Store, sql: &str) -> String {
        sqlx::query_scalar(audited(format!("SELECT CAST(ifnull(({sql}), '') AS TEXT)")))
            .fetch_one(store.reader())
            .await
            .unwrap()
    }

    fn auto() -> Decision {
        Decision { actor: Actor::Auto, evidence: vec![], confidence: Some(0.95), scorer: None, features: None }
    }

    fn links(a: &Album) -> Vec<SourceLink> {
        let link = |entity, id, record| SourceLink { entity, id, record, method: LinkMethod::Isrc, confidence: 0.98 };
        vec![
            link(EntityKind::Release, a.release, mb(RecordKind::Release, RELEASE)),
            link(EntityKind::Recording, a.song, mb(RecordKind::Recording, SONG)),
        ]
    }

    async fn link(store: &Store, a: &Album, why: &Decision) -> Linked {
        let mut tx = store.write().await.unwrap();
        let done = tx.link_source((EntityKind::Release, a.release), &links(a), why).await.unwrap();
        tx.put_record_claims(&record()).await.unwrap();
        tx.commit().await.unwrap();
        done
    }

    /// Nobody can tell which edition this is, but the album's first year is known.
    #[tokio::test]
    async fn an_undated_edition_shows_the_albums_first_year() {
        let (store, _dir) = store().await;
        let a = album(&store).await;
        let group = text(&store, "SELECT release_group_id FROM release").await.parse().unwrap();
        let mut tx = store.write().await.unwrap();
        sqlx::query("UPDATE release SET date_year = NULL, date_month = NULL, date_day = NULL")
            .execute(tx.conn())
            .await
            .unwrap();
        let row = tx.put_payload(&mb(RecordKind::ReleaseGroup, GROUP), "{}").await.unwrap();
        let first = NewClaim {
            field: FieldId::ReleaseGroup(ReleaseGroupField::FirstDate),
            entity: group,
            value: "2007-11-05".into(),
            source: Source::MusicBrainz,
            share: Share::FULL,
        };
        tx.put_claims(Origin::Record(row), &[first]).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.album_rows(&[a.release]).await.unwrap()[0].year, Some(2007));
        assert_eq!(text(&store, "SELECT first_date FROM release_group").await, "2007-11-05");
    }

    const COUNTRY: &str = "SELECT country FROM release";
    const MBID: &str = "SELECT mbid FROM recording";

    #[tokio::test]
    async fn a_link_brings_claims_and_ids_and_its_undo_takes_them_away_for_good() {
        let (store, _dir) = store().await;
        let a = album(&store).await;
        let done = link(&store, &a, &auto()).await;
        assert_eq!((done.added, done.blocked, done.taken), (2, 0, 0));
        assert_eq!((text(&store, COUNTRY).await.as_str(), text(&store, MBID).await.as_str()), ("BE", SONG));
        let said = store.claims(EntityKind::Recording, a.song).await.unwrap();
        assert!(
            said.iter().any(|c| c.value == "201000" && c.record == Some(mb(RecordKind::Release, RELEASE))),
            "{said:?}"
        );
        assert_eq!(link(&store, &a, &auto()).await, Linked::default(), "linked once");
        // The server's log, 2026-12-14: a release naming one recording twice broke the whole match.
        let other = SourceLink { record: mb(RecordKind::Recording, GROUP), ..links(&a).remove(1) };
        let mut tx = store.write().await.unwrap();
        let twice = tx.link_source((EntityKind::Release, a.release), &[other.clone(), other], &auto()).await.unwrap();
        assert_eq!(twice.added, 1, "a pair named twice is one link");
        drop(tx);

        let mut tx = store.write().await.unwrap();
        tx.undo_event(done.event.unwrap(), &Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!((text(&store, COUNTRY).await, text(&store, MBID).await), (String::new(), String::new()));
        assert_eq!(text(&store, "SELECT COUNT(*) FROM match_label WHERE label = 0").await, "2");
        assert_eq!(link(&store, &a, &auto()).await.blocked, 2, "no rule makes the pair again");
        assert_eq!(text(&store, COUNTRY).await, "");

        let owner = Decision { actor: Actor::User(Id::from_raw(1)), ..auto() };
        assert_eq!(link(&store, &a, &owner).await.added, 2, "a person may");
        assert_eq!(text(&store, COUNTRY).await, "BE");
    }

    /// One song of a right album is wrong: only its link goes, and undoing that brings it back.
    #[tokio::test]
    async fn one_songs_link_is_lifted_alone() {
        let (store, _dir) = store().await;
        let a = album(&store).await;
        link(&store, &a, &auto()).await;
        let mut tx = store.write().await.unwrap();
        let made = tx.unlink_source(EntityKind::Recording, a.song, Source::MusicBrainz, &Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!((text(&store, MBID).await.as_str(), text(&store, COUNTRY).await.as_str()), ("", "BE"));
        let current = |claims: Vec<chorus_metadata::model::Claim>| {
            claims.into_iter().filter(|c| c.is_current() && c.source == Source::MusicBrainz).count()
        };
        assert_eq!(current(store.claims(EntityKind::Recording, a.song).await.unwrap()), 0);

        let mut tx = store.write().await.unwrap();
        tx.undo_event(made[0], &Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(text(&store, MBID).await, SONG);
        assert_eq!(current(store.claims(EntityKind::Recording, a.song).await.unwrap()), 3);
        assert_eq!(text(&store, "SELECT COUNT(*) FROM source_link WHERE state = 'blocked'").await, "0");
    }

    #[tokio::test]
    async fn a_question_stays_single_and_refusing_it_blocks_its_candidates() {
        let (store, _dir) = store().await;
        let a = album(&store).await;
        let subject = (EntityKind::Release, a.release);
        let ask = || [LinkCandidate { record: mb(RecordKind::Release, RELEASE), confidence: 0.6, shown: json!({}) }];
        let mut tx = store.write().await.unwrap();
        assert!(tx.open_link_review(subject, &ask(), &[]).await.unwrap());
        assert!(tx.open_link_review(subject, &ask(), &[]).await.unwrap());
        tx.commit().await.unwrap();
        assert_eq!(store.open_reviews().await.unwrap(), 1);
        let mut tx = store.write().await.unwrap();
        tx.unlink_source(subject.0, subject.1, Source::MusicBrainz, &Actor::User(Id::from_raw(1))).await.unwrap();
        assert!(!tx.open_link_review(subject, &ask(), &[]).await.unwrap(), "refused for good");
        let again = tx.unlink_source(subject.0, subject.1, Source::MusicBrainz, &Actor::Auto).await;
        assert!(matches!(again, Err(StoreError::NotFound(_))));
        tx.commit().await.unwrap();
        assert_eq!(store.open_reviews().await.unwrap(), 0);
        let links = store.source_links(EntityKind::Release, a.release).await.unwrap();
        assert!(links[0].blocked, "{links:?}");
    }

    /// Tidy up's "Is this album that release?": yes links it, no refuses it, both as one decision.
    #[tokio::test]
    async fn a_match_question_is_decided_like_any_other() {
        use chorus_domain::curation::{ReviewState, Verdict};
        let (store, _dir) = store().await;
        let a = album(&store).await;
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let shown = json!({"title": "Untrue", "artist": "Burial", "tracks": 13});
        let ask = [LinkCandidate { record: mb(RecordKind::Release, RELEASE), confidence: 0.6, shown }];
        tx.open_link_review((EntityKind::Release, a.release), &ask, &[]).await.unwrap();
        tx.commit().await.unwrap();
        let first =
            async || store.reviews(crate::ReviewFilter { limit: 5, ..Default::default() }).await.unwrap().0.remove(0);
        let item = first().await;
        assert_eq!(item.candidates, ask, "the item says what it proposes");
        let mut tx = store.write().await.unwrap();
        let done = tx.decide_review(item.id, Verdict::Accept, user).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(first().await.state, ReviewState::Accepted);
        assert_eq!(text(&store, "SELECT mbid FROM release").await, RELEASE);
        // Taken back, the pair is refused; asked again, "no" refuses it as well.
        let mut tx = store.write().await.unwrap();
        tx.undo_event(done.event().expect("an undoable link"), &Actor::User(user)).await.unwrap();
        let other = [LinkCandidate { record: mb(RecordKind::Release, MBID_OTHER), ..ask[0].clone() }];
        assert!(!tx.open_link_review((EntityKind::Release, a.release), &ask, &[]).await.unwrap());
        assert!(tx.open_link_review((EntityKind::Release, a.release), &other, &[]).await.unwrap());
        tx.commit().await.unwrap();
        let open = first().await;
        let mut tx = store.write().await.unwrap();
        let done = tx.decide_review(open.id, Verdict::Reject, user).await.unwrap();
        assert_eq!(done, crate::ReviewOutcome::KeptApart);
        assert!(!tx.open_link_review((EntityKind::Release, a.release), &other, &[]).await.unwrap(), "for good");
        tx.commit().await.unwrap();
        assert_eq!(text(&store, "SELECT mbid FROM release").await, "");
    }

    #[tokio::test]
    async fn a_release_is_asked_about_once_until_its_tracks_change() {
        let (store, _dir) = store().await;
        let a = album(&store).await;
        let now = chorus_domain::time::UnixMs(i64::MAX / 2);
        let due = store.releases_to_ask(Source::MusicBrainz, now, 10).await.unwrap();
        assert_eq!(due.iter().map(|d| d.release).collect::<Vec<_>>(), [a.release]);
        let facts = store.release_facts(a.release).await.unwrap().unwrap();
        assert_eq!((facts.query.facts.title.as_deref(), facts.recordings.len()), (Some("Untrue"), 1));
        assert_eq!(facts.query.tracks[0].title.as_deref(), Some("Archangel"));
        let mut tx = store.write().await.unwrap();
        tx.put_lookup(Source::MusicBrainz, &due[0].key, LookupAnswer::Linked).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.releases_to_ask(Source::MusicBrainz, now, 10).await.unwrap(), vec![]);
        add_file(&store, &file("Sync/U/2.opus", "Near Dark", 2, Codec::Opus)).await;
        assert_eq!(store.releases_to_ask(Source::MusicBrainz, now, 10).await.unwrap().len(), 1);
        // Nothing found is due again later, not now.
        let key = store.releases_to_ask(Source::MusicBrainz, now, 10).await.unwrap().remove(0).key;
        let mut tx = store.write().await.unwrap();
        tx.put_lookup(Source::MusicBrainz, &key, LookupAnswer::NotFound).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(
            store.releases_to_ask(Source::MusicBrainz, chorus_domain::time::UnixMs(0), 10).await.unwrap(),
            vec![]
        );
        assert_eq!(store.releases_to_ask(Source::MusicBrainz, now, 10).await.unwrap().len(), 1);
    }
}
