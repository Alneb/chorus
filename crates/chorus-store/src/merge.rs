//! Merging two library entities, and undoing it.
//!
//! A merge moves **every row that references** the merged-away entity to the survivor: nothing
//! is lost to a cascade. Listens, likes, playlist entries, copies, ids and names follow. Rows
//! that can't move because the survivor already has their twin (its own primary alias, a second
//! rating by the same user) are deleted, and kept whole in the undo log. Then the old row goes,
//! a `redirect` keeps its id and uuid resolving, and one `event` records who merged what, on which
//! evidence, with the exact steps to reverse it.
//!
//! The referencing tables are listed by hand (`merge/refs.rs`); a test compares the lists with the schema's foreign keys, so a new table that
//! points at a recording fails the build's tests until the merge knows about it.
//!
//! Rows are handled generically: their columns come from `pragma_table_info`, rows travel as JSON
//! objects (BLOB columns as hex, which STRICT tables make unambiguous), and a row is found again
//! by its primary key (or rowid). Only names from the lists above are ever put into SQL text.

use chorus_domain::change::{Change, Op};
use chorus_domain::id::Id;
use chorus_domain::identity::Evidence;
use chorus_metadata::model::EntityKind;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{Result, StoreError, WriteTx};

mod credits;
mod refs;
mod rows;
mod undo;

use refs::{ARTIST_REFS, GENRE_REFS, GROUP_REFS, Move, OTHER_MOVES, RECORDING_REFS, RELEASE_REFS, Ref, TRACK_REFS};
use rows::audited;

chorus_domain::wire_enum! {
    /// What can be merged (`redirect.entity`).
    pub enum MergeKind {
        Recording = "recording",
        ReleaseGroup = "release_group",
        Release = "release",
        Track = "track",
        Artist = "artist",
        Genre = "genre",
    }
}

impl MergeKind {
    const fn table(self) -> &'static str {
        match self {
            Self::Recording => "recording",
            Self::ReleaseGroup => "release_group",
            Self::Release => "release",
            Self::Track => "track",
            Self::Artist => "artist",
            Self::Genre => "genre",
        }
    }

    /// The entity whose claims a merge of this kind moves; no source claims anything of a genre.
    const fn claimed(self) -> Option<EntityKind> {
        match self {
            Self::Recording => Some(EntityKind::Recording),
            Self::ReleaseGroup => Some(EntityKind::ReleaseGroup),
            Self::Release => Some(EntityKind::Release),
            Self::Track => Some(EntityKind::Track),
            Self::Artist => Some(EntityKind::Artist),
            Self::Genre => None,
        }
    }

    const fn refs(self) -> &'static [Ref] {
        match self {
            Self::Recording => RECORDING_REFS,
            Self::ReleaseGroup => GROUP_REFS,
            Self::Release => RELEASE_REFS,
            Self::Track => TRACK_REFS,
            Self::Artist => ARTIST_REFS,
            Self::Genre => GENRE_REFS,
        }
    }
}

/// Who made a change (`event.actor`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Actor {
    Scan,
    Auto,
    User(Id<chorus_domain::entity::User>),
    Provider(String),
}

impl Actor {
    fn as_text(&self) -> String {
        match self {
            Self::Scan => "scan".into(),
            Self::Auto => "auto".into(),
            Self::User(u) => format!("user:{}", u.raw()),
            Self::Provider(p) => format!("provider:{p}"),
        }
    }

    /// Read `event.actor` back; `None` for text the schema's CHECK would refuse.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "scan" => Some(Self::Scan),
            "auto" => Some(Self::Auto),
            _ => match text.split_once(':')? {
                ("user", id) => id.parse().ok().map(|id| Self::User(Id::from_raw(id))),
                ("provider", name) if !name.is_empty() => Some(Self::Provider(name.to_owned())),
                _ => None,
            },
        }
    }

    /// The kind, without the detail (the journal's filter).
    pub const fn kind(&self) -> chorus_domain::curation::ActorKind {
        use chorus_domain::curation::ActorKind;
        match self {
            Self::Scan => ActorKind::Scan,
            Self::Auto => ActorKind::Auto,
            Self::User(_) => ActorKind::User,
            Self::Provider(_) => ActorKind::Provider,
        }
    }
}

/// Why a merge happens: stored with its event.
#[derive(Debug, Clone)]
pub struct Decision {
    pub actor: Actor,
    pub evidence: Vec<Evidence>,
    pub confidence: Option<f64>,
    pub scorer: Option<&'static str>,
    /// The learned scorer's input (Organiser AI).
    pub features: Option<Value>,
}

impl Decision {
    /// A person's decision, made by hand: no score, the person is the evidence.
    pub fn by_hand(actor: &Actor) -> Self {
        Self { actor: actor.clone(), evidence: vec![Evidence::User], confidence: None, scorer: None, features: None }
    }

