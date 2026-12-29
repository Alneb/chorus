//! Links between library entities and the sources' records (`source_link`, METADATA.md §10–§11).
//!
//! * One decision links several things at once (an album, its edition, its recordings): **one
//!   event**, one undo ([`WriteTx::link_source`]).
//! * A link whose reason is gone lapses ([`WriteTx::lapse_song_link`]): nothing is refused.
//! * An undone or lifted link leaves `blocked` rows: no rule makes that pair again (a person may),
//!   and the pair becomes a negative training label.
//! * Linking to MusicBrainz also fills an empty `mbid` column. One another entity already has is
//!   left alone (counted as `taken`): that is a duplicate in the library, a question for identify.
//! * Claims follow links ([`WriteTx::put_record_claims`]): a record states things only about what
//!   is linked to it, so lifting a link supersedes them.

use chorus_domain::change::{Change, Op};
use chorus_domain::id::Id;
use chorus_domain::time::UnixMs;
use chorus_metadata::lookup::Record;
use chorus_metadata::model::{EntityKind, FieldId, LinkMethod, RecordKind, RecordRef, RecordingField, Share, Source};
use serde_json::{Value, json};

use super::edit::obj;
use super::{Actor, Decision, Evidence, Step, WriteTx, audited, corrupt};
use crate::browse::u64_of;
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

/// A candidate kept with a `match_mb` or `identify_file` review item, so the inbox shows it without asking again.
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

