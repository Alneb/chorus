//! Undoing a merge or an edit: its steps backwards, and telling every device.

use chorus_domain::change::{Change, Op};
use chorus_domain::id::Id;
use chorus_domain::identity::Evidence;
use serde_json::Value;

use super::refs::{known_column, known_table};
use super::rows::{audited, bind_value};
use super::{Actor, Decision, LATER, MergeKind, Step, corrupt, edit};
use crate::{Result, StoreError, WriteTx};

/// A row an undo puts back may meet one a later change made: that is an answer, not a fault.
fn in_its_place(e: StoreError) -> StoreError {
    if e.is_unique_violation() { StoreError::Refused(LATER.into()) } else { e }
}

impl WriteTx {
    /// Reverse a merge: every step backwards, then the redirect goes, the event is marked undone
    /// by a new `split` event, and the pair becomes a negative training label (§6), which also
    /// keeps the identify stage from merging it again. Returns the new event's id.
    ///
    /// Refused (the caller's mistake, not corruption): an event already undone, one with nothing
    /// to undo (a split), and a merge whose survivor was itself merged away since: its rows now
    /// live elsewhere, so that later merge has to be undone first.
    pub async fn undo_event(&mut self, event: i64, actor: &Actor) -> Result<i64> {
        self.undo_any(event, actor, false).await
    }

    /// Undo a server-setting change (admins; design/SETTINGS.md). Other events are "not found".
    /// An undo that would move a locked setting is refused (`Conflict`; nothing is written once
    /// the caller drops the transaction).
    pub async fn undo_setting(&mut self, event: i64, actor: &Actor) -> Result<i64> {
        let undone = self.undo_any(event, actor, true).await?;
        self.refuse_if_locked_settings_moved().await?;
        Ok(undone)
    }