    /// The rules' own decision ([`chorus_domain::identity`]).
    pub(crate) fn by_rule(evidence: Vec<Evidence>, confidence: f64) -> Self {
        Self {
            actor: Actor::Auto,
            features: Some(serde_json::to_value(&evidence).unwrap_or_default()),
            evidence,
            confidence: Some(confidence),
            scorer: Some(chorus_domain::identity::SCORER),
        }
    }
}

const LATER: &str = "a later change stands in its place: undo that one first";

#[path = "edit.rs"]
mod edit;
pub use edit::Edit;
#[path = "relate.rs"]
mod relate;
pub use relate::Relation;
#[path = "separate.rs"]
mod separate;
pub use separate::{Separate, SeparateCopies};
#[path = "playlist_journal.rs"]
mod playlist_journal;
#[path = "reject.rs"]
mod reject;
#[path = "separate_artist.rs"]
mod separate_artist;
pub use playlist_journal::{EntryEdit, PlaylistEditRow};
#[path = "credit_rule.rs"]
mod credit_rule;
pub use credit_rule::CreditRuleRow;
#[path = "genre_edit.rs"]
mod genre_edit;
pub use genre_edit::GenresFor;
use genre_edit::Respelled;
#[path = "mark.rs"]
mod mark;
#[path = "server_settings.rs"]
mod server_settings;
#[path = "source_link.rs"]
mod source_link;
pub(crate) use mark::Journal;
pub use mark::{Mark, MarkEvent};
pub use server_settings::SettingEvent;
pub use source_link::{LinkCandidate, Linked, LookupAnswer, SourceCounts, SourceLink, StoredSourceLink};
pub(crate) use source_link::{link_candidates, stored_candidate};

/// One step of a merge, as needed to reverse it. Replayed backwards by [`WriteTx::undo_event`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub(crate) enum Step {
    /// These rows (found by their keys *after* the move) had `column = from`.
    Moved { table: String, column: String, from: i64, keys: Vec<Map<String, Value>> },
    /// This row was deleted.
    Deleted { table: String, row: Map<String, Value> },
    /// These rows were added.
    Inserted { table: String, keys: Vec<Map<String, Value>> },
    /// Redirects that pointed at `from` were re-pointed (merge chains stay one hop).
    Repointed { entity: String, old_ids: Vec<i64>, from: i64 },
    /// The redirect for `old_id` was written.
    Redirected { entity: String, old_id: i64 },
    /// A manual edit changed this row (found by `key`); `before` holds the old values of the
    /// columns it changed (MANUAL-EDITS.md).
    Updated { table: String, key: Map<String, Value>, before: Map<String, Value> },
    /// The genres somebody set for an artist, an album or a song name another one since a merge. Set again later, they
    /// stay.
    Respelled(Respelled),
}

pub(crate) fn corrupt(table: &'static str, value: &impl ToString) -> StoreError {
    StoreError::Corrupt { table, column: "undo", value: value.to_string() }
}

impl WriteTx {
    /// Merge `from` into `into`; returns the event id. Both must exist and differ.
    pub async fn merge(&mut self, kind: MergeKind, from: i64, into: i64, why: &Decision) -> Result<i64> {
        self.merge_after(kind, from, into, why, Vec::new()).await
    }

    /// A merge that `steps` prepared: undoing it takes them back too.
    pub(crate) async fn merge_after(
        &mut self,
        kind: MergeKind,
        from: i64,
        into: i64,
        why: &Decision,
        mut steps: Vec<Step>,
    ) -> Result<i64> {
        self.defer_foreign_keys().await?;
        // The event comes first: every redirect the merge writes points at it.
        let payload = serde_json::json!({"entity": kind.as_str(), "from": from, "into": into});
        let event = self.write_event(&crate::library::public_id(), "merge", &why.actor, &payload, why, None).await?;
        self.merge_rows(kind, from, into, event, &mut steps).await?;
        self.save_steps(event, &steps).await?;
        Ok(event)
    }

    /// The undo log of an event, once its steps are known.
    async fn save_steps(&mut self, event: i64, steps: &[Step]) -> Result<()> {
        let undo = serde_json::to_string(steps).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        sqlx::query!("UPDATE event SET undo = ? WHERE id = ?", undo, event).execute(self.conn()).await?;
        Ok(())
    }

    /// Check foreign keys at commit, not per statement: a track moves to another release in two
    /// steps (its disc, then its release), and the composite key holds only after both. Cleared
    /// by SQLite at the end of the transaction.
    async fn defer_foreign_keys(&mut self) -> Result<()> {
        sqlx::query("PRAGMA defer_foreign_keys = ON").execute(self.conn()).await?;
        Ok(())
    }