/// Whether a link made for this reason also gives its entity the record's MBID. A scan puts a file with that MBID to the
/// song that has it: too much for an id only a match told [G-307] (`told`), and for a song that is one of several alike or
/// isn't as long to the second (`weak`), of which only the artists are sure.
fn gives_mbid(entity: EntityKind, why: &Decision) -> bool {
    let says = |key: &str| why.features.as_ref().is_some_and(|f| !f[key].is_null());
    !says("told") && !(entity == EntityKind::Recording && says("weak"))
}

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
            if l.entity == EntityKind::Artist && l.method != LinkMethod::Text {
                self.drop_artist_guess(Id::from_raw(l.id), l.record.source).await?;
            }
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
            if gives_mbid(l.entity, why) {
                done.taken += usize::from(!self.fill_mbid(l, &mut steps).await?);
            }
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
                _ => made.push(self.lift_link((entity, id), row, &record, &Decision::by_hand(actor), true).await?),
            }
        }
        Ok(made)
    }

    /// Take a link back, and with `refuse` keep the pair from being linked again.
    pub(crate) async fn lift_link(
        &mut self,
        (entity, id): (EntityKind, i64),
        row: i64,
        record: &RecordRef,
        why: &Decision,
        refuse: bool,
    ) -> Result<i64> {
        let named = json!([[entity.as_str(), id, record.kind.as_str(), record.external_id()]]);
        let payload = json!({"entity": entity.as_str(), "id": id, "action": UNLINK, "source": record.source.as_str(),
                             "links": named, "at": self.now().0});
        let event = self.link_event(&payload, why).await?;
        let mut steps = Vec::new();
        self.delete_link_row(row, &mut steps).await?;
        self.clear_mbid(entity, id, record, &mut steps).await?;
        if !refuse {
            self.save_steps(event, &steps).await?;
            self.unsaid(&payload).await?;
            return Ok(event);
        }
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
            // A row that is there again is the one the link took the place of, as it was.
            if self.link_state(&l).await?.is_none() {
                self.write_link(&l, BLOCKED, None, None).await?;
            }
        }
        self.after_lifted(payload).await
    }

    /// The links of `payload` are gone and their pairs blocked: drop what the source said, label them.
    async fn after_lifted(&mut self, payload: &Value) -> Result<()> {
        self.unsaid(payload).await?;
        self.label_link(payload, false, "undo").await
    }

    /// What the source said through the links of `payload` counts no more.
    async fn unsaid(&mut self, payload: &Value) -> Result<()> {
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
            if row.entity == EntityKind::Recording && row.record.source == Source::MusicBrainz {
                self.drop_relations(row.id, row.record.external_id()).await?;
            }
            self.touch_claimed(row.entity, row.id).await?;
            self.record_linked(row.entity, row.id);
        }
        Ok(())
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

    /// The source has nothing newer under this id (it is gone there, or goes by another one now): what is
    /// kept stays, and isn't asked about again until it is old once more.
    pub async fn record_looked_at(&mut self, r: &RecordRef) -> Result<()> {
        let (source, kind, id, now) = (r.source.as_str(), r.kind.as_str(), r.external_id(), self.now().0);
        sqlx::query!(
            "UPDATE source_record SET fetched_at = ? WHERE source = ? AND kind = ? AND external_id = ?",
            now,
            source,
            kind,
            id
        )
        .execute(self.conn())
        .await?;
        Ok(())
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
            match self.link_state(&l).await? {
                Some((_, true)) => {}
                None => kept.push(c),
                // Answered already: it is this one.
                Some((_, false)) => return self.close_link_review(entity, id, "expired").await.map(|_| false),
            }
        }
        self.close_link_review(entity, id, "expired").await?;
        let Some(best) = kept.first() else { return Ok(false) };
        let features = json!({"candidates": kept.iter().copied().map(stored_candidate).collect::<Vec<_>>()});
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

    /// chorus asks `source` for albums and songs in a better way than before, named `way`: those it didn't have are
    /// due again, once, and so are the albums it has without some song of ours. How often each was missed stays, and with it the wait after the next miss.
    pub async fn ask_anew(&mut self, source: Source, way: &str) -> Result<u64> {
        let due = sqlx::query(
            "UPDATE lookup_cache SET check_again_at = 0
             WHERE source = ?1 AND (
               outcome = 'not_found' AND (query_key BETWEEN 'recording:' AND 'recording;' OR query_key BETWEEN 'release:' AND 'release;')
               OR outcome = 'linked' AND query_key BETWEEN 'release:' AND 'release;' AND EXISTS (
                 SELECT 1 FROM release r JOIN track t ON t.release_id = r.id WHERE r.uuid = substr(query_key, 9, 36)
                   AND NOT EXISTS (SELECT 1 FROM source_link l WHERE l.recording_id = t.recording_id AND l.source = ?1)))",
        )
        .bind(source.as_str())
        .execute(self.conn())
        .await?
        .rows_affected();
        self.put_lookup(source, way, LookupAnswer::Linked).await?;
        Ok(due)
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

    pub(crate) async fn links_of(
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

/// A candidate as [`link_candidates`] reads it back.
pub(crate) fn stored_candidate(c: &LinkCandidate) -> Value {
    json!({"source": c.record.source.as_str(), "kind": c.record.kind.as_str(), "id": c.record.external_id(),
           "confidence": c.confidence, "shown": c.shown})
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
    /// Whether what `source` answered to this question still holds: it isn't to be asked again yet.
    pub async fn lookup_is_kept(&self, source: Source, key: &str) -> Result<bool> {
        let kept = sqlx::query_scalar::<_, i64>(
            "SELECT 1 FROM lookup_cache WHERE source = ? AND query_key = ? AND (outcome <> 'not_found' OR check_again_at > ?)",
        )
        .bind(source.as_str())
        .bind(key)
        .bind(crate::now().0)
        .fetch_optional(self.reader())
        .await?;
        Ok(kept.is_some())
    }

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
        rows.into_iter()
            .map(|r| {
                let source = Source::parse(&r.source).ok_or_else(|| corrupt("source_link", &r.source))?;
                Ok(SourceCounts {
                    source,
                    linked: u64_of(r.linked),
                    blocked: u64_of(r.blocked),
                    records: u64_of(r.records),
                    reviews: u64_of(r.reviews),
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

    /// When a source last had nothing to say to this question ([`WriteTx::put_lookup`]).
    pub async fn found_nothing_at(&self, source: Source, key: &str) -> Result<Option<UnixMs>> {
        let at: Option<i64> = sqlx::query_scalar(
            "SELECT looked_up_at FROM lookup_cache WHERE source = ? AND query_key = ? AND outcome = 'not_found'",
        )
        .bind(source.as_str())
        .bind(key)
        .fetch_optional(self.reader())
        .await?;
        Ok(at.map(UnixMs))
    }

    /// Every kept record of one kind, every source's.
    pub async fn source_records(&self, kind: RecordKind, since: UnixMs) -> Result<Vec<(RecordRef, String, UnixMs)>> {
        let name = kind.as_str();
        // The sources are named for the index, which begins with them: without, every record of every kind was read.
        let sources: Vec<&str> = Source::ALL.iter().map(|s| s.as_str()).collect();
        let rows: Vec<(String, String, Vec<u8>, i64)> = sqlx::query_as(
            "SELECT source, external_id, payload, fetched_at FROM source_record
              WHERE source IN (SELECT value FROM json_each(?)) AND kind = ? AND fetched_at >= ? ORDER BY id",
        )
        .bind(serde_json::Value::from(sources).to_string())
        .bind(name)
        .bind(since.0)
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|(source, id, payload, at)| {
                let text = crate::packed::unpack(&payload).ok_or_else(|| corrupt("source_record", &id))?;
                Ok((record_ref(&source, name, id)?, text, UnixMs(at)))
            })
            .collect()
    }

    /// Records things are linked to that never told them anything: never fetched, or kept since before the link.
    pub async fn links_unheard(&self, source: Source, kind: RecordKind, limit: u32) -> Result<Vec<RecordRef>> {
        let (src, k, limit) = (source.as_str(), kind.as_str(), i64::from(limit));
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT l.external_id FROM source_link l
             LEFT JOIN source_record r ON r.source = ?1 AND r.kind = ?2 AND r.external_id = l.external_id
             WHERE l.source = ?1 AND l.kind = ?2 AND l.state = 'linked' AND NOT EXISTS (
               SELECT 1 FROM claim c WHERE c.record_id = r.id
                 AND c.artist_id IS l.artist_id AND c.release_group_id IS l.release_group_id)
             ORDER BY l.external_id LIMIT ?3",
        )
        .bind(src)
        .bind(k)
        .bind(limit)
        .fetch_all(self.reader())
        .await?;
        ids.into_iter().map(|id| record_ref(src, k, id)).collect()
    }

    /// Records things are linked to that were fetched before `before`, the oldest first [G-334].
    pub async fn records_older(&self, source: Source, before: UnixMs, limit: u32) -> Result<Vec<RecordRef>> {
        let (src, limit) = (source.as_str(), i64::from(limit));
        let rows = sqlx::query!(
            "SELECT r.kind, r.external_id FROM source_record r
             WHERE r.source = ?1 AND r.fetched_at < ?2 AND EXISTS (
               SELECT 1 FROM source_link l WHERE l.source = r.source AND l.kind = r.kind
                 AND l.external_id = r.external_id AND l.state = 'linked')
             ORDER BY r.fetched_at, r.id LIMIT ?3",
            src,
            before.0,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(|r| record_ref(src, &r.kind, r.external_id)).collect()
    }

    /// A kept record: its payload, and when it was fetched.
    pub async fn source_record(&self, r: &RecordRef) -> Result<Option<(String, UnixMs)>> {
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
            Ok((text, UnixMs(r.fetched_at)))
        })
        .transpose()
    }
}

#[cfg(test)]
#[path = "source_link_tests.rs"]
mod tests;
