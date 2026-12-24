//! A person's decisions about links: link a key to a recording (`manual`, never overwritten by the resolver) or
//! unlink it, optionally keeping it unlinked (`listen_link_block`); and the resolver's own changes of mind. Every
//! listen with the key is logged as changed, so clients sync; likes that followed the old link follow the new one,
//! and ListenBrainz hears about it (feedback moves to the new MBID).

use chorus_domain::change::{Change, Op};
use chorus_domain::id::{Id, RecordingId, UserId};
use chorus_domain::link::{Link, LinkMethod};
use chorus_domain::listen::MessyKey;

use crate::scrobble::corrupt;
use crate::{Result, WriteTx};

/// What a person's link or unlink changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Relinked {
    /// The recording the key pointed at before.
    pub before: Option<RecordingId>,
    /// Listens with the key (each logged as changed).
    pub listens: u64,
    /// Likes that moved with the key.
    pub likes: u64,
}

impl WriteTx {
    /// Whether a person keeps `key` unlinked for `user`.
    pub(crate) async fn kept_unlinked(&mut self, user: UserId, key: &MessyKey) -> Result<bool> {
        let (u, k) = (user.raw(), key.as_str());
        let n = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM listen_link_block WHERE user_id = ? AND messy_key = ?) AS "b!: bool""#,
            u,
            k
        )
        .fetch_one(self.conn())
        .await?;
        Ok(n)
    }

    async fn listen_ids(&mut self, user: UserId, key: &MessyKey) -> Result<Vec<i64>> {
        let (u, k) = (user.raw(), key.as_str());
        Ok(sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM listen WHERE user_id = ? AND messy_key = ?"#, u, k)
            .fetch_all(self.conn())
            .await?)
    }

    /// A person links `key` to `recording` (method `manual`: the resolver never changes it, and
    /// a "keep unlinked" mark is lifted). Every listen with the key is logged as changed; likes
    /// that followed the old link move to the new recording, and unlinked likes of the text are
    /// linked. `None` when the user has nothing with this key.
    pub async fn link_manually(
        &mut self,
        user: UserId,
        key: &MessyKey,
        recording: RecordingId,
        why: &str,
    ) -> Result<Option<Relinked>> {
        let ids = self.listen_ids(user, key).await?;
        if ids.is_empty() && !self.key_has_likes(user, key).await? {
            return Ok(None);
        }
        let link =
            Link::new(recording, LinkMethod::Manual, why).map_err(|e| corrupt("listen_link", "why", e.to_string()))?;
        let before = self.linked(user, key).await?;
        let likes = match before {
            Some(old) if old != recording => self.move_key_likes(user, key, old, Some(recording)).await?,
            _ => 0,
        };
        self.link_key(user, key, &link).await?;
        Ok(Some(Relinked { before, listens: ids.len() as u64, likes }))
    }

    /// The resolver found a better answer for `key` than `from`: the link moves, and likes that followed it
    /// too. Nothing changes when the link isn't the resolver's own any more, or no longer points at `from`.
    pub async fn move_link(&mut self, user: UserId, key: &MessyKey, from: RecordingId, link: &Link) -> Result<bool> {
        if !self.take_own_link(user, key, from).await? {
            return Ok(false);
        }
        self.move_key_likes(user, key, from, Some(link.found.target)).await?;
        self.link_key(user, key, link).await
    }

    /// The resolver no longer takes `from` for `key`'s song: the link goes, the likes that followed it are
    /// unlinked likes again, and the text is looked up anew. Nothing changes as in [`Self::move_link`].
    pub async fn drop_link(&mut self, user: UserId, key: &MessyKey, from: RecordingId) -> Result<bool> {
        if !self.take_own_link(user, key, from).await? {
            return Ok(false);
        }
        self.move_key_likes(user, key, from, None).await?;
        sqlx::query("DELETE FROM listen_lookup WHERE user_id = ? AND messy_key = ?")
            .bind(user.raw())
            .bind(key.as_str())
            .execute(self.conn())
            .await?;
        for id in self.listen_ids(user, key).await? {
            self.record(Change::Listen { user, id: Id::from_raw(id), op: Op::Upsert });
        }
        Ok(true)
    }

    /// Delete the link of `key` to `from`, when the resolver made it.
    async fn take_own_link(&mut self, user: UserId, key: &MessyKey, from: RecordingId) -> Result<bool> {
        let gone = sqlx::query(
            "DELETE FROM listen_link WHERE user_id = ? AND messy_key = ? AND recording_id = ?
               AND method NOT IN ('manual', 'library')",
        )
        .bind(user.raw())
        .bind(key.as_str())
        .bind(from.raw())
        .execute(self.conn())
        .await?;
        Ok(gone.rows_affected() > 0)
    }

    /// A person removes `key`'s link. With `keep`, the key is also kept unlinked (the resolver
    /// won't link it again); without, the resolver may find a link on its next pass. Likes that
    /// followed the link become unlinked likes again. `None` when the user has nothing with this
    /// key.
    pub async fn unlink(&mut self, user: UserId, key: &MessyKey, keep: bool) -> Result<Option<Relinked>> {
        let ids = self.listen_ids(user, key).await?;
        if ids.is_empty() && !self.key_has_likes(user, key).await? {
            return Ok(None);
        }
        let (u, k, now) = (user.raw(), key.as_str(), self.now().0);
        let before = self.linked(user, key).await?;
        sqlx::query!("DELETE FROM listen_link WHERE user_id = ? AND messy_key = ?", u, k).execute(self.conn()).await?;
        if keep {
            sqlx::query!(
                "INSERT OR IGNORE INTO listen_link_block (user_id, messy_key, decided_at) VALUES (?, ?, ?)",
                u,
                k,
                now
            )
            .execute(self.conn())
            .await?;
        } else {
            sqlx::query!("DELETE FROM listen_link_block WHERE user_id = ? AND messy_key = ?", u, k)
                .execute(self.conn())
                .await?;
        }
        let likes = match before {
            Some(old) => self.move_key_likes(user, key, old, None).await?,
            None => 0,
        };
        if before.is_some() {
            for id in &ids {
                self.record(Change::Listen { user, id: Id::from_raw(*id), op: Op::Upsert });
            }
        }
        Ok(Some(Relinked { before, listens: ids.len() as u64, likes }))
    }

    async fn key_has_likes(&mut self, user: UserId, key: &MessyKey) -> Result<bool> {
        let (u, k) = (user.raw(), key.as_str());
        Ok(sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM liked WHERE user_id = ? AND messy_key = ?) AS "b!: bool""#,
            u,
            k
        )
        .fetch_one(self.conn())
        .await?)
    }
}
