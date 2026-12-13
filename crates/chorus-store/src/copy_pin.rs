//! A user's pin of which copy of a recording plays (`copy_preference`, the format selector's
//! pin; API-PER-USER.md). It overrides the default pick (`copy.pick_rank`) in that user's
//! streams, native and Subsonic, and in their copy list. A pin holds on every edition, or on one
//! edition (a release), where it beats the every-edition pin. Wider choices are copy rules
//! (`copy_rule.rs`, design/COPY-RULES.md).

use std::collections::HashMap;

use chorus_domain::change::Change;
use chorus_domain::entity::{Copy, Recording, Release};
use chorus_domain::id::{Id, Uid, UserId};

use crate::{Result, Store, StoreError, WriteTx};

/// One pin: `copy` plays for `recording`, on `edition` only, or on every edition (`None`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopyPin {
    pub recording: Id<Recording>,
    pub edition: Option<Id<Release>>,
    pub copy: Id<Copy>,
}

impl Store {
    /// Every pin of `user`, oldest first.
    pub async fn copy_pins(&self, user: UserId) -> Result<Vec<CopyPin>> {
        let u = user.raw();
        let rows = sqlx::query!(
            r#"SELECT recording_id AS "r!: i64", release_id AS "e?: i64", copy_id AS "c!: i64" FROM copy_preference
               WHERE user_id = ? ORDER BY rowid"#,
            u
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| CopyPin { recording: Id::from_raw(r.r), edition: r.e.map(Id::from_raw), copy: Id::from_raw(r.c) })
            .collect())
    }

    /// `user`'s pins of each of `recordings`, as (edition, copy), oldest first; the
    /// every-edition pin has no edition. A recording without pins is absent.
    pub(crate) async fn copy_pins_of(
        &self,
        user: UserId,
        recordings: &[Id<Recording>],
    ) -> Result<HashMap<Id<Recording>, Vec<(Option<Uid<Release>>, Id<Copy>)>>> {
        let u = user.raw();
        let list = crate::browse::id_list(&recordings.iter().map(|r| r.raw()).collect::<Vec<_>>())?;
        let rows = sqlx::query!(
            r#"SELECT p.recording_id AS "r!: i64", rl.uuid AS "e?: String", p.copy_id AS "c!: i64"
               FROM copy_preference p LEFT JOIN release rl ON rl.id = p.release_id
               WHERE p.user_id = ?1 AND p.recording_id IN (SELECT value FROM json_each(?2)) ORDER BY p.rowid"#,
            u,
            list
        )
        .fetch_all(self.reader())
        .await?;
        let mut out: HashMap<Id<Recording>, Vec<_>> = HashMap::new();
        for row in rows {
            let edition = row.e.map(|e| crate::browse::uid_of("release", e)).transpose()?;
            out.entry(Id::from_raw(row.r)).or_default().push((edition, Id::from_raw(row.c)));
        }
        Ok(out)
    }
}

impl WriteTx {
    /// Pin `copy` (`None`: take the pin off) as the copy of `recording` that `user` hears, on
    /// `edition` (which must hold the recording) or on every edition. The copy must be one of
    /// the recording's (from any edition). Returns whether anything changed.
    pub async fn set_copy_pin(
        &mut self,
        user: UserId,
        recording: Id<Recording>,
        edition: Option<Id<Release>>,
        copy: Option<Id<Copy>>,
    ) -> Result<bool> {
        let (u, r, e) = (user.raw(), recording.raw(), edition.map(Id::raw));
        let changed = match copy {
            Some(c) => {
                let c = c.raw();
                let of = sqlx::query_scalar!(r#"SELECT recording_id AS "r!: i64" FROM copy WHERE id = ?"#, c)
                    .fetch_optional(self.conn())
                    .await?;
                if of != Some(r) {
                    return Err(StoreError::Refused("that copy is not one of this recording's".into()));
                }
                if let Some(e) = e {
                    let on = sqlx::query_scalar!(
                        r#"SELECT 1 AS "x!: i64" FROM track WHERE release_id = ? AND recording_id = ? LIMIT 1"#,
                        e,
                        r
                    )
                    .fetch_optional(self.conn())
                    .await?;
                    if on.is_none() {
                        return Err(StoreError::Refused("this edition doesn't hold that recording".into()));
                    }
                }
                let old = sqlx::query_scalar!(
                    r#"SELECT copy_id AS "c!: i64" FROM copy_preference
                       WHERE user_id = ? AND recording_id = ? AND release_id IS ?"#,
                    u,
                    r,
                    e
                )
                .fetch_optional(self.conn())
                .await?;
                if old == Some(c) {
                    false
                } else {
                    sqlx::query!(
                        "DELETE FROM copy_preference WHERE user_id = ? AND recording_id = ? AND release_id IS ?",
                        u,
                        r,
                        e
                    )
                    .execute(self.conn())
                    .await?;
                    sqlx::query!(
                        "INSERT INTO copy_preference (user_id, recording_id, release_id, copy_id) VALUES (?, ?, ?, ?)",
                        u,
                        r,
                        e,
                        c
                    )
                    .execute(self.conn())
                    .await?;
                    true
                }
            }
            None => {
                sqlx::query!(
                    "DELETE FROM copy_preference WHERE user_id = ? AND recording_id = ? AND release_id IS ?",
                    u,
                    r,
                    e
                )
                .execute(self.conn())
                .await?
                .rows_affected()
                    > 0
            }
        };
        if changed {
            self.record(Change::CopyPin { user, recording });
        }
        Ok(changed)
    }
}
