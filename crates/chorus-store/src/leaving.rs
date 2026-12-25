//! Accounts an administrator deleted: switched off at once, erased [`LEAVING_FOR_MS`] later, and brought back
//! any time before that [G-001]. Nothing is deleted at ListenBrainz or Last.fm: their queue and key go with the
//! rows, and no job is made.

use chorus_domain::change::{Change, Op};
use chorus_domain::id::{Id, PlaylistId, UserId};
use chorus_domain::time::UnixMs;

use crate::auth::Disabled;
use crate::{Result, Store, WriteTx};

/// How long a deleted account can be brought back: 30 days.
pub const LEAVING_FOR_MS: i64 = 30 * 86_400_000;

/// An account on its way out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leaving {
    /// From then on all of it may be gone.
    pub erase_at: UnixMs,
    /// What switching it off ended.
    pub ended: Disabled,
}

impl Store {
    /// The accounts whose time has come.
    pub async fn users_to_erase(&self, now: UnixMs) -> Result<Vec<UserId>> {
        let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM user WHERE erase_at <= ? ORDER BY erase_at, id")
            .bind(now.0)
            .fetch_all(self.reader())
            .await?;
        Ok(ids.into_iter().map(Id::from_raw).collect())
    }

    /// `user`'s playlists that nobody would take over (the trigger `user_hands_over_playlists`): erased with them.
    pub async fn playlists_erased_with(&self, user: UserId) -> Result<Vec<PlaylistId>> {
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT p.id FROM playlist p WHERE p.owner_id = ?1 AND NOT EXISTS (
                 SELECT 1 FROM playlist_member m JOIN user u ON u.id = m.user_id
                 WHERE m.playlist_id = p.id AND m.user_id <> ?1 AND u.guest = 0 AND u.disabled_at IS NULL)
             ORDER BY p.id",
        )
        .bind(user.raw())
        .fetch_all(self.reader())
        .await?;
        Ok(ids.into_iter().map(Id::from_raw).collect())
    }
}

impl WriteTx {
    /// Delete an account: it is disabled now ([`Self::set_disabled`]) and erased in [`LEAVING_FOR_MS`]. Again: the
    /// first date stays. Refused for the last enabled administrator. `None`: no such user.
    pub async fn start_leaving(&mut self, user: UserId) -> Result<Option<Leaving>> {
        let Some(ended) = self.set_disabled(user, true).await? else { return Ok(None) };
        let at = self.now().0 + LEAVING_FOR_MS;
        let erase_at: i64 =
            sqlx::query_scalar("UPDATE user SET erase_at = coalesce(erase_at, ?) WHERE id = ? RETURNING erase_at")
                .bind(at)
                .bind(user.raw())
                .fetch_one(self.conn())
                .await?;
        Ok(Some(Leaving { erase_at: UnixMs(erase_at), ended }))
    }

    /// Bring an account back as it was: who had been disabled before it was deleted is so still. `false`: it
    /// wasn't leaving.
    pub async fn stop_leaving(&mut self, user: UserId) -> Result<bool> {
        let done = sqlx::query(
            "UPDATE user SET disabled_at = CASE WHEN disabled_at < erase_at - ?1 THEN disabled_at END, erase_at = NULL
             WHERE id = ?2 AND erase_at IS NOT NULL",
        )
        .bind(LEAVING_FOR_MS)
        .bind(user.raw())
        .execute(self.conn())
        .await?;
        Ok(done.rows_affected() == 1)
    }

