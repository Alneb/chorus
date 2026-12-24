//! A person's decisions about links: link a key to a recording (`manual`, never overwritten by the resolver) or
//! unlink it, optionally keeping it unlinked (`listen_link_block`); and the resolver's own changes of mind. Every
//! listen with the key is logged as changed, so clients sync; likes that followed the old link follow the new one,
//! and ListenBrainz hears about it (feedback moves to the new MBID). What people agree on serves the others who
//! heard the same text (`shared`), and follows when they change their mind.

use chorus_domain::change::{Change, Op};
use chorus_domain::id::{Id, RecordingId, UserId};
use chorus_domain::link::{Link, LinkMethod};
use chorus_domain::listen::MessyKey;

use crate::scrobble::corrupt;
use crate::{Result, Store, WriteTx};

/// What a person's link or unlink changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Relinked {
    /// The recording the key pointed at before.
    pub before: Option<RecordingId>,
    /// Listens with the key (each logged as changed).
    pub listens: u64,
    /// Likes that moved with the key.
    pub likes: u64,
    /// Other people whose link of the text followed.
    pub others: u64,
}

/// The song everybody who linked `key` by hand chose; none when they differ, or nobody did.
async fn agreed(db: impl sqlx::SqliteExecutor<'_>, key: &MessyKey) -> Result<Option<RecordingId>> {
    let songs: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT recording_id FROM listen_link WHERE messy_key = ? AND method = 'manual' LIMIT 2",
    )
    .bind(key.as_str())
    .fetch_all(db)
    .await?;
    Ok(match songs.as_slice() {
        [one] => Some(Id::from_raw(*one)),
        _ => None,
    })
}

/// It names nobody: who heard what is private.
fn shared(song: RecordingId) -> Result<Link> {
    Link::new(song, LinkMethod::Shared, "these names were linked to it by hand on this server")
        .map_err(|e| corrupt("listen_link", "why", e.to_string()))
}

impl Store {
    /// The link people here agree on for `key`: everybody who linked it by hand chose the same song.
    pub async fn agreed_song(&self, key: &MessyKey) -> Result<Option<Link>> {
        agreed(self.reader(), key).await?.map(shared).transpose()
    }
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

    /// The user's listens with `key`; `None` when they have neither a listen nor a like with it.
    async fn listens_of_key(&mut self, user: UserId, key: &MessyKey) -> Result<Option<Vec<i64>>> {
        let ids = self.listen_ids(user, key).await?;
        let nothing = ids.is_empty() && !self.key_has_likes(user, key).await?;
        Ok((!nothing).then_some(ids))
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
        let Some(ids) = self.listens_of_key(user, key).await? else { return Ok(None) };
        let link =
            Link::new(recording, LinkMethod::Manual, why).map_err(|e| corrupt("listen_link", "why", e.to_string()))?;
        let before = self.linked(user, key).await?;
        let likes = match before {
            Some(old) if old != recording => self.move_key_likes(user, key, old, Some(recording)).await?,
            _ => 0,
        };
        self.link_key(user, key, &link).await?;
        let others = self.share_link(user, key).await?;
        Ok(Some(Relinked { before, listens: ids.len() as u64, likes, others }))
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
        let Some(ids) = self.listens_of_key(user, key).await? else { return Ok(None) };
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
        let others = self.share_link(user, key).await?;
        Ok(Some(Relinked { before, listens: ids.len() as u64, likes, others }))
    }

    /// `by` changed their link of `key`: the others who have the text get the song people agree on now
    /// ([`Store::agreed_song`]), and let go of one they no longer do. Returns how many people's link changed.
    async fn share_link(&mut self, by: UserId, key: &MessyKey) -> Result<u64> {
        let song = agreed(self.conn(), key).await?;
        let others: Vec<(i64, Option<i64>, Option<String>)> = sqlx::query_as(
            "SELECT u.id, k.recording_id, k.method FROM user u
             LEFT JOIN listen_link k ON k.user_id = u.id AND k.messy_key = ?1
             WHERE u.id <> ?2 AND (EXISTS (SELECT 1 FROM listen l WHERE l.user_id = u.id AND l.messy_key = ?1)
                                OR EXISTS (SELECT 1 FROM liked l WHERE l.user_id = u.id AND l.messy_key = ?1))",
        )
        .bind(key.as_str())
        .bind(by.raw())
        .fetch_all(self.conn())
        .await?;
        let mut changed = 0;
        for (user, had, method) in others {
            let (user, had) = (Id::from_raw(user), had.map(Id::from_raw));
            let mut moved = false;
            if let Some(had) = had
                && method.as_deref() == Some(LinkMethod::Shared.as_str())
                && song != Some(had)
            {
                moved = self.drop_link(user, key, had).await?;
            }
            if let Some(song) = song
                && self.link_key(user, key, &shared(song)?).await?
            {
                if let Some(had) = had.filter(|h| !moved && *h != song) {
                    self.move_key_likes(user, key, had, Some(song)).await?;
                }
                moved = true;
            }
            changed += u64::from(moved);
        }
        Ok(changed)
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
