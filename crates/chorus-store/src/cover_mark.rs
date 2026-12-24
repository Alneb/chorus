//! What each edition shows as its cover, as a mark that changes with the picture (`release.cover_mark`,
//! docs/design/COVER-ART.md §Addresses). The marks are made in chorus-services, which knows the pictures.

use chorus_domain::change::{Change, Op};
use chorus_domain::entity::{Release, ReleaseGroup};
use chorus_domain::id::{Id, ReleaseUid};

use crate::browse::uid_of;
use crate::{Result, Store, WriteTx};

/// An edition whose cover is to be looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToMark {
    pub release: Id<Release>,
    pub uid: ReleaseUid,
    /// Its mark so far; empty: it had no picture; `None`: nobody looked yet.
    pub was: Option<String>,
}

fn to_mark((id, uuid, was): (i64, String, Option<String>)) -> Result<ToMark> {
    Ok(ToMark { release: Id::from_raw(id), uid: uid_of("release", uuid)?, was })
}

impl Store {
    /// Every edition, with its mark.
    pub async fn cover_marks(&self) -> Result<Vec<ToMark>> {
        let rows: Vec<(i64, String, Option<String>)> =
            sqlx::query_as("SELECT id, uuid, cover_mark FROM release ORDER BY id").fetch_all(self.reader()).await?;
        rows.into_iter().map(to_mark).collect()
    }

    /// The editions of one album, with their marks.
    pub async fn cover_marks_of(&self, album: Id<ReleaseGroup>) -> Result<Vec<ToMark>> {
        let rows: Vec<(i64, String, Option<String>)> =
            sqlx::query_as("SELECT id, uuid, cover_mark FROM release WHERE release_group_id = ? ORDER BY id")
                .bind(album.raw())
                .fetch_all(self.reader())
                .await?;
        rows.into_iter().map(to_mark).collect()
    }

    /// The editions whose cover may be another one after the changes since `seq`: those that changed or whose
    /// songs did, and the others of their albums, which may show theirs.
    pub async fn cover_marks_since(&self, seq: i64) -> Result<Vec<ToMark>> {
        let rows: Vec<(i64, String, Option<String>)> = sqlx::query_as(
            "WITH said AS MATERIALIZED (
                 SELECT DISTINCT entity, coalesce(json_extract(body, '$.recording'), json_extract(body, '$.id')) AS id
                 FROM change WHERE seq > ? AND entity IN ('artist', 'release', 'recording', 'assets')),
             touched AS (
                 SELECT id FROM said WHERE entity = 'release'
                 UNION SELECT t.release_id FROM said JOIN track t ON t.recording_id = said.id
                       WHERE said.entity IN ('recording', 'assets')),
             albums AS (SELECT DISTINCT r.release_group_id AS id FROM touched JOIN release r ON r.id = touched.id)
             SELECT r.id, r.uuid, r.cover_mark FROM albums JOIN release r ON r.release_group_id = albums.id ORDER BY r.id",
        )
        .bind(seq)
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(to_mark).collect()
    }
}

impl WriteTx {
    /// Keep the mark of an edition's cover (empty: it has none). Clients hear of it when they may hold another
    /// picture, and of its songs when these get or lose the address of one. The first mark of a picture is told
    /// nobody: whoever has the album was given an address already.
    pub async fn mark_cover(&mut self, of: &ToMark, mark: &str) -> Result<()> {
        let id = of.release.raw();
        let kept = sqlx::query("UPDATE release SET cover_mark = ? WHERE id = ? AND cover_mark IS NOT ?")
            .bind(mark)
            .bind(id)
            .bind(mark)
            .execute(self.conn())
            .await?;
        if kept.rows_affected() == 0 {
            return Ok(());
        }
        let had_none = of.was.as_deref() == Some("");
        if of.was.is_some() || mark.is_empty() {
            self.record(Change::Release { id: of.release, op: Op::Upsert });
        }
        if had_none != mark.is_empty() {
            let songs: Vec<i64> = sqlx::query_scalar("SELECT DISTINCT recording_id FROM track WHERE release_id = ?")
                .bind(id)
                .fetch_all(self.conn())
                .await?;
            for song in songs {
                self.record(Change::Recording { id: Id::from_raw(song), op: Op::Upsert });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use super::*;
    use crate::testutil::{add_file, file, store};

    async fn latest(store: &Store) -> i64 {
        sqlx::query_scalar("SELECT ifnull(max(seq), 0) FROM change").fetch_one(store.reader()).await.unwrap()
    }

    async fn told(store: &Store, since: i64) -> Vec<String> {
        sqlx::query_scalar("SELECT entity FROM change WHERE seq > ? ORDER BY entity")
            .bind(since)
            .fetch_all(store.reader())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn clients_hear_of_another_picture_and_only_then() {
        let (store, _dir) = store().await;
        add_file(&store, &file("Untrue/1.opus", "Archangel", 1, Codec::Opus)).await;
        add_file(&store, &file("Untrue/2.opus", "Near Dark", 2, Codec::Opus)).await;
        let mark = async |to: &str| {
            let of = store.cover_marks().await.unwrap().remove(0);
            let since = latest(&store).await;
            let mut tx = store.write().await.unwrap();
            tx.mark_cover(&of, to).await.unwrap();
            tx.commit().await.unwrap();
            assert_eq!(store.cover_marks().await.unwrap()[0].was.as_deref(), Some(to));
            told(&store, since).await
        };
        assert!(mark("one").await.is_empty(), "the first look says nothing new");
        assert_eq!(mark("one").await, [""; 0]);
        assert_eq!(mark("two").await, ["release"]);
        assert_eq!(mark("").await, ["recording", "recording", "release"], "no address any more");
        assert_eq!(mark("one").await, ["recording", "recording", "release"]);
    }

    #[tokio::test]
    async fn only_what_changed_is_looked_at() {
        let (store, _dir) = store().await;
        for album in ["Untrue", "Kindred"] {
            let mut f = file(&format!("{album}/1.opus"), &format!("Song of {album}"), 1, Codec::Opus);
            f.tags.album = album.into();
            add_file(&store, &f).await;
        }
        let all = store.cover_marks().await.unwrap();
        assert_eq!(all.len(), 2);
        let since = latest(&store).await;
        assert_eq!(store.cover_marks_since(since).await.unwrap(), []);
        assert_eq!(store.cover_marks_since(0).await.unwrap(), all);
        let mut tx = store.write().await.unwrap();
        tx.record(Change::Release { id: all[1].release, op: Op::Upsert });
        tx.commit().await.unwrap();
        assert_eq!(store.cover_marks_since(since).await.unwrap(), all[1..]);
        let song: i64 = sqlx::query_scalar("SELECT recording_id FROM track WHERE release_id = ?")
            .bind(all[0].release.raw())
            .fetch_one(store.reader())
            .await
            .unwrap();
        let since = latest(&store).await;
        let mut tx = store.write().await.unwrap();
        tx.record(Change::Assets { recording: Id::from_raw(song) });
        tx.commit().await.unwrap();
        assert_eq!(store.cover_marks_since(since).await.unwrap(), all[..1]);
    }
}
