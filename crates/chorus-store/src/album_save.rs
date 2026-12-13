//! Saved albums whose songs are still being looked for at the providers (`album_save`,
//! DISCOVERY.md §Saving an album). A row is there while there is something to do or to tell: it goes
//! when the album has its place.

use chorus_domain::id::{Id, UserId};
use chorus_domain::time::UnixMs;

use crate::{Result, Store, StoreError, WriteTx};

chorus_domain::wire_enum! {
    /// Where the search for an album's songs stands.
    pub enum SaveState {
        /// Looking, or waiting for a provider to answer again.
        Looking = "looking",
        /// Every provider answered and no song was sure: nothing was saved.
        Nothing = "nothing",
    }
}

/// An album to look for now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumSave {
    pub user: UserId,
    /// The album's address (`chorus-services`' `AlbumAt`, as text).
    pub at: String,
    /// How often it was tried.
    pub attempts: u32,
}

impl WriteTx {
    /// Look for this album's songs, from now on.
    pub async fn look_for_album(&mut self, user: UserId, at: &str) -> Result<()> {
        let (user, now) = (user.raw(), self.now().0);
        sqlx::query!(
            "INSERT INTO album_save (user_id, at, state, attempts, next_at) VALUES (?1, ?2, 'looking', 0, ?3)
             ON CONFLICT (user_id, at) DO UPDATE SET state = 'looking', attempts = 0, next_at = excluded.next_at",
            user,
            at,
            now
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// A provider didn't answer: try again at `next`.
    pub async fn album_save_later(&mut self, save: &AlbumSave, next: UnixMs) -> Result<()> {
        let user = save.user.raw();
        sqlx::query!(
            "UPDATE album_save SET attempts = attempts + 1, next_at = ? WHERE user_id = ? AND at = ?",
            next.0,
            user,
            save.at
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The search is over: forget it, or remember that it found nothing.
    pub async fn album_save_done(&mut self, save: &AlbumSave, found: bool) -> Result<()> {
        let user = save.user.raw();
        if found {
            sqlx::query!("DELETE FROM album_save WHERE user_id = ? AND at = ?", user, save.at)
                .execute(self.conn())
                .await?;
        } else {
            sqlx::query!(
                "UPDATE album_save SET state = 'nothing', next_at = NULL WHERE user_id = ? AND at = ?",
                user,
                save.at
            )
            .execute(self.conn())
            .await?;
        }
        Ok(())
    }
}

impl Store {
    /// The album whose turn it is, the longest waiting first.
    pub async fn next_album_save(&self, now: UnixMs) -> Result<Option<AlbumSave>> {
        let row = sqlx::query!(
            r#"SELECT user_id AS "user!: i64", at AS "at!: String", attempts AS "attempts!: i64"
               FROM album_save WHERE next_at <= ? ORDER BY next_at LIMIT 1"#,
            now.0
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(row.map(|r| AlbumSave {
            user: Id::from_raw(r.user),
            at: r.at,
            attempts: u32::try_from(r.attempts).unwrap_or(u32::MAX),
        }))
    }

    /// What the search for this album's songs has to say to `user`.
    pub async fn album_save_state(&self, user: UserId, at: &str) -> Result<Option<SaveState>> {
        let user = user.raw();
        let state = sqlx::query_scalar!(
            r#"SELECT state AS "s!: String" FROM album_save WHERE user_id = ? AND at = ?"#,
            user,
            at
        )
        .fetch_optional(self.reader())
        .await?;
        state
            .map(|s| SaveState::parse(&s).ok_or(StoreError::Corrupt { table: "album_save", column: "state", value: s }))
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::store;

    #[tokio::test]
    async fn a_search_waits_its_turn_and_tells_when_it_found_nothing() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("me").unwrap(), false).await.unwrap();
        tx.look_for_album(user, "catalogue:1").await.unwrap();
        tx.commit().await.unwrap();
        let far = UnixMs(i64::MAX);
        let save = store.next_album_save(far).await.unwrap().unwrap();
        assert_eq!((save.at.as_str(), save.attempts), ("catalogue:1", 0));
        assert_eq!(store.next_album_save(UnixMs(0)).await.unwrap(), None, "not yet");

        let mut tx = store.write().await.unwrap();
        tx.album_save_later(&save, far).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.next_album_save(far).await.unwrap().unwrap().attempts, 1);

        let mut tx = store.write().await.unwrap();
        tx.album_save_done(&save, false).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.next_album_save(far).await.unwrap(), None);
        assert_eq!(store.album_save_state(user, "catalogue:1").await.unwrap(), Some(SaveState::Nothing));
        // Saving it again looks again.
        let mut tx = store.write().await.unwrap();
        tx.look_for_album(user, "catalogue:1").await.unwrap();
        tx.album_save_done(&save, true).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.album_save_state(user, "catalogue:1").await.unwrap(), None);
    }
}