    /// Erase an account whose time has come, with everything that is its own; the name it had. `None`: it was
    /// brought back meanwhile. Shared playlists go to somebody who is in them (the trigger
    /// `user_hands_over_playlists`); what the person changed in the library stays, under no name.
    pub async fn erase_user(&mut self, user: UserId, now: UnixMs) -> Result<Option<String>> {
        let u = user.raw();
        let name: Option<String> = sqlx::query_scalar("SELECT name FROM user WHERE id = ? AND erase_at <= ?")
            .bind(u)
            .bind(now.0)
            .fetch_optional(self.conn())
            .await?;
        let Some(name) = name else { return Ok(None) };
        let owned: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM playlist WHERE owner_id = ?1 UNION SELECT id FROM playlist_deleted WHERE owner_id = ?1",
        )
        .bind(u)
        .fetch_all(self.conn())
        .await?;
        let members: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT m.playlist_id, m.user_id FROM playlist_member m JOIN playlist p ON p.id = m.playlist_id
             WHERE p.owner_id = ?",
        )
        .bind(u)
        .fetch_all(self.conn())
        .await?;
        let joined: Vec<i64> = sqlx::query_scalar("SELECT playlist_id FROM playlist_member WHERE user_id = ?")
            .bind(u)
            .fetch_all(self.conn())
            .await?;

        sqlx::query("DELETE FROM user WHERE id = ?").bind(u).execute(self.conn()).await?;

        let ids = crate::browse::id_list(&owned)?;
        let stayed: Vec<i64> =
            sqlx::query_scalar("SELECT id FROM playlist WHERE id IN (SELECT value FROM json_each(?))")
                .bind(&ids)
                .fetch_all(self.conn())
                .await?;
        // Who follows one of them hears of its new owner, or that it is gone.
        for (playlist, member) in members {
            if !stayed.contains(&playlist) {
                self.record(Change::Playlist {
                    user: Id::from_raw(member),
                    id: Id::from_raw(playlist),
                    op: Op::Delete,
                });
            }
        }
        for playlist in stayed.into_iter().chain(joined) {
            self.tell_everyone(Id::from_raw(playlist), Op::Upsert).await?;
        }
        // Their marks were a journal only they could read; a playlist's history goes with it.
        sqlx::query("DELETE FROM event WHERE kind = 'mark' AND actor = 'user:' || ?")
            .bind(u)
            .execute(self.conn())
            .await?;
        sqlx::query(
            "DELETE FROM event WHERE kind = 'playlist'
                 AND json_extract(payload, '$.playlist') IN (SELECT value FROM json_each(?))
                 AND json_extract(payload, '$.playlist') NOT IN (SELECT id FROM playlist)
                 AND json_extract(payload, '$.playlist') NOT IN (SELECT id FROM playlist_deleted)",
        )
        .bind(&ids)
        .execute(self.conn())
        .await?;
        Ok(Some(name))
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::RecordingId;
    use chorus_domain::like::Feeling;
    use chorus_domain::outbox::Sink;
    use chorus_domain::playlist::Role;

    use super::*;
    use crate::StoreError;
    use crate::like::LikeKey;
    use crate::playlist::testing::{World, entry, world};
    use crate::sink::test_support::add_account;

    fn love(song: RecordingId) -> LikeKey {
        LikeKey { recording: Some(song), text: None, recording_mbid: None }
    }

    const LATER: UnixMs = UnixMs(i64::MAX);

    async fn leave(w: &World, user: UserId) -> Leaving {
        let mut tx = w.store.write().await.unwrap();
        let leaving = tx.start_leaving(user).await.unwrap().unwrap();
        tx.commit().await.unwrap();
        leaving
    }

    async fn erase(w: &World, user: UserId, now: UnixMs) -> Option<String> {
        let mut tx = w.store.write().await.unwrap();
        let name = tx.erase_user(user, now).await.unwrap();
        tx.commit().await.unwrap();
        name
    }

    async fn erase_at(w: &World, user: UserId) -> Option<UnixMs> {
        w.store.users().await.unwrap().into_iter().find(|u| u.user.id == user).unwrap().erase_at
    }

    #[tokio::test]
    async fn a_deleted_account_is_off_at_once_and_erased_only_when_its_time_has_come() {
        let w = world().await;
        let before = crate::now().0;
        let leaving = leave(&w, w.friend).await;
        assert!(leaving.erase_at.0 >= before + LEAVING_FOR_MS && leaving.erase_at.0 <= crate::now().0 + LEAVING_FOR_MS);
        assert!(w.store.user_by_id(w.friend).await.unwrap().unwrap().disabled);
        assert_eq!(leave(&w, w.friend).await.erase_at, leaving.erase_at, "asked twice: the first date stays");
        assert_eq!(erase_at(&w, w.friend).await, Some(leaving.erase_at));

        let early = UnixMs(leaving.erase_at.0 - 1);
        assert_eq!(w.store.users_to_erase(early).await.unwrap(), []);
        assert_eq!(erase(&w, w.friend, early).await, None);
        assert_eq!(w.store.users_to_erase(leaving.erase_at).await.unwrap(), [w.friend]);
        assert_eq!(erase(&w, w.friend, leaving.erase_at).await.as_deref(), Some("friend"));
        assert_eq!(w.store.user_by_id(w.friend).await.unwrap(), None);
        assert_eq!(erase(&w, w.friend, LATER).await, None, "gone already");

        // The last administrator stays, and nobody else is touched.
        let mut tx = w.store.write().await.unwrap();
        assert!(matches!(tx.start_leaving(w.owner).await, Err(StoreError::Refused(_))));
        assert_eq!(tx.start_leaving(Id::from_raw(999)).await.unwrap(), None);
        drop(tx);
        assert_eq!(erase_at(&w, w.stranger).await, None);
    }

    #[tokio::test]
    async fn an_account_comes_back_as_it_was() {
        let w = world().await;
        leave(&w, w.friend).await;
        let mut tx = w.store.write().await.unwrap();
        assert!(tx.stop_leaving(w.friend).await.unwrap());
        assert!(!tx.stop_leaving(w.friend).await.unwrap(), "not leaving any more");
        tx.commit().await.unwrap();
        assert!(!w.store.user_by_id(w.friend).await.unwrap().unwrap().disabled);
        assert_eq!(erase(&w, w.friend, LATER).await, None, "brought back: never erased");

        // Somebody locked out before they were deleted isn't let in by coming back.
        let mut tx = w.store.write().await.unwrap();
        sqlx::query("UPDATE user SET disabled_at = 5 WHERE id = ?")
            .bind(w.friend.raw())
            .execute(tx.conn())
            .await
            .unwrap();
        tx.start_leaving(w.friend).await.unwrap();
        assert!(tx.stop_leaving(w.friend).await.unwrap());
        tx.commit().await.unwrap();
        assert!(w.store.user_by_id(w.friend).await.unwrap().unwrap().disabled);

        // Letting them in is enough to keep the account, too.
        leave(&w, w.friend).await;
        let mut tx = w.store.write().await.unwrap();
        tx.set_disabled(w.friend, false).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(erase_at(&w, w.friend).await, None);
    }

    /// A shared playlist never goes to a guest or to somebody locked out, however early they joined; and with
    /// nobody else in it, it is erased.
    #[tokio::test]
    async fn a_playlist_is_handed_to_nobody_who_could_not_use_it() {
        let w = world().await;
        let mut tx = w.store.write().await.unwrap();
        let other = tx.create_user(&chorus_domain::user::UserName::parse("other").unwrap(), true).await.unwrap();
        let heir = tx.create_user(&chorus_domain::user::UserName::parse("heir").unwrap(), false).await.unwrap();
        let ours = tx.create_playlist(w.owner, None, "Ours").await.unwrap();
        let theirs = tx.create_playlist(w.owner, None, "Theirs").await.unwrap();
        let mine = tx.create_playlist(w.owner, None, "Mine").await.unwrap();
        tx.add_playlist_entries(w.owner, ours, crate::Place::End, &[entry(w.recs[0])]).await.unwrap();
        for list in [ours, theirs] {
            tx.set_playlist_member(w.owner, list, w.friend, Some(Role::Editor)).await.unwrap();
            tx.set_playlist_member(w.owner, list, w.stranger, Some(Role::Editor)).await.unwrap();
        }
        tx.set_playlist_member(w.owner, ours, heir, Some(Role::Viewer)).await.unwrap();
        tx.set_guest(w.friend, true).await.unwrap();
        tx.set_disabled(w.stranger, true).await.unwrap();
        tx.start_leaving(w.owner).await.unwrap().unwrap();
        tx.commit().await.unwrap();
        assert_eq!(w.store.playlists_erased_with(w.owner).await.unwrap(), [theirs, mine]);

        let seen = *w.store.subscribe().borrow();
        assert_eq!(erase(&w, w.owner, LATER).await.as_deref(), Some("owner"));
        let kept = w.store.playlist(heir, ours).await.unwrap();
        assert_eq!((kept.owner_name.as_str(), kept.access), ("heir", chorus_domain::playlist::Access::Owner));
        assert_eq!(w.store.playlist_entries(heir, ours).await.unwrap().len(), 1, "with its songs");
        for gone in [theirs, mine] {
            assert!(w.store.playlist_access(other, gone).await.unwrap().is_none());
        }
        // The new owner's devices hear of it, and who was in the other one that it is gone.
        let told: Vec<(i64, String)> = sqlx::query_as(
            "SELECT user_id, body ->> 'op' FROM change WHERE entity = 'playlist' AND seq > ? ORDER BY seq",
        )
        .bind(seen)
        .fetch_all(w.store.reader())
        .await
        .unwrap();
        assert!(told.contains(&(heir.raw(), "upsert".into())), "{told:?}");
        assert!(told.contains(&(w.stranger.raw(), "delete".into())), "{told:?}");
    }

    #[tokio::test]
    async fn what_was_private_is_gone_and_the_key_with_it() {
        let w = world().await;
        let mut tx = w.store.write().await.unwrap();
        add_account(&mut tx, w.friend, Sink::ListenBrainz).await;
        add_account(&mut tx, w.stranger, Sink::ListenBrainz).await;
        for user in [w.friend, w.stranger] {
            tx.set_like(user, &love(w.recs[0]), Some(Feeling::Love)).await.unwrap();
            let list = tx.create_playlist(user, None, "Private").await.unwrap();
            tx.rename_playlist(user, list, "Very private").await.unwrap();
        }
        tx.start_leaving(w.friend).await.unwrap();
        tx.commit().await.unwrap();
        erase(&w, w.friend, LATER).await;

        let count = async |sql: &'static str, user: UserId| -> i64 {
            sqlx::query_scalar(sql).bind(user.raw()).fetch_one(w.store.reader()).await.unwrap()
        };
        for sql in [
            "SELECT count(*) FROM scrobble_account WHERE user_id = ?",
            "SELECT count(*) FROM liked WHERE user_id = ?",
            "SELECT count(*) FROM playlist WHERE owner_id = ?",
            "SELECT count(*) FROM event WHERE actor = 'user:' || ?",
        ] {
            assert_eq!(count(sql, w.friend).await, 0, "{sql}");
            assert!(count(sql, w.stranger).await > 0, "somebody else's stays: {sql}");
        }
        let broken: Vec<(String,)> =
            sqlx::query_as("SELECT \"table\" FROM pragma_foreign_key_check").fetch_all(w.store.reader()).await.unwrap();
        assert_eq!(broken, []);
    }

    /// Whoever is locked out or leaving sends nothing: what waits stays until they are let in again.
    #[tokio::test]
    async fn a_disabled_persons_scrobbles_and_loves_wait() {
        let w = world().await;
        let mut tx = w.store.write().await.unwrap();
        add_account(&mut tx, w.friend, Sink::ListenBrainz).await;
        tx.set_like(w.friend, &love(w.recs[0]), Some(Feeling::Love)).await.unwrap();
        tx.set_disabled(w.friend, true).await.unwrap();
        tx.commit().await.unwrap();
        let mut tx = w.store.write().await.unwrap();
        assert_eq!(tx.claim_due_jobs(Sink::ListenBrainz, LATER, 10, 0).await.unwrap().len(), 0);
        tx.set_disabled(w.friend, false).await.unwrap();
        assert_eq!(tx.claim_due_jobs(Sink::ListenBrainz, LATER, 10, 0).await.unwrap().len(), 1);
    }

    /// A new table that names a person says what becomes of its rows when that person is erased; one that only
    /// keeps the number would hold their data for ever, or keep them from being erased. Rows may go with another
    /// table's, which is asked the same.
    #[tokio::test]
    async fn every_table_says_what_becomes_of_a_persons_rows() {
        let w = world().await;
        let columns: Vec<(String, String, Option<String>)> = sqlx::query_as(
            "SELECT m.name, c.name, f.on_delete FROM sqlite_master m JOIN pragma_table_info(m.name) c
             LEFT JOIN pragma_foreign_key_list(m.name) f ON f.\"from\" = c.name
             WHERE m.type = 'table' AND (f.\"table\" IS NOT NULL OR c.name IN ('user_id', 'owner_id'))",
        )
        .fetch_all(w.store.reader())
        .await
        .unwrap();
        assert!(columns.len() > 40, "the schema was read ({})", columns.len());
        for (table, column, then) in columns {
            assert!(matches!(then.as_deref(), Some("CASCADE" | "SET NULL")), "{table}.{column}: {then:?}");
        }
    }
}
