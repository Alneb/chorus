//! Writes that are done once, however often they are asked for (docs/design/SYNC.md §What always holds). One names
//! itself; the name is written in the transaction that does it, so either both are there or neither.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chorus_domain::change::Change;

use crate::{Result, Store, StoreError, WriteTx};

struct Write {
    uid: String,
    noted: AtomicBool,
}

tokio::task_local! {
    /// The write that is being done now.
    static WRITE: Write;
}

/// What came of a write that names itself.
#[derive(Debug, PartialEq, Eq)]
pub enum Once<T> {
    Done(T),
    /// It was done before, or is being done by somebody else who was faster.
    Before,
}

impl Store {
    /// Do `work`, the write named `uid`, unless it was done already. `is_done`: what came of it is a success, even if
    /// there was nothing to change.
    pub async fn once<T>(
        &self,
        uid: &str,
        work: impl Future<Output = T>,
        is_done: impl FnOnce(&T) -> bool,
    ) -> Result<Once<T>> {
        if self.was_written(uid).await? {
            return Ok(Once::Before);
        }
        let write = Write { uid: uid.to_owned(), noted: AtomicBool::new(false) };
        let (answer, noted) = WRITE
            .scope(write, async {
                let answer = work.await;
                (answer, WRITE.with(|w| w.noted.load(Ordering::Relaxed)))
            })
            .await;
        if noted {
            return Ok(Once::Done(answer));
        }
        if !is_done(&answer) {
            // Refused; or a twin of it came first, and this one was stopped at its commit.
            return Ok(if self.was_written(uid).await? { Once::Before } else { Once::Done(answer) });
        }
        // Nothing changed. Later it would: what is there now may be another's by then.
        let mut tx = self.write().await?;
        tx.write_down(uid).await?;
        tx.commit().await?;
        Ok(Once::Done(answer))
    }

    async fn was_written(&self, uid: &str) -> Result<bool> {
        Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM written WHERE uid = ?)")
            .bind(uid)
            .fetch_one(self.reader())
            .await?)
    }

    /// Forget the names of writes done longer ago than `age`: nobody sends those again.
    pub async fn forget_written(&self, age: Duration) -> Result<u64> {
        let age = i64::try_from(age.as_millis()).unwrap_or(i64::MAX);
        let mut tx = self.write().await?;
        let gone = sqlx::query("DELETE FROM written WHERE at < ?")
            .bind(crate::now().0.saturating_sub(age))
            .execute(tx.conn())
            .await?
            .rows_affected();
        tx.commit().await?;
        Ok(gone)
    }
}

/// Whether `change` is what a person's write does, not something noticed on the way to it.
pub(crate) const fn is_a_write(change: &Change) -> bool {
    matches!(
        change,
        Change::Like { .. }
            | Change::AlbumStar { .. }
            | Change::ArtistStar { .. }
            | Change::Rating { .. }
            | Change::Exclusion { .. }
            | Change::Playlist { .. }
            | Change::Queue { .. }
    )
}

impl WriteTx {
    /// Whether the name went in: `false`, it is there.
    async fn write_down(&mut self, uid: &str) -> Result<bool> {
        let at = self.now().0;
        let rows = sqlx::query("INSERT INTO written (uid, at) VALUES (?, ?) ON CONFLICT DO NOTHING")
            .bind(uid)
            .bind(at)
            .execute(self.conn())
            .await?
            .rows_affected();
        Ok(rows > 0)
    }

    /// Before a commit that `writes` something of a person's: the name of the write that does it, if it has one and
    /// isn't noted yet. An error keeps it from being done twice.
    pub(crate) async fn name_write(&mut self, writes: bool) -> Result<bool> {
        let uid = WRITE.try_with(|w| (!w.noted.load(Ordering::Relaxed)).then(|| w.uid.clone())).ok().flatten();
        let Some(uid) = uid.filter(|_| writes) else { return Ok(false) };
        if self.write_down(&uid).await? {
            return Ok(true);
        }
        Err(StoreError::Refused("this was done already".into()))
    }
}

/// The transaction with the name in it is committed.
pub(crate) fn named() {
    let _ = WRITE.try_with(|w| w.noted.store(true, Ordering::Relaxed));
}

#[cfg(test)]
mod tests {
    use chorus_domain::like::Feeling;

    use super::*;
    use crate::LikeKey;
    use crate::testutil::{add_file, file, store};

    #[tokio::test]
    async fn a_write_sent_again_does_not_undo_what_came_between() {
        let (store, _dir) = store().await;
        let (song, _) = add_file(&store, &file("a.opus", "Archangel", 1, chorus_domain::audio::Codec::Opus)).await;
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        let key = LikeKey { recording: Some(song), text: None, recording_mbid: None };
        let feel = async |feeling| {
            let mut tx = store.write().await?;
            tx.set_like(user, &key, feeling).await?;
            tx.commit().await.map(drop)
        };
        let love = |uid| store.once(uid, feel(Some(Feeling::Love)), Result::is_ok);
        assert!(matches!(love("first").await.unwrap(), Once::Done(Ok(()))));
        // Nothing to change, and still done.
        assert!(matches!(love("second").await.unwrap(), Once::Done(Ok(()))));
        feel(None).await.unwrap();
        assert!(matches!(love("first").await.unwrap(), Once::Before));
        assert!(matches!(love("second").await.unwrap(), Once::Before));
        let likes: i64 = sqlx::query_scalar("SELECT count(*) FROM liked").fetch_one(store.reader()).await.unwrap();
        assert_eq!(likes, 0);

        // What failed wasn't done.
        let failed = store.once("third", async { Err::<(), _>("no") }, Result::is_ok).await.unwrap();
        assert_eq!(failed, Once::Done(Err("no")));
        assert!(matches!(love("third").await.unwrap(), Once::Done(Ok(()))));
        assert_eq!(store.forget_written(Duration::from_secs(60)).await.unwrap(), 0);
    }
}