    pub(crate) async fn write_event(
        &mut self,
        uuid: &str,
        kind: &str,
        actor: &Actor,
        payload: &Value,
        why: &Decision,
        undo: Option<&str>,
    ) -> Result<i64> {
        let evidence = serde_json::to_string(&why.evidence).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        let features = why.features.as_ref().map(Value::to_string);
        let (at, actor, payload) = (self.now().0, actor.as_text(), payload.to_string());
        Ok(sqlx::query_scalar!(
            r#"INSERT INTO event (uuid, at, actor, kind, payload, evidence, features, scorer, confidence, undo)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id AS "id!: i64""#,
            uuid,
            at,
            actor,
            kind,
            payload,
            evidence,
            features,
            why.scorer,
            why.confidence,
            undo
        )
        .fetch_one(self.conn())
        .await?)
    }

    /// The body of a merge: move references, delete `from`, redirect it (under `event`).
    /// Boxed: a recording merge merges colliding tracks with the same routine.
    fn merge_rows<'a>(
        &'a mut self,
        kind: MergeKind,
        from: i64,
        into: i64,
        event: i64,
        steps: &'a mut Vec<Step>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + 'a>> {
        Box::pin(async move {
            if from == into {
                return Err(StoreError::Corrupt {
                    table: kind.table(),
                    column: "id",
                    value: format!("merge {from} into itself"),
                });
            }
            // Before tracks merge: an album that had both songs has one less then.
            let touched_releases = match kind {
                MergeKind::Recording => self.releases_of(&[from, into]).await?,
                _ => Vec::new(),
            };
            if kind == MergeKind::Recording {
                self.merge_colliding_tracks(from, into, event, steps).await?;
                self.keep_tag_key(from, into, steps).await?;
                self.choose_one_lyrics(from, into, steps).await?;
            }
            if kind == MergeKind::Release {
                self.prepare_release_merge(from, into, event, steps).await?;
            }
            if kind == MergeKind::Genre {
                self.move_genre_by_hand(from, into, steps).await?;
            }
            for rf in kind.refs() {
                self.move_refs(rf, from, into, steps).await?;
            }
            if let Some(claimed) = kind.claimed() {
                self.touch_claimed(claimed, into).await?;
            }
            self.keep_owned(kind, from, into, steps).await?;
            self.keep_genres_by_hand(kind, from, into, steps).await?;
            if kind == MergeKind::Artist {
                self.rekey_credits(into, steps).await?;
                self.keep_artist_mbid(from, into, steps).await?;
            }
            self.leave_redirect(kind, from, into, event, steps).await?;
            self.record_merge(kind, from, into, touched_releases).await?;
            self.record_marks(kind, into).await
        })
    }

    /// Delete the merged row and send its id, and every id sent to it, to the survivor.
    async fn leave_redirect(
        &mut self,
        kind: MergeKind,
        from: i64,
        into: i64,
        event: i64,
        steps: &mut Vec<Step>,
    ) -> Result<()> {
        let entity = self.shape(kind.table()).await?;
        let sql = format!("SELECT {} FROM \"{}\" WHERE id = ?", entity.row_json(), entity.table);
        let row = self.fetch_objects(&sql, &[Value::from(from)]).await?.pop().ok_or_else(|| StoreError::Corrupt {
            table: kind.table(),
            column: "id",
            value: format!("{from} (merge source missing)"),
        })?;
        let uuid = row.get("uuid").and_then(Value::as_str).unwrap_or_default().to_owned();
        sqlx::query(audited(format!("DELETE FROM \"{}\" WHERE id = ?", entity.table)))
            .bind(from)
            .execute(self.conn())
            .await?;
        steps.push(Step::Deleted { table: kind.table().into(), row });

        let ent = kind.as_str();
        self.clear_redirects_of(ent, [from, into]).await?;
        let chained = sqlx::query_scalar!(
            r#"UPDATE redirect SET new_id = ? WHERE entity = ? AND new_id = ? RETURNING old_id AS "id!: i64""#,
            into,
            ent,
            from
        )
        .fetch_all(self.conn())
        .await?;
        if !chained.is_empty() {
            steps.push(Step::Repointed { entity: ent.into(), old_ids: chained, from });
        }
        sqlx::query!(
            "INSERT INTO redirect (entity, old_id, new_id, old_uuid, event_id) VALUES (?, ?, ?, ?, ?)",
            ent,
            from,
            into,
            uuid,
            event
        )
        .execute(self.conn())
        .await?;
        steps.push(Step::Redirected { entity: ent.into(), old_id: from });
        Ok(())
    }