    async fn undo_any(&mut self, event: i64, actor: &Actor, only_settings: bool) -> Result<i64> {
        self.defer_foreign_keys().await?;
        let row =
            sqlx::query!(r#"SELECT kind, payload, undo, undone_by, evidence, features FROM event WHERE id = ?"#, event)
                .fetch_optional(self.conn())
                .await?
                .ok_or(StoreError::NotFound("event"))?;
        // A user's own mark undoes through `undo_mark`, by its owner (semantic, with sink jobs);
        // a server setting through `undo_setting`, by an admin.
        let wanted = if only_settings {
            row.kind == "setting"
        } else {
            !matches!(row.kind.as_str(), "mark" | "setting" | "playlist")
        };
        if !wanted {
            return Err(StoreError::NotFound("event"));
        }
        if row.undone_by.is_some() {
            return Err(StoreError::Refused("this event is already undone".into()));
        }
        let undo = row.undo.ok_or_else(|| StoreError::Refused("this event has nothing to undo".into()))?;
        let steps: Vec<Step> = serde_json::from_str(&undo).map_err(|e| corrupt("event", &e))?;
        let payload: Value = serde_json::from_str(&row.payload).map_err(|e| corrupt("event", &e))?;
        if row.kind == "merge" {
            self.refuse_if_survivor_moved(&payload).await?;
        }
        if edit::is_edit(&row.kind) {
            self.refuse_if_genre_changed(&payload).await?;
        }
        let split_off = row.kind == "separate" && payload["review"].is_null();
        for (i, step) in steps.iter().enumerate().rev() {
            if i == 0 && split_off {
                // The split-off entity goes last, once nothing else points at it.
                self.refuse_if_split_used(&payload).await?;
            }
            self.reverse(step, event).await.map_err(in_its_place)?;
        }
        let why = Decision {
            actor: actor.clone(),
            evidence: vec![Evidence::User],
            confidence: None,
            scorer: None,
            features: None,
        };
        let split = self
            .write_event(
                &crate::library::public_id(),
                "split",
                actor,
                &serde_json::json!({"undoes": event}),
                &why,
                None,
            )
            .await?;
        sqlx::query!("UPDATE event SET undone_by = ? WHERE id = ?", split, event).execute(self.conn()).await?;
        if row.kind == "merge" {
            self.after_unmerge(&payload, &steps, &row.evidence, row.features.as_deref()).await?;
        }
        if row.kind == "link_source" {
            self.after_link_undo(&payload).await?;
        }
        if edit::is_edit(&row.kind) {
            self.after_edit_undo(&payload).await?;
        }
        if row.kind == "separate" {
            self.after_separate_undo(&payload).await?;
        }
        Ok(split)
    }

    async fn after_unmerge(
        &mut self,
        payload: &Value,
        steps: &[Step],
        evidence: &str,
        features: Option<&str>,
    ) -> Result<()> {
        let kind = payload["entity"].as_str().and_then(MergeKind::parse);
        if kind == Some(MergeKind::Genre) {
            // Only people merge genres: there is no rule to teach, and no claim to weigh again.
            return self.refuse_if_genre_name_taken(payload).await;
        }
        self.label_pair(payload, evidence, features).await?;
        if let Some(claimed) = kind.and_then(MergeKind::claimed) {
            for id in ["from", "into"].into_iter().filter_map(|side| payload[side].as_i64()) {
                self.touch_claimed(claimed, id).await?;
            }
        }
        self.record_unmerge(payload).await?;
        self.record_artist_unmerge(payload).await?;
        self.record_split(steps).await
    }

    /// A merge's survivor that was merged away since (an undone later merge leaves no redirect).
    async fn refuse_if_survivor_moved(&mut self, payload: &Value) -> Result<()> {
        let entity = payload["entity"].as_str().unwrap_or_default();
        let into = payload["into"].as_i64().ok_or_else(|| corrupt("event", payload))?;
        let later = sqlx::query_scalar!(
            r#"SELECT e.uuid AS "uuid!: String" FROM redirect r JOIN event e ON e.id = r.event_id
               WHERE r.entity = ? AND r.old_id = ?"#,
            entity,
            into
        )
        .fetch_optional(self.conn())
        .await?;
        match later {
            Some(uuid) => {
                Err(StoreError::Refused(format!("the survivor was merged away since; undo event {uuid} first")))
            }
            None => Ok(()),
        }
    }

    /// A negative label for an undone merge: the pair's uuids, sorted.
    async fn label_pair(&mut self, payload: &Value, evidence: &str, features: Option<&str>) -> Result<()> {
        let entity = payload["entity"].as_str().unwrap_or_default();
        let (from, into) = (payload["from"].as_i64().unwrap_or_default(), payload["into"].as_i64().unwrap_or_default());
        let Some(table) = known_table(entity) else { return Err(corrupt("event", &entity)) };
        let sql = format!("SELECT uuid FROM \"{table}\" WHERE id IN (?, ?) ORDER BY uuid");
        let uuids: Vec<String> = sqlx::query_scalar(audited(sql)).bind(from).bind(into).fetch_all(self.conn()).await?;
        let subjects = serde_json::to_string(&uuids).unwrap_or_default();
        let features = features.unwrap_or(evidence);
        let (kind, now) = (format!("merge_{entity}"), self.now().0);
        sqlx::query!(
            "INSERT INTO match_label (kind, subjects, features, label, source, created_at) VALUES (?, ?, ?, 0, 'undo', ?)",
            kind,
            subjects,
            features,
            now
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    async fn record_unmerge(&mut self, payload: &Value) -> Result<()> {
        let (from, into) = (payload["from"].as_i64().unwrap_or_default(), payload["into"].as_i64().unwrap_or_default());
        if payload["entity"] == "recording" {
            self.record_songs([from, into]);
            for album in self.releases_of(&[from, into]).await? {
                self.record(Change::Release { id: Id::from_raw(album), op: Op::Upsert });
            }
        }
        // Each album shows its editions, so all of them hear that one came or went.
        let albums = match payload["entity"].as_str() {
            Some("release") => {
                sqlx::query_scalar("SELECT DISTINCT release_group_id FROM release WHERE id IN (?, ?)")
                    .bind(from)
                    .bind(into)
                    .fetch_all(self.conn())
                    .await?
            }
            Some("release_group") => vec![into],
            _ => Vec::new(),
        };
        for album in albums {
            for edition in self.release_ids_where("release_group_id", album).await? {
                self.record(Change::Release { id: Id::from_raw(edition), op: Op::Upsert });
            }
        }
        Ok(())
    }

    /// After an undone artist merge: both artists and what they are credited on.
    async fn record_artist_unmerge(&mut self, payload: &Value) -> Result<()> {
        if payload["entity"] == "artist" {
            let both = ["from", "into"].map(|key| payload[key].as_i64().unwrap_or_default());
            for artist in both {
                self.record_credited(artist).await?;
            }
            // Their albums may have come or gone since the merge.
            self.settle_artist_marks(Some(&both)).await?;
        }
        Ok(())
    }

    async fn reverse(&mut self, step: &Step, event: i64) -> Result<()> {
        match step {
            Step::Moved { table, column, from, keys } => {
                let t = known_table(table).ok_or_else(|| corrupt("event", &table))?;
                let c = known_column(t, column).ok_or_else(|| corrupt("event", &column))?;
                let shape = self.shape(t).await?;
                let sql = format!("UPDATE \"{t}\" SET \"{c}\" = ? WHERE {}", shape.key_where());
                for k in keys {
                    let mut q = sqlx::query(audited(sql.clone())).bind(*from);
                    for col in &shape.key {
                        q = bind_value(q, k.get(col).unwrap_or(&Value::Null), shape.is_blob(col));
                    }
                    q.execute(self.conn()).await?;
                }
            }
            Step::Updated { table, key, before } => {
                let t = known_table(table).ok_or_else(|| corrupt("event", &table))?;
                let shape = self.shape(t).await?;
                let cols: Vec<&String> = before.keys().filter(|k| shape.columns.iter().any(|(c, _)| c == *k)).collect();
                if cols.len() != before.len() || cols.is_empty() {
                    return Err(corrupt("event", &table));
                }
                let set = cols.iter().map(|c| format!("\"{c}\" = ?")).collect::<Vec<_>>().join(", ");
                let sql = format!("UPDATE \"{t}\" SET {set} WHERE {}", shape.key_where());
                let mut q = sqlx::query(audited(sql));
                for c in &cols {
                    q = bind_value(q, &before[c.as_str()], shape.is_blob(c));
                }
                for col in &shape.key {
                    q = bind_value(q, key.get(col).unwrap_or(&Value::Null), shape.is_blob(col));
                }
                q.execute(self.conn()).await?;
            }
            Step::Respelled(it) => it.undo(self).await?,
            Step::Deleted { table, row } => {
                let t = known_table(table).ok_or_else(|| corrupt("event", &table))?;
                let shape = self.shape(t).await?;
                self.insert_row(&shape, row).await?;
            }
            Step::Inserted { table, keys } => self.delete_rows(table, keys).await?,
            Step::Repointed { entity, old_ids, from } => {
                let list = serde_json::to_string(old_ids).unwrap_or_default();
                sqlx::query!(
                    "UPDATE redirect SET new_id = ? WHERE entity = ? AND old_id IN (SELECT value FROM json_each(?))",
                    from,
                    entity,
                    list
                )
                .execute(self.conn())
                .await?;
            }
            Step::Redirected { entity, old_id } => {
                // Its own redirect, also when it had to make room ([`WriteTx::clear_redirects_of`]).
                sqlx::query("DELETE FROM redirect WHERE entity = ? AND event_id = ? AND (old_id = ? OR old_id < 0)")
                    .bind(entity)
                    .bind(event)
                    .bind(old_id)
                    .execute(self.conn())
                    .await?;
            }
        }
        Ok(())
    }
}
