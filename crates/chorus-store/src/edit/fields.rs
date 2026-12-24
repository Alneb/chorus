//! One field of one row by hand: the value with its lock, and a name with its aliases.

use chorus_domain::credit::{AliasKind, AliasSource};
use chorus_domain::key::{KeyKind, NameKey, sort_key};
use chorus_metadata::model::{EntityKind, FieldId};
use serde_json::{Map, Value, json};

use super::{Edit, Place, clean, obj};
use crate::merge::rows::bind_value;
use crate::merge::{Step, audited, corrupt};
use crate::{Result, StoreError, WriteTx};

impl WriteTx {
    /// An edited field's shown source is recomputed with the claims (`claim.rs`); edits of what no
    /// source states (a hidden song, a pinned edition) have none.
    pub(super) fn touch_named(&mut self, entity: &str, field: &str, id: i64) {
        if let Some(f) = EntityKind::parse(entity).and_then(|e| FieldId::parse(e, field)) {
            self.touch_field(f, id);
        }
    }

    /// One row as a JSON object over `columns` (`None`: no such row).
    async fn row_values(
        &mut self,
        table: &'static str,
        id: i64,
        columns: &[&str],
    ) -> Result<Option<Map<String, Value>>> {
        let parts: Vec<String> = columns.iter().map(|c| format!("'{c}', \"{c}\"")).collect();
        let sql = format!("SELECT json_object({}) FROM \"{table}\" WHERE id = ?", parts.join(", "));
        let text: Option<String> = sqlx::query_scalar(audited(sql)).bind(id).fetch_optional(self.conn()).await?;
        text.map(|t| match serde_json::from_str::<Value>(&t) {
            Ok(Value::Object(m)) => Ok(m),
            _ => Err(corrupt("event", &t)),
        })
        .transpose()
    }

    /// A scalar edit: the column(s), then the lock (any old lock is replaced, and logged).
    pub(in crate::merge) async fn set_field(&mut self, place: &Place, event: i64, steps: &mut Vec<Step>) -> Result<()> {
        self.touch_named(place.entity, place.field, place.id);
        let names: Vec<&str> = place.columns.iter().map(|(c, _)| *c).collect();
        let before = self.row_values(place.table, place.id, &names).await?.ok_or(StoreError::NotFound(place.table))?;
        if !names.is_empty() {
            steps.push(Step::Updated { table: place.table.into(), key: obj(&[("id", json!(place.id))]), before });
            let set = names.iter().map(|c| format!("\"{c}\" = ?")).collect::<Vec<_>>().join(", ");
            let sql = format!("UPDATE \"{}\" SET {set} WHERE id = ?", place.table);
            let mut q = sqlx::query(audited(sql));
            for (_, v) in &place.columns {
                q = bind_value(q, v, false);
            }
            q.bind(place.id).execute(self.conn()).await.map_err(refused_by_check)?;
        }

        let old = sqlx::query!(
            r#"SELECT value AS "value!: String", event_id FROM user_override WHERE entity = ? AND id = ? AND field = ?"#,
            place.entity,
            place.id,
            place.field
        )
        .fetch_optional(self.conn())
        .await?;
        if let Some(o) = old {
            steps.push(Step::Deleted {
                table: "user_override".into(),
                row: obj(&[
                    ("entity", json!(place.entity)),
                    ("id", json!(place.id)),
                    ("field", json!(place.field)),
                    ("value", json!(o.value)),
                    ("event_id", json!(o.event_id)),
                ]),
            });
            sqlx::query!(
                "DELETE FROM user_override WHERE entity = ? AND id = ? AND field = ?",
                place.entity,
                place.id,
                place.field
            )
            .execute(self.conn())
            .await?;
        }
        if let Some(lock) = &place.lock {
            let v = lock.to_string();
            sqlx::query!(
                "INSERT INTO user_override (entity, id, field, value, event_id) VALUES (?, ?, ?, ?, ?)",
                place.entity,
                place.id,
                place.field,
                v,
                event
            )
            .execute(self.conn())
            .await?;
            steps.push(Step::Inserted {
                table: "user_override".into(),
                keys: vec![obj(&[
                    ("entity", json!(place.entity)),
                    ("id", json!(place.id)),
                    ("field", json!(place.field)),
                ])],
            });
        }
        Ok(())
    }