    /// Tell every device what a merge changed. `touched`: the albums that had either song before it.
    async fn record_merge(&mut self, kind: MergeKind, from: i64, into: i64, touched: Vec<i64>) -> Result<()> {
        match kind {
            MergeKind::Recording => {
                self.record(Change::Recording { id: Id::from_raw(from), op: Op::Delete });
                self.record(Change::Recording { id: Id::from_raw(into), op: Op::Upsert });
                self.record(Change::Assets { recording: Id::from_raw(into) });
                for rel in touched {
                    self.record(Change::Release { id: Id::from_raw(rel), op: Op::Upsert });
                }
            }
            MergeKind::ReleaseGroup => {
                for rel in self.release_ids_where("release_group_id", into).await? {
                    self.record(Change::Release { id: Id::from_raw(rel), op: Op::Upsert });
                }
            }
            MergeKind::Release => {
                self.record(Change::Release { id: Id::from_raw(from), op: Op::Delete });
                self.record(Change::Release { id: Id::from_raw(into), op: Op::Upsert });
            }
            // No device keeps a genre; it asks for the index again (`GenreIndex`).
            MergeKind::Track | MergeKind::Genre => {}
            MergeKind::Artist => {
                self.record(Change::Artist { id: Id::from_raw(from), op: Op::Delete });
                self.record_credited(into).await?;
            }
        }
        Ok(())
    }

    /// Before a release's references move: it joins the survivor's group (the whole group merges
    /// when the release was its only edition, so stars and ratings follow), tracks of a recording
    /// both releases hold merge, and tracks on a disc position the survivor also has move onto
    /// the survivor's disc (the emptied disc is then deleted as a twin, kept in the undo log).
    async fn prepare_release_merge(&mut self, from: i64, into: i64, event: i64, steps: &mut Vec<Step>) -> Result<()> {
        let g = sqlx::query!(
            r#"SELECT f.release_group_id AS "from_group!: i64", i.release_group_id AS "into_group!: i64",
                      (SELECT COUNT(*) FROM release o WHERE o.release_group_id = f.release_group_id) AS "editions!: i64"
               FROM release f, release i WHERE f.id = ? AND i.id = ?"#,
            from,
            into
        )
        .fetch_one(self.conn())
        .await?;
        if g.from_group != g.into_group {
            if g.editions == 1 {
                self.merge_rows(MergeKind::ReleaseGroup, g.from_group, g.into_group, event, steps).await?;
            } else {
                self.forget_default(g.from_group, &[from], steps).await?;
                self.move_one(&OTHER_MOVES[1], from, g.from_group, g.into_group, steps).await?;
                // The album it leaves has an edition less.
                for left in self.release_ids_where("release_group_id", g.from_group).await? {
                    self.record(Change::Release { id: Id::from_raw(left), op: Op::Upsert });
                }
            }
        }
        let pairs = sqlx::query!(
            r#"SELECT f.id AS "from!: i64", i.id AS "into!: i64" FROM track f
               JOIN track i ON i.recording_id = f.recording_id AND i.release_id = ?
               WHERE f.release_id = ?"#,
            into,
            from
        )
        .fetch_all(self.conn())
        .await?;
        for p in pairs {
            self.merge_rows(MergeKind::Track, p.from, p.into, event, steps).await?;
        }
        let discs = sqlx::query!(
            r#"SELECT f.id AS "from!: i64", i.id AS "into!: i64" FROM medium f
               JOIN medium i ON i.position = f.position AND i.release_id = ?
               WHERE f.release_id = ?"#,
            into,
            from
        )
        .fetch_all(self.conn())
        .await?;
        for d in discs {
            self.move_refs(&OTHER_MOVES[0], d.from, d.into, steps).await?;
        }
        Ok(())
    }

    /// Move one row's `rf.column` from `from` to `into` (the row found by its id).
    async fn move_one(&mut self, rf: &Ref, id: i64, from: i64, into: i64, steps: &mut Vec<Step>) -> Result<()> {
        let shape = self.shape(rf.table).await?;
        let sql = format!(
            "UPDATE \"{t}\" SET \"{c}\" = ? WHERE id = ? AND \"{c}\" = ? RETURNING {key}",
            t = rf.table,
            c = rf.column,
            key = shape.key_json()
        );
        let keys = self.fetch_objects(&sql, &[Value::from(into), Value::from(id), Value::from(from)]).await?;
        if !keys.is_empty() {
            steps.push(Step::Moved { table: rf.table.into(), column: rf.column.into(), from, keys });
        }
        Ok(())
    }

    pub(crate) async fn release_ids_where(&mut self, column: &'static str, id: i64) -> Result<Vec<i64>> {
        let sql = match column {
            "recording_id" => "SELECT DISTINCT release_id FROM track WHERE recording_id = ?",
            _ => "SELECT id FROM release WHERE release_group_id = ?",
        };
        Ok(sqlx::query_scalar(sql).bind(id).fetch_all(self.conn()).await?)
    }

    /// Both recordings on one release: their two tracks become one (copies and plays follow). The one
    /// with a track number stays, whichever recording survives.
    async fn merge_colliding_tracks(&mut self, from: i64, into: i64, event: i64, steps: &mut Vec<Step>) -> Result<()> {
        let pairs = sqlx::query!(
            r#"SELECT f.id AS "from!: i64", i.id AS "into!: i64",
                      (i.position IS NULL AND f.position IS NOT NULL) AS "numbered!: bool" FROM track f
               JOIN track i ON i.release_id = f.release_id AND i.recording_id = ?
               WHERE f.recording_id = ?"#,
            into,
            from
        )
        .fetch_all(self.conn())
        .await?;
        for p in pairs {
            let (from, into) = if p.numbered { (p.into, p.from) } else { (p.from, p.into) };
            self.merge_rows(MergeKind::Track, from, into, event, steps).await?;
        }
        Ok(())
    }

