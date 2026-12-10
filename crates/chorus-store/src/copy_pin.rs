//! A user's pin of which copy of a recording plays (`copy_preference`, the format selector's
//! pin; API-PER-USER.md). It overrides the default pick (`copy.pick_rank`) in that user's
//! streams, native and Subsonic, and in their copy list. Per recording; pins of a whole
//! edition (the table's `release_id`) come later.

use chorus_domain::change::Change;
use chorus_domain::entity::{Copy, Recording};
use chorus_domain::id::{Id, UserId};

use crate::{Result, Store, StoreError, WriteTx};

impl Store {
    /// `user`'s pinned copy of `recording`, if any.
    pub async fn copy_pin(&self, user: UserId, recording: Id<Recording>) -> Result<Option<Id<Copy>>> {
        let (u, r) = (user.raw(), recording.raw());
        let pin = sqlx::query_scalar!(
            r#"SELECT copy_id AS "c!: i64" FROM copy_preference WHERE user_id = ? AND recording_id = ?"#,
            u,
            r
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(pin.map(Id::from_raw))
    }

    /// Every pin of `user`, as (recording, copy), oldest first.
    pub async fn copy_pins(&self, user: UserId) -> Result<Vec<(Id<Recording>, Id<Copy>)>> {
        let u = user.raw();
        let rows = sqlx::query!(
            r#"SELECT recording_id AS "r!: i64", copy_id AS "c!: i64" FROM copy_preference
               WHERE user_id = ? AND recording_id IS NOT NULL ORDER BY rowid"#,
            u
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(|r| (Id::from_raw(r.r), Id::from_raw(r.c))).collect())
    }
}

impl WriteTx {
    /// Pin `copy` (`None`: take the pin off) as the copy of `recording` that `user` hears.
    /// The copy must be one of the recording's. Returns whether anything changed.
    pub async fn set_copy_pin(
        &mut self,
        user: UserId,
        recording: Id<Recording>,
        copy: Option<Id<Copy>>,
    ) -> Result<bool> {
        let (u, r) = (user.raw(), recording.raw());
        let changed = match copy {
            Some(c) => {
                let c = c.raw();
                let of = sqlx::query_scalar!(r#"SELECT recording_id AS "r!: i64" FROM copy WHERE id = ?"#, c)
                    .fetch_optional(self.conn())
                    .await?;
                if of != Some(r) {
                    return Err(StoreError::Refused("that copy is not one of this recording's".into()));
                }
                let old = sqlx::query_scalar!(
                    r#"SELECT copy_id AS "c!: i64" FROM copy_preference WHERE user_id = ? AND recording_id = ?"#,
                    u,
                    r
                )
                .fetch_optional(self.conn())
                .await?;
                if old == Some(c) {
                    false
                } else {
                    sqlx::query!("DELETE FROM copy_preference WHERE user_id = ? AND recording_id = ?", u, r)
                        .execute(self.conn())
                        .await?;
                    sqlx::query!(
                        "INSERT INTO copy_preference (user_id, recording_id, copy_id) VALUES (?, ?, ?)",
                        u,
                        r,
                        c
                    )
                    .execute(self.conn())
                    .await?;
                    true
                }
            }
            None => {
                sqlx::query!("DELETE FROM copy_preference WHERE user_id = ? AND recording_id = ?", u, r)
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
