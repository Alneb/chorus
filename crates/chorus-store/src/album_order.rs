//! The library's albums in a chosen order, page by page.

use chorus_domain::id::UserId;

use crate::{AlbumRow, Result, Store};

/// The order of an album list (Subsonic `getAlbumList2` types that chorus supports).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlbumOrder {
    /// Recently added first.
    Newest,
    AlphabeticalByName,
    AlphabeticalByArtist,
    Random,
}

/// Which editions of an album a list names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Editions {
    /// Each one, as an album of its own (Subsonic knows no editions).
    Every,
    /// One per album (`album_front`); its page leads to the others.
    Front,
}

impl Store {
    /// One page of albums in the given order.
    ///
    /// Ids first, then [`Self::album_rows`] for just that page. Each order is its own static
    /// query so SQLite can walk an index (`release_by_created` and friends in the schema) instead of sorting every release with
    /// its computed columns (docs/design/PERF.md).
    pub async fn albums(&self, order: AlbumOrder, editions: Editions, offset: u32, size: u32) -> Result<Vec<AlbumRow>> {
        let (offset, size, every) = (i64::from(offset), i64::from(size), editions == Editions::Every);
        let ids = match order {
            AlbumOrder::Newest => {
                sqlx::query_scalar!(
                    r#"SELECT r.id AS "id!: i64" FROM release r WHERE r.hidden = 0 AND r.owned = 1
                       AND (?3 OR r.id = (SELECT f.release_id FROM album_front f WHERE f.release_group_id = r.release_group_id))
                       ORDER BY r.created_at DESC, r.id DESC LIMIT ?1 OFFSET ?2"#,
                    size,
                    offset,
                    every
                )
                .fetch_all(self.reader())
                .await?
            }
            AlbumOrder::AlphabeticalByName => {
                sqlx::query_scalar!(
                    r#"SELECT ra.release_id AS "id!: i64" FROM release_alias ra JOIN release r ON r.id = ra.release_id
                       WHERE ra.is_primary = 1 AND r.hidden = 0 AND r.owned = 1
                         AND (?3 OR r.id = (SELECT f.release_id FROM album_front f WHERE f.release_group_id = r.release_group_id))
                       ORDER BY ra.text COLLATE NOCASE, ra.release_id LIMIT ?1 OFFSET ?2"#,
                    size,
                    offset,
                    every
                )
                .fetch_all(self.reader())
                .await?
            }
            AlbumOrder::AlphabeticalByArtist => {
                // By the first credited artist, walking a partial index (`artist_credit_part_first_by_name`). Every
                // release has a first credit (the store refuses uncredited files), so none is
                // missing from this order.
                sqlx::query_scalar!(
                    r#"SELECT r.id AS "id!: i64" FROM artist_credit_part c JOIN release r ON r.credit_id = c.credit_id
                       WHERE c.position = 0 AND r.hidden = 0 AND r.owned = 1
                         AND (?3 OR r.id = (SELECT f.release_id FROM album_front f WHERE f.release_group_id = r.release_group_id))
                       ORDER BY c.credited_as COLLATE NOCASE, c.credit_id, r.id LIMIT ?1 OFFSET ?2"#,
                    size,
                    offset,
                    every
                )
                .fetch_all(self.reader())
                .await?
            }
            AlbumOrder::Random => {
                sqlx::query_scalar!(
                    r#"SELECT r.id AS "id!: i64" FROM release r WHERE r.hidden = 0 AND r.owned = 1
                       AND (?2 OR r.id = (SELECT f.release_id FROM album_front f WHERE f.release_group_id = r.release_group_id))
                       ORDER BY random() LIMIT ?1"#,
                    size,
                    every
                )
                .fetch_all(self.reader())
                .await?
            }
        };
        self.album_rows(&ids).await
    }

    /// The albums `user` loves that no file of is here: saved ones, and those whose files are gone.
    /// The latest heart first.
    pub async fn saved_albums(&self, user: UserId, offset: u32, size: u32) -> Result<Vec<AlbumRow>> {
        let (user, offset, size) = (user.raw(), i64::from(offset), i64::from(size));
        let ids = sqlx::query_scalar!(
            r#"SELECT f.release_id AS "id!: i64" FROM star s
               JOIN release_group g ON g.id = s.release_group_id AND g.hidden = 0
               JOIN album_front f ON f.release_group_id = g.id
               WHERE s.user_id = ? AND f.release_id IS NOT NULL
                 AND NOT EXISTS (SELECT 1 FROM release r WHERE r.release_group_id = g.id AND r.owned = 1)
               ORDER BY s.starred_at DESC, g.id DESC LIMIT ? OFFSET ?"#,
            user,
            size,
            offset
        )
        .fetch_all(self.reader())
        .await?;
        self.album_rows(&ids).await
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use super::*;
    use crate::testutil::{add_file, file, store};

    /// Two editions of one album are one album in the lists people browse (the owner's King Crimson
    /// box and the three songs of its other edition): the default one.
    #[tokio::test]
    async fn an_album_is_listed_once_whatever_its_editions() {
        let (store, _dir) = store().await;
        for (path, n) in [("Red/1.opus", 1), ("Blue/1.opus", 2), ("Green/1.opus", 3)] {
            let mut f = file(path, &format!("Song {n}"), n, Codec::Opus);
            f.tags.album = path.split('/').next().unwrap().to_owned();
            add_file(&store, &f).await;
        }
        let ids: Vec<i64> =
            sqlx::query_scalar("SELECT id FROM release ORDER BY id").fetch_all(store.reader()).await.unwrap();
        assert_eq!(ids.len(), 3);
        let mut tx = store.write().await.unwrap();
        let group = "(SELECT release_group_id FROM release WHERE id = ?1)";
        for sql in [
            format!("UPDATE release SET release_group_id = {group} WHERE id = ?2"),
            format!("UPDATE release_group SET default_release_id = ?2 WHERE id = {group}"),
        ] {
            sqlx::query(sqlx::AssertSqlSafe(sql)).bind(ids[0]).bind(ids[1]).execute(tx.conn()).await.unwrap();
        }
        tx.commit().await.unwrap();
        for order in
            [AlbumOrder::Newest, AlbumOrder::AlphabeticalByName, AlbumOrder::AlphabeticalByArtist, AlbumOrder::Random]
        {
            let of = async |e| -> Vec<i64> {
                let mut v: Vec<i64> = store.albums(order, e, 0, 10).await.unwrap().iter().map(|a| a.id.raw()).collect();
                v.sort_unstable();
                v
            };
            assert_eq!(of(Editions::Every).await, ids, "{order:?}");
            assert_eq!(of(Editions::Front).await, ids[1..], "{order:?}: the default edition stands for both");
        }
    }
}