    /// A rename: the new name becomes the primary alias with source `user`; the old one stays.
    pub(in crate::merge) async fn rename(&mut self, edit: &Edit, steps: &mut Vec<Step>) -> Result<()> {
        let (table, owner, id, name) = match edit {
            Edit::RenameArtist(id, n) => ("artist_alias", "artist_id", id.raw(), n),
            Edit::RenameRelease(id, n) => ("release_alias", "release_id", id.raw(), n),
            Edit::RenameRecording(id, n) => ("recording_alias", "recording_id", id.raw(), n),
            _ => return Err(corrupt("event", &"rename of a field")),
        };
        let name = clean(Some(name), "the name")?.unwrap_or_default();
        let owner_table = table.trim_end_matches("_alias");
        if self.row_values(owner_table_static(owner_table), id, &["id"]).await?.is_none() {
            return Err(StoreError::NotFound(owner_table_static(owner_table)));
        }
        let user = AliasSource::User.as_str();
        // The current primary, if any, steps down.
        let sql = format!("SELECT text, source FROM \"{table}\" WHERE \"{owner}\" = ? AND is_primary = 1");
        let current: Option<(String, String)> =
            sqlx::query_as(audited(sql)).bind(id).fetch_optional(self.conn()).await?;
        if let Some((text, source)) = &current {
            if *text == name && source == user {
                return Err(StoreError::Refused("it already has that name".into()));
            }
            steps.push(Step::Updated {
                table: table.into(),
                key: obj(&[(owner, json!(id)), ("text", json!(text))]),
                before: obj(&[("is_primary", json!(1))]),
            });
            let sql = format!("UPDATE \"{table}\" SET is_primary = 0 WHERE \"{owner}\" = ? AND is_primary = 1");
            sqlx::query(audited(sql)).bind(id).execute(self.conn()).await?;
        }
        // The new name: promote an existing alias of that text, or add one.
        let sql = format!("SELECT source, is_primary FROM \"{table}\" WHERE \"{owner}\" = ? AND text = ?");
        let existing: Option<(String, i64)> =
            sqlx::query_as(audited(sql)).bind(id).bind(&name).fetch_optional(self.conn()).await?;
        if let Some((source, primary)) = existing {
            steps.push(Step::Updated {
                table: table.into(),
                key: obj(&[(owner, json!(id)), ("text", json!(name))]),
                before: obj(&[("source", json!(source)), ("is_primary", json!(primary))]),
            });
            let sql = format!("UPDATE \"{table}\" SET source = ?, is_primary = 1 WHERE \"{owner}\" = ? AND text = ?");
            sqlx::query(audited(sql)).bind(user).bind(id).bind(&name).execute(self.conn()).await?;
        } else {
            if table == "artist_alias" {
                let key = NameKey::artist(&name);
                let (key, sort, kind) = (key.as_str(), sort_key(&name, KeyKind::Artist), AliasKind::Name.as_str());
                sqlx::query!(
                    "INSERT INTO artist_alias (artist_id, text, key, sort_key, kind, source, is_primary) VALUES (?, ?, ?, ?, ?, ?, 1)",
                    id,
                    name,
                    key,
                    sort,
                    kind,
                    user
                )
                .execute(self.conn())
                .await?;
            } else {
                let sql =
                    format!("INSERT INTO \"{table}\" (\"{owner}\", text, source, is_primary) VALUES (?, ?, ?, 1)");
                sqlx::query(audited(sql)).bind(id).bind(&name).bind(user).execute(self.conn()).await?;
            }
            steps.push(Step::Inserted {
                table: table.into(),
                keys: vec![obj(&[(owner, json!(id)), ("text", json!(name))])],
            });
        }
        Ok(())
    }
}

/// The owner tables of the alias tables, as `'static` names (never from data).
fn owner_table_static(t: &str) -> &'static str {
    match t {
        "artist" => "artist",
        "release" => "release",
        _ => "recording",
    }
}

/// A CHECK constraint refusing a value is the caller's mistake.
fn refused_by_check(e: sqlx::Error) -> StoreError {
    match &e {
        sqlx::Error::Database(d) if d.message().contains("CHECK") => {
            StoreError::Refused(format!("the value is not allowed: {}", d.message()))
        }
        _ => StoreError::Db(e),
    }
}
