//! A review question answered "no", in the journal [G-441] (docs/design/API-CURATION.md §Reviews):
//! one `separate` event whose payload names the question (`review`), so the answer can be taken
//! back. Undoing it opens the question again and forgets what the answer taught.

use serde_json::{Value, json};

use super::edit::obj;
use super::{Decision, Step};
use crate::{Result, WriteTx};

/// The newest rows a "no" can add to, before it did.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Before {
    label: i64,
    link: i64,
}

impl WriteTx {
    /// To call before a question is refused.
    pub(crate) async fn before_refusing(&mut self) -> Result<Before> {
        let r = sqlx::query!(
            r#"SELECT (SELECT COALESCE(MAX(id), 0) FROM match_label) AS "label!: i64",
                      (SELECT COALESCE(MAX(id), 0) FROM source_link) AS "link!: i64""#
        )
        .fetch_one(self.conn())
        .await?;
        Ok(Before { label: r.label, link: r.link })
    }

    /// The question `item` about `from` (and `into`: a pair) was refused: its labels and blocked
    /// links are written, the item isn't closed yet. Returns the event.
    pub(crate) async fn journal_refusal(
        &mut self,
        item: i64,
        (entity, from, into): (&str, i64, Option<i64>),
        before: Before,
        why: &Decision,
    ) -> Result<i64> {
        let labels =
            sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM match_label WHERE id > ? ORDER BY id"#, before.label)
                .fetch_all(self.conn())
                .await?;
        let blocked = sqlx::query_scalar!(
            r#"SELECT id AS "id!: i64" FROM source_link WHERE id > ? AND state = 'blocked' ORDER BY id"#,
            before.link
        )
        .fetch_all(self.conn())
        .await?;
        let event =
            sqlx::query_scalar!("SELECT event_id FROM review_item WHERE id = ?", item).fetch_one(self.conn()).await?;
        let steps = [
            Step::Inserted {
                table: "match_label".into(),
                keys: labels.into_iter().map(|id| obj(&[("id", json!(id))])).collect(),
            },
            Step::Updated {
                table: "review_item".into(),
                key: obj(&[("id", json!(item))]),
                before: obj(&[("state", json!("open")), ("decided_at", Value::Null), ("event_id", json!(event))]),
            },
        ];
        let mut payload = json!({"entity": entity, "from": from, "review": item, "blocked": blocked});
        if let Some(into) = into {
            payload["into"] = json!(into);
        }
        let undo = serde_json::to_string(&steps).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        self.write_event(&crate::library::public_id(), "separate", &why.actor, &payload, why, Some(&undo)).await
    }

    /// The question is open again: lift the links the "no" blocked, and drop a newer question
    /// about the same thing.
    pub(super) async fn after_refusal_undo(&mut self, item: i64, payload: &Value) -> Result<()> {
        let (blocked, now) = (payload["blocked"].to_string(), self.now().0);
        sqlx::query!(
            "DELETE FROM source_link WHERE state = 'blocked' AND id IN (SELECT value FROM json_each(?))",
            blocked
        )
        .execute(self.conn())
        .await?;
        sqlx::query!(
            "UPDATE review_item SET state = 'expired', decided_at = ?1
             WHERE state = 'open' AND id <> ?2 AND kind = (SELECT kind FROM review_item WHERE id = ?2)
               AND subjects = (SELECT subjects FROM review_item WHERE id = ?2)",
            now,
            item
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }
}