    /// The merged recording's tag key keeps finding the survivor, so rescanning its files
    /// doesn't recreate it.
    async fn keep_tag_key(&mut self, from: i64, into: i64, steps: &mut Vec<Step>) -> Result<()> {
        let keys = sqlx::query_scalar!(
            r#"INSERT OR IGNORE INTO recording_key (key, recording_id)
               SELECT tag_key, ? FROM recording WHERE id = ? AND tag_key IS NOT NULL
               RETURNING json_object('key', key, 'recording_id', recording_id) AS "k!: String""#,
            into,
            from
        )
        .fetch_all(self.conn())
        .await?;
        let keys: Vec<Map<String, Value>> =
            keys.iter().filter_map(|k| serde_json::from_str::<Map<String, Value>>(k).ok()).collect();
        if !keys.is_empty() {
            steps.push(Step::Inserted { table: "recording_key".into(), keys });
        }
        Ok(())
    }

    /// The survivor has the merged row's files now, so it is owned if that one was.
    async fn keep_owned(&mut self, kind: MergeKind, from: i64, into: i64, steps: &mut Vec<Step>) -> Result<()> {
        if !matches!(kind, MergeKind::Recording | MergeKind::Release | MergeKind::Artist) {
            return Ok(());
        }
        let table = kind.table();
        let sql = format!(
            "UPDATE \"{table}\" SET owned = 1 WHERE id = ? AND owned = 0 AND (SELECT owned FROM \"{table}\" WHERE id = ?) = 1"
        );
        let done = sqlx::query(audited(sql)).bind(into).bind(from).execute(self.conn()).await?;
        if done.rows_affected() > 0 {
            let one = |k: &str, v: i64| [(k.to_owned(), Value::from(v))].into_iter().collect::<Map<String, Value>>();
            steps.push(Step::Updated { table: table.into(), key: one("id", into), before: one("owned", 0) });
        }
        Ok(())
    }

    async fn move_refs(&mut self, rf: &Ref, from: i64, into: i64, steps: &mut Vec<Step>) -> Result<()> {
        let shape = self.shape(rf.table).await?;
        let col = rf.column;
        if rf.how == Move::Alias {
            // Copy every name across as a non-primary alias; the originals go with the row.
            let names: Vec<String> = shape.columns.iter().map(|(c, _)| c.clone()).collect();
            let select: Vec<String> = names
                .iter()
                .map(|c| match c.as_str() {
                    c2 if c2 == col => "?".to_owned(),
                    "is_primary" => "0".to_owned(),
                    other => format!("\"{other}\""),
                })
                .collect();
            let sql = format!(
                "INSERT OR IGNORE INTO \"{t}\" ({cols}) SELECT {sel} FROM \"{t}\" WHERE \"{col}\" = ? RETURNING {key}",
                t = rf.table,
                cols = names.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(", "),
                sel = select.join(", "),
                key = shape.key_json(),
            );
            let keys = self.fetch_objects(&sql, &[Value::from(into), Value::from(from)]).await?;
            if !keys.is_empty() {
                steps.push(Step::Inserted { table: rf.table.into(), keys });
            }
        } else {
            let or_ignore = if rf.how == Move::Strict { "" } else { "OR IGNORE " };
            let sql = format!(
                "UPDATE {or_ignore}\"{t}\" SET \"{col}\" = ? WHERE \"{col}\" = ? RETURNING {key}",
                t = rf.table,
                key = shape.key_json()
            );
            let keys = self.fetch_objects(&sql, &[Value::from(into), Value::from(from)]).await?;
            if !keys.is_empty() {
                steps.push(Step::Moved { table: rf.table.into(), column: col.into(), from, keys });
            }
        }
        if rf.how == Move::Strict {
            return Ok(());
        }
        // What is left could not move: its twin already points at the survivor.
        let sql =
            format!("DELETE FROM \"{t}\" WHERE \"{col}\" = ? RETURNING {row}", t = rf.table, row = shape.row_json());
        for row in self.fetch_objects(&sql, &[Value::from(from)]).await? {
            steps.push(Step::Deleted { table: rf.table.into(), row });
        }
        Ok(())
    }

