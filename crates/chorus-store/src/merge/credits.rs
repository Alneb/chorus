//! What an artist's merge does to the credits that name them.

use chorus_domain::change::{Change, Op};
use chorus_domain::id::Id;
use serde_json::{Map, Value};

use super::refs::{CREDIT_REFS, known_table};
use super::{Step, corrupt};
use crate::{Result, WriteTx};

impl WriteTx {
    /// After an artist's credits changed: the artist and everything it is credited on.
    pub(super) async fn record_credited(&mut self, artist: i64) -> Result<()> {
        self.record(Change::Artist { id: Id::from_raw(artist), op: Op::Upsert });
        let rows = sqlx::query!(
            r#"SELECT 'release' AS "kind!: String", r.id AS "id!: i64" FROM release r
                 JOIN artist_credit_part p ON p.credit_id = r.credit_id WHERE p.artist_id = ?1
               UNION SELECT 'release', t.release_id FROM track t
                 JOIN artist_credit_part p ON p.credit_id = t.credit_id WHERE p.artist_id = ?1
               UNION SELECT 'release', r.id FROM release r JOIN release_group g ON g.id = r.release_group_id
                 JOIN artist_credit_part p ON p.credit_id = g.credit_id WHERE p.artist_id = ?1
               UNION SELECT 'recording', c.id FROM recording c
                 JOIN artist_credit_part p ON p.credit_id = c.credit_id WHERE p.artist_id = ?1"#,
            artist
        )
        .fetch_all(self.conn())
        .await?;
        for r in rows {
            match r.kind.as_str() {
                "release" => self.record(Change::Release { id: Id::from_raw(r.id), op: Op::Upsert }),
                _ => self.record(Change::Recording { id: Id::from_raw(r.id), op: Op::Upsert }),
            }
        }
        self.record_written_by(artist).await
    }

    /// The songs this artist wrote: a song's page names them.
    pub(crate) async fn record_written_by(&mut self, artist: i64) -> Result<()> {
        let wrote: Vec<i64> = sqlx::query_scalar(
            "SELECT DISTINCT recording_id FROM credit_role WHERE artist_id = ? AND recording_id IS NOT NULL",
        )
        .bind(artist)
        .fetch_all(self.conn())
        .await?;
        for id in wrote {
            self.record(Change::Recording { id: Id::from_raw(id), op: Op::Upsert });
        }
        Ok(())
    }

    /// The merged-away artist's MBID stays the survivor's, as an `external_id`: a rescan of a
    /// file tagged with it then finds the survivor instead of recreating the old artist.
    pub(super) async fn keep_artist_mbid(&mut self, from: i64, into: i64, steps: &mut Vec<Step>) -> Result<()> {
        let Some(mbid) =
            sqlx::query_scalar!("SELECT mbid FROM artist WHERE id = ?", from).fetch_one(self.conn()).await?
        else {
            return Ok(());
        };
        let ids = sqlx::query_scalar!(
            r#"INSERT OR IGNORE INTO external_id (namespace, value, source, artist_id) VALUES ('mb', ?, 'user', ?)
               RETURNING id AS "id!: i64""#,
            mbid,
            into
        )
        .fetch_all(self.conn())
        .await?;
        let keys: Vec<Map<String, Value>> =
            ids.into_iter().map(|id| [("id".to_owned(), Value::from(id))].into_iter().collect()).collect();
        if !keys.is_empty() {
            steps.push(Step::Inserted { table: "external_id".into(), keys });
        }
        Ok(())
    }

    /// After an artist merge: each credit naming the survivor gets the key its parts now spell;
    /// a credit whose new key another credit already has is folded into that one (its users
    /// move, its parts and row are deleted). Every change is in the undo log.
    pub(super) async fn rekey_credits(&mut self, artist: i64, steps: &mut Vec<Step>) -> Result<()> {
        let credits = sqlx::query!(
            r#"SELECT DISTINCT c.id AS "id!: i64", c.key FROM artist_credit c
               JOIN artist_credit_part p ON p.credit_id = c.id WHERE p.artist_id = ? ORDER BY c.id"#,
            artist
        )
        .fetch_all(self.conn())
        .await?;
        for c in credits {
            let parts = sqlx::query!(
                r#"SELECT artist_id AS "a!: i64", credited_as, join_phrase FROM artist_credit_part
                   WHERE credit_id = ? ORDER BY position"#,
                c.id
            )
            .fetch_all(self.conn())
            .await?;
            let parts: Vec<(i64, &str, &str)> =
                parts.iter().map(|p| (p.a, p.credited_as.as_str(), p.join_phrase.as_str())).collect();
            let key = crate::library::credit_key_of(&parts);
            if key == c.key {
                continue;
            }
            let twin = sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM artist_credit WHERE key = ?"#, key)
                .fetch_optional(self.conn())
                .await?;
            if let Some(twin) = twin {
                self.fold_credit(c.id, twin, steps).await?;
            } else {
                steps.push(Step::Updated {
                    table: "artist_credit".into(),
                    key: [("id".to_owned(), Value::from(c.id))].into_iter().collect(),
                    before: [("key".to_owned(), Value::from(c.key.clone()))].into_iter().collect(),
                });
                sqlx::query!("UPDATE artist_credit SET key = ? WHERE id = ?", key, c.id).execute(self.conn()).await?;
            }
        }
        Ok(())
    }

    /// Fold credit `from` into its twin: its users move, then its parts and row are deleted.
    pub(super) async fn fold_credit(&mut self, from: i64, into: i64, steps: &mut Vec<Step>) -> Result<()> {
        for rf in CREDIT_REFS {
            self.move_refs(rf, from, into, steps).await?;
        }
        // Parts first, so an undo puts the credit back before its parts.
        for (table, sql) in [
            ("artist_credit_part", "DELETE FROM artist_credit_part WHERE credit_id = ? RETURNING "),
            ("artist_credit", "DELETE FROM artist_credit WHERE id = ? RETURNING "),
        ] {
            let t = known_table(table).ok_or_else(|| corrupt("event", &table))?;
            let shape = self.shape(t).await?;
            let sql = format!("{sql}{}", shape.row_json());
            for row in self.fetch_objects(&sql, &[Value::from(from)]).await? {
                steps.push(Step::Deleted { table: table.into(), row });
            }
        }
        Ok(())
    }
}
