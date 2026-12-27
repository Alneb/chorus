//! Saved albums whose songs are still being looked for at the providers (`album_save`,
//! DISCOVERY.md §Saving an album). A row is there while there is something to do or to tell: it goes
//! when the album has its place.

use chorus_domain::download::DownloadFormat;
use chorus_domain::entity::{Recording, Release};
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
    /// Since when it is due: at its first try, when it was asked for.
    pub due: UnixMs,
    /// What is found is downloaded too.
    pub own: Option<Own>,
}

/// An album is wanted as files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Own {
    /// What they are made as; `None`: the server's setting.
    pub format: Option<DownloadFormat>,
}

impl WriteTx {
    /// Look for this album's songs, from now on, and download those found if `own`. A search that is under way and
    /// was to download them still does.
    pub async fn look_for_album(&mut self, user: UserId, at: &str, own: Option<Own>) -> Result<()> {
        let now = self.now().0;
        sqlx::query(
            "INSERT INTO album_save (user_id, at, state, attempts, next_at, owns, format)
             VALUES (?1, ?2, 'looking', 0, ?3, ?4, ?5)
             ON CONFLICT (user_id, at) DO UPDATE SET
               owns = iif(state = 'looking', max(owns, excluded.owns), excluded.owns),
               format = iif(excluded.owns = 1, excluded.format, format),
               state = 'looking', attempts = 0, next_at = excluded.next_at",
        )
        .bind(user.raw())
        .bind(at)
        .bind(now)
        .bind(own.is_some())
        .bind(own.and_then(|o| o.format).map(DownloadFormat::as_str))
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

    /// The album comes whole another way: what is found of it isn't downloaded.
    pub async fn album_comes_otherwise(&mut self, user: UserId, at: &str) -> Result<()> {
        sqlx::query("UPDATE album_save SET owns = 0 WHERE user_id = ? AND at = ?")
            .bind(user.raw())
            .bind(at)
            .execute(self.conn())
            .await?;
        Ok(())
    }

    /// The songs of an edition that have a stream here and no file in `user`'s library, in the album's order.
    pub async fn album_songs_to_own(&mut self, user: UserId, album: Id<Release>) -> Result<Vec<Id<Recording>>> {
        let library = self.library_of(user).await?;
        let songs: Vec<i64> = sqlx::query_scalar(
            "SELECT t.recording_id FROM track t JOIN medium m ON m.id = t.medium_id
              WHERE t.release_id = ?1
                AND EXISTS (SELECT 1 FROM copy c WHERE c.recording_id = t.recording_id AND c.kind = 'remote' AND c.status = 'present')
                AND NOT EXISTS (SELECT 1 FROM copy c JOIN file f ON f.id = c.file_id JOIN library_dir d ON d.id = f.dir_id
                                 WHERE c.recording_id = t.recording_id AND c.kind = 'local' AND c.status = 'present' AND d.library_id = ?2)
              GROUP BY t.recording_id ORDER BY min(m.position), min(t.position)",
        )
        .bind(album.raw())
        .bind(library.raw())
        .fetch_all(self.conn())
        .await?;
        Ok(songs.into_iter().map(Id::from_raw).collect())
    }
}

impl Store {
    /// The album whose turn it is, the longest waiting first.
    pub async fn next_album_save(&self, now: UnixMs) -> Result<Option<AlbumSave>> {
        let row: Option<(i64, String, i64, i64, bool, Option<String>)> = sqlx::query_as(
            "SELECT user_id, at, attempts, next_at, owns, format FROM album_save WHERE next_at <= ? ORDER BY next_at LIMIT 1",
        )
        .bind(now.0)
        .fetch_optional(self.reader())
        .await?;
        Ok(row.map(|(user, at, attempts, due, owns, format)| AlbumSave {
            user: Id::from_raw(user),
            at,
            attempts: u32::try_from(attempts).unwrap_or(u32::MAX),
            due: UnixMs(due),
            own: owns.then(|| Own { format: format.as_deref().and_then(DownloadFormat::parse) }),
        }))
    }

    /// Whether what is found of this album is to be downloaded, as `user` wants it by now.
    pub async fn album_save_own(&self, user: UserId, at: &str) -> Result<Option<Own>> {
        let format: Option<Option<String>> =
            sqlx::query_scalar("SELECT format FROM album_save WHERE user_id = ? AND at = ? AND owns = 1")
                .bind(user.raw())
                .bind(at)
                .fetch_optional(self.reader())
                .await?;
        Ok(format.map(|f| Own { format: f.as_deref().and_then(DownloadFormat::parse) }))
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
        tx.look_for_album(user, "catalogue:1", None).await.unwrap();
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
        tx.look_for_album(user, "catalogue:1", None).await.unwrap();
        tx.album_save_done(&save, true).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.album_save_state(user, "catalogue:1").await.unwrap(), None);
    }

    #[tokio::test]
    async fn an_album_to_download_stays_one_while_it_is_looked_for() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("me").unwrap(), false).await.unwrap();
        let own = Some(Own { format: Some(DownloadFormat::Opus) });
        tx.look_for_album(user, "catalogue:1", own).await.unwrap();
        // Loved meanwhile: that takes nothing back.
        tx.look_for_album(user, "catalogue:1", None).await.unwrap();
        tx.commit().await.unwrap();
        let far = UnixMs(i64::MAX);
        let save = store.next_album_save(far).await.unwrap().unwrap();
        assert_eq!(save.own, own);
        let mut tx = store.write().await.unwrap();
        tx.album_save_done(&save, false).await.unwrap();
        tx.look_for_album(user, "catalogue:1", None).await.unwrap();
        tx.commit().await.unwrap();
        let save = store.next_album_save(far).await.unwrap().unwrap();
        assert_eq!(save.own, None, "the earlier wish ended");
        // Asked for as files while the search for it goes on: what it finds is downloaded.
        assert_eq!(store.album_save_own(user, &save.at).await.unwrap(), None);
        let mut tx = store.write().await.unwrap();
        tx.look_for_album(user, "catalogue:1", own).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.album_save_own(user, &save.at).await.unwrap(), own);
    }
}