    /// Songs that came apart, or one again: the songs and what plays them.
    pub(super) fn record_songs(&mut self, songs: [i64; 2]) {
        for id in songs {
            self.record(Change::Recording { id: Id::from_raw(id), op: Op::Upsert });
            self.record(Change::Assets { recording: Id::from_raw(id) });
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::entity::Artist;
    use chorus_domain::id::{Isrc, Mbid};

    use super::refs::CREDIT_REFS;
    use super::*;
    use crate::Store;
    use crate::TagArtist;
    use crate::testutil::{add_file, artist, file, store};

    /// Every foreign key to a mergeable entity is in its list: a new table that points at a
    /// recording must say how it follows a merge.
    #[tokio::test]
    async fn the_reference_lists_cover_every_foreign_key() {
        let (store, _dir) = store().await;
        // A folded credit's parts are deleted with it, not moved.
        let credit = ("artist_credit", CREDIT_REFS, Some("artist_credit_part"));
        let kinds = MergeKind::ALL.iter().map(|k| (k.table(), k.refs(), None));
        for (target, refs, skip) in kinds.chain([credit]) {
            let mut schema: Vec<(String, String)> = sqlx::query_as(
                "SELECT m.name, p.\"from\" FROM sqlite_master m, pragma_foreign_key_list(m.name) p
                 WHERE m.type = 'table' AND p.\"table\" = ? ORDER BY 1, 2",
            )
            .bind(target)
            .fetch_all(store.reader())
            .await
            .unwrap();
            // release_group.default_release_id points at a release, not a group: not ours.
            schema.retain(|(t, _)| t != target && Some(t.as_str()) != skip);
            let mut listed: Vec<(String, String)> =
                refs.iter().map(|r| (r.table.to_owned(), r.column.to_owned())).collect();
            listed.sort();
            assert_eq!(listed, schema, "{target}: merge.rs must list exactly the schema's references");
        }
    }

    /// Every row of the tables a recording merge touches, as sorted JSON (journal tables aside).
    pub(crate) async fn dump(store: &Store) -> Vec<String> {
        let mut tx = store.write().await.unwrap();
        let mut out = Vec::new();
        for t in [
            "recording",
            "track",
            "copy",
            "recording_alias",
            "recording_key",
            "external_id",
            "release",
            "release_alias",
            "release_group",
            "medium",
            "artist",
            "artist_alias",
            "artist_credit",
            "artist_credit_part",
            "artist_relation",
            "claim",
            "source_link",
        ] {
            let shape = tx.shape(t).await.unwrap();
            let sql = format!("SELECT {} FROM \"{t}\"", shape.row_json());
            let mut rows: Vec<String> = tx
                .fetch_objects(&sql, &[])
                .await
                .unwrap()
                .into_iter()
                .map(|r| format!("{t} {}", Value::Object(r)))
                .collect();
            rows.sort();
            out.extend(rows);
        }
        out
    }

    fn by_scan() -> Decision {
        Decision { actor: Actor::Scan, evidence: vec![], confidence: Some(0.9), scorer: Some("test"), features: None }
    }

    #[tokio::test]
    async fn a_merge_moves_everything_and_undo_restores_it_exactly() {
        let (store, _dir) = store().await;
        let mut single = file("Sync/Burial/Archangel/1.opus", "Archangel", 1, Codec::Opus);
        single.tags.album = "Archangel".into();
        single.tags.isrcs = vec![Isrc::parse("GBDCB0700002").unwrap()];
        let (a, _) = add_file(&store, &single).await;
        let (b, _) =
            add_file(&store, &file("Sync/Burial/Untrue/2.flac", "Archangel - 2007 Remaster", 2, Codec::Flac)).await;
        assert_ne!(a, b, "different releases, no shared id: two recordings so far");
        let before = dump(&store).await;

        let mut tx = store.write().await.unwrap();
        let event = tx.merge(MergeKind::Recording, b.raw(), a.raw(), &by_scan()).await.unwrap();
        tx.commit().await.unwrap();
        let r = store.reader();
        let copies: Vec<i64> = sqlx::query_scalar("SELECT DISTINCT recording_id FROM copy").fetch_all(r).await.unwrap();
        assert_eq!(copies, [a.raw()], "both copies follow the survivor");
        let names: Vec<(String, i64)> =
            sqlx::query_as("SELECT text, is_primary FROM recording_alias WHERE recording_id = ? ORDER BY text")
                .bind(a.raw())
                .fetch_all(r)
                .await
                .unwrap();
        assert_eq!(names, [("Archangel".into(), 1), ("Archangel - 2007 Remaster".into(), 0)]);
        let redirect: (i64, i64) =
            sqlx::query_as("SELECT new_id, event_id FROM redirect WHERE entity = 'recording' AND old_id = ?")
                .bind(b.raw())
                .fetch_one(r)
                .await
                .unwrap();
        assert_eq!(redirect, (a.raw(), event));

        // Rescanning the merged-away file finds the survivor through its kept tag key.
        let mut again = file("Sync/Burial/Untrue/2.flac", "Archangel - 2007 Remaster", 2, Codec::Flac);
        again.size = 2000;
        assert_eq!(add_file(&store, &again).await.0, a);

        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Scan).await.unwrap();
        tx.commit().await.unwrap();
        // The rescan above only changed the file row, not what the dump covers.
        assert_eq!(dump(&store).await, before, "undo restores every row exactly");
        let labels: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM match_label WHERE label = 0 AND source = 'undo'")
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert_eq!(labels, 1, "the undone pair is a negative example");
        let mut tx = store.write().await.unwrap();
        assert!(tx.undo_event(event, &Actor::Scan).await.is_err(), "undone once only");
    }

    /// Two artists of one name told apart by MBID, then merged by hand: credits that became the
    /// same fold into one, others are re-keyed, a relation between the two goes, a rescan of
    /// the merged-away MBID finds the survivor, and undo restores every row.
    #[tokio::test]
    #[allow(clippy::too_many_lines)]
    async fn an_artist_merge_folds_credits_and_undo_restores_them() {
        let (store, _dir) = store().await;
        let (x, y) = (
            Mbid::parse("aaaaaaaa-1111-4222-8333-944455566601").unwrap(),
            Mbid::parse("aaaaaaaa-1111-4222-8333-944455566602").unwrap(),
        );
        let burial = |m| TagArtist { name: "Burial".into(), join: String::new(), mbid: Some(m) };
        let mut untrue = file("Sync/Burial/Untrue/1.opus", "Archangel", 1, Codec::Opus);
        (untrue.tags.artists, untrue.tags.album_artists) = (vec![burial(x)], vec![burial(x)]);
        let mut halo = file("Sync/Burial/Street Halo/1.opus", "Street Halo", 1, Codec::Opus);
        halo.tags.album = "Street Halo".into();
        (halo.tags.artists, halo.tags.album_artists) = (vec![burial(y)], vec![burial(y)]);
        let mut collab = file("Sync/Burial/Moth/1.opus", "Moth", 1, Codec::Opus);
        collab.tags.album = "Moth".into();
        let duo = vec![TagArtist { join: " & ".into(), ..burial(y) }, artist("Four Tet")];
        (collab.tags.artists, collab.tags.album_artists) = (duo.clone(), duo);
        for f in [&untrue, &halo, &collab] {
            add_file(&store, f).await;
        }
        let id_of = async |m: &Mbid<Artist>| -> i64 {
            sqlx::query_scalar("SELECT id FROM artist WHERE mbid = ?")
                .bind(m.to_string())
                .fetch_one(store.reader())
                .await
                .unwrap()
        };
        let (bx, by) = (id_of(&x).await, id_of(&y).await);
        let four_tet: i64 = sqlx::query_scalar("SELECT artist_id FROM artist_alias WHERE text = 'Four Tet'")
            .fetch_one(store.reader())
            .await
            .unwrap();
        for (a, b) in [(by, bx), (by, four_tet)] {
            sqlx::query("INSERT INTO artist_relation (from_artist, to_artist, kind, source) VALUES (?, ?, 'collaboration', 'user')")
                .bind(a)
                .bind(b)
                .execute(&store.writer)
                .await
                .unwrap();
        }
        let before = dump(&store).await;
        let credits = async || -> i64 {
            sqlx::query_scalar("SELECT COUNT(*) FROM artist_credit").fetch_one(store.reader()).await.unwrap()
        };
        assert_eq!(credits().await, 3, "Burial (x), Burial (y), Burial (y) & Four Tet");

        let mut tx = store.write().await.unwrap();
        let why = Decision { actor: Actor::Scan, evidence: vec![], confidence: None, scorer: None, features: None };
        let event = tx.merge(MergeKind::Artist, by, bx, &why).await.unwrap();
        tx.commit().await.unwrap();
        let r = store.reader();
        let release_credits: Vec<i64> =
            sqlx::query_scalar("SELECT DISTINCT credit_id FROM release WHERE id IN (SELECT release_id FROM release_alias WHERE text IN ('Untrue', 'Street Halo'))")
                .fetch_all(r)
                .await
                .unwrap();
        assert_eq!(release_credits.len(), 1, "the two Burial credits are one now");
        assert_eq!(credits().await, 2, "one credit folded");
        let key: String = sqlx::query_scalar(
            "SELECT c.key FROM artist_credit c JOIN artist_credit_part p ON p.credit_id = c.id AND p.position = 1",
        )
        .fetch_one(r)
        .await
        .unwrap();
        assert_eq!(
            key,
            crate::library::credit_key_of(&[(bx, "Burial", " & "), (four_tet, "Four Tet", "")]),
            "re-keyed"
        );
        let relations: Vec<(i64, i64)> =
            sqlx::query_as("SELECT from_artist, to_artist FROM artist_relation").fetch_all(r).await.unwrap();
        assert_eq!(relations, [(bx, four_tet)], "the relation between the two went; the other follows");

        // A rescan of Street Halo, still tagged with y, finds the survivor.
        let mut again = halo.clone();
        again.size = 2000;
        add_file(&store, &again).await;
        let artists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM artist").fetch_one(r).await.unwrap();
        assert_eq!(artists, 2, "Burial and Four Tet, no Burial recreated");

        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Scan).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(dump(&store).await, before, "undo restores every row exactly");
        let kept: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM external_id WHERE namespace = 'mb'").fetch_one(r).await.unwrap();
        assert_eq!(kept, 0, "the kept MBID goes with the undo");
    }

    /// Two songs of one album are one, and two again: devices hear that the album has a song less, and more.
    #[tokio::test]
    async fn an_album_whose_songs_merge_is_told_and_told_again_when_undone() {
        let (store, _dir) = store().await;
        let (a, _) = add_file(&store, &file("Sync/Untrue/1.opus", "One", 1, Codec::Opus)).await;
        let (b, _) = add_file(&store, &file("Sync/Untrue/2.opus", "Two", 2, Codec::Opus)).await;
        let last = async || {
            sqlx::query_scalar::<_, i64>("SELECT max(seq) FROM change").fetch_one(store.reader()).await.unwrap()
        };
        let albums = async |since: i64| {
            let sql = "SELECT count(*) FROM change WHERE seq > ? AND entity = 'release'";
            sqlx::query_scalar::<_, i64>(sql).bind(since).fetch_one(store.reader()).await.unwrap()
        };
        let before = last().await;
        let mut tx = store.write().await.unwrap();
        let event = tx.merge(MergeKind::Recording, b.raw(), a.raw(), &by_scan()).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(albums(before).await, 1);
        let before = last().await;
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Scan).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(albums(before).await, 1);
    }

    /// The edition an album shows goes into one of another album: the album shows what it has left.
    #[tokio::test]
    async fn an_album_does_not_show_an_edition_that_went_to_another() {
        let (store, _dir) = store().await;
        for name in ["One", "Two", "Else"] {
            let mut song = file(&format!("Sync/{name}/1.opus"), name, 1, Codec::Opus);
            song.tags.album = name.into();
            add_file(&store, &song).await;
        }
        let of = async |sql| sqlx::query_scalar::<_, i64>(sql).fetch_all(store.reader()).await.unwrap();
        let (releases, groups) =
            (of("SELECT id FROM release ORDER BY id").await, of("SELECT id FROM release_group ORDER BY id").await);
        let mut tx = store.write().await.unwrap();
        tx.merge(MergeKind::ReleaseGroup, groups[1], groups[0], &by_scan()).await.unwrap();
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();
        let shown = "SELECT default_release_id FROM release_group ORDER BY id";
        assert_eq!(of(shown).await, [releases[0], releases[2]]);
        let before = dump(&store).await;

        let mut tx = store.write().await.unwrap();
        let event = tx.merge(MergeKind::Release, releases[0], releases[2], &by_scan()).await.unwrap();
        tx.commit().await.unwrap();
        let strays = "SELECT g.id FROM release_group g JOIN release r ON r.id = g.default_release_id
                      WHERE r.release_group_id <> g.id";
        assert_eq!(of(strays).await, [0; 0]);
        let since = of("SELECT max(seq) FROM change").await[0];
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Scan).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(dump(&store).await, before);
        let told: i64 = sqlx::query_scalar("SELECT count(*) FROM change WHERE seq > ? AND entity = 'release'")
            .bind(since)
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert_eq!(told, 3, "both albums show their editions: the two that moved, and the one that stayed");

        // A library where that happened before: the next scan's end puts it right.
        let mut tx = store.write().await.unwrap();
        sqlx::query(
            "UPDATE release_group SET default_release_id = ?1, default_pinned = 1 WHERE default_release_id <> ?1",
        )
        .bind(releases[2])
        .execute(tx.conn())
        .await
        .unwrap();
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(of(shown).await, [releases[0], releases[2]]);
    }

    /// Two recordings on one release: their tracks merge too, and the copies follow.
    #[tokio::test]
    async fn colliding_tracks_merge_with_their_recordings() {
        let (store, _dir) = store().await;
        let (a, ta) = add_file(&store, &file("Sync/Burial/Untrue/1.opus", "Untitled", 1, Codec::Opus)).await;
        let (b, tb) = add_file(&store, &file("Sync/Burial/Untrue/2.opus", "Untitled", 2, Codec::Opus)).await;
        assert_ne!(ta, tb);
        let before = dump(&store).await;
        let mut tx = store.write().await.unwrap();
        let event = tx.merge(MergeKind::Recording, b.raw(), a.raw(), &by_scan()).await.unwrap();
        tx.commit().await.unwrap();
        let tracks: Vec<i64> =
            sqlx::query_scalar("SELECT DISTINCT track_id FROM copy").fetch_all(store.reader()).await.unwrap();
        assert_eq!(tracks, [ta.raw()]);
        let redirected: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM redirect WHERE event_id = ?")
            .bind(event)
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert_eq!(redirected, 2, "the recording and its track");
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Scan).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(dump(&store).await, before);
    }
}
