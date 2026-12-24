//! The library's albums in a chosen order, page by page.

use chorus_domain::entity::Artist;
use chorus_domain::id::{Id, UserId};

use crate::browse::u32_of;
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

/// A year and how many albums here are from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct YearRow {
    pub year: i32,
    pub albums: u32,
}

impl Store {
    /// The artist's albums here, oldest first; of an artist with none here, those somebody streamed. An album
    /// is theirs when one of its editions is, also if the one in front names others.
    pub async fn albums_by_artist(&self, id: Id<Artist>, editions: Editions) -> Result<Vec<AlbumRow>> {
        let (raw, every) = (id.raw(), editions == Editions::Every);
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT r.id FROM release r
               JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
               JOIN release_year y ON y.release_id = r.id
               WHERE r.hidden = 0 AND (r.owned = 1 OR EXISTS (SELECT 1 FROM artist a WHERE a.id = ?1 AND a.owned = 0))
                 AND r.release_group_id IN (SELECT o.release_group_id FROM artist_credit_part c JOIN release o ON o.credit_id = c.credit_id
                                            WHERE c.artist_id = ?1 AND o.hidden = 0
                                              AND (o.owned = 1 OR EXISTS (SELECT 1 FROM artist a WHERE a.id = ?1 AND a.owned = 0)))
                 AND ((?2 AND r.credit_id IN (SELECT c.credit_id FROM artist_credit_part c WHERE c.artist_id = ?1))
                      OR (NOT ?2 AND r.id = (SELECT f.release_id FROM album_front f WHERE f.release_group_id = r.release_group_id)))
               ORDER BY y.year, ifnull(ra.sorts_as, ra.text) COLLATE NOCASE, r.id",
        )
        .bind(raw)
        .bind(every)
        .fetch_all(self.reader())
        .await?;
        self.album_rows(&ids).await
    }

    /// The years the albums here are from, the latest first.
    pub async fn album_years(&self) -> Result<Vec<YearRow>> {
        let rows = sqlx::query!(
            r#"SELECT y.year AS "year!: i32", COUNT(*) AS "albums!: i64"
               FROM album_front f JOIN release r ON r.id = f.release_id AND r.hidden = 0 AND r.owned = 1
               JOIN release_year y ON y.release_id = r.id
               WHERE y.year IS NOT NULL GROUP BY y.year ORDER BY y.year DESC"#
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(|r| YearRow { year: r.year, albums: u32_of(r.albums) }).collect())
    }

    /// One page of the albums from `from` to `to`, both included. `from` after `to` turns the order
    /// round, latest first (as Subsonic's `byYear` asks).
    pub async fn albums_of_years(
        &self,
        (from, to): (i32, i32),
        editions: Editions,
        offset: u32,
        size: u32,
    ) -> Result<Vec<AlbumRow>> {
        let (offset, size, every) = (i64::from(offset), i64::from(size), editions == Editions::Every);
        let (low, high, way) = (from.min(to), from.max(to), if from > to { -1 } else { 1 });
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT r.id FROM release r
               JOIN release_year y ON y.release_id = r.id
               JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
               WHERE r.hidden = 0 AND r.owned = 1 AND y.year BETWEEN ?1 AND ?2
                 AND (?3 OR r.id = (SELECT f.release_id FROM album_front f WHERE f.release_group_id = r.release_group_id))
               ORDER BY y.year * ?4, ifnull(ra.sorts_as, ra.text) COLLATE NOCASE, r.id LIMIT ?5 OFFSET ?6",
        )
        .bind(low)
        .bind(high)
        .bind(every)
        .bind(way)
        .bind(size)
        .bind(offset)
        .fetch_all(self.reader())
        .await?;
        self.album_rows(&ids).await
    }

    /// One page of albums in the given order.
    ///
    /// Ids first, then [`Self::album_rows`] for just that page. Each order is its own static
    /// query so SQLite can walk an index (`release_by_created` and friends in the schema) instead of sorting every release with
    /// its computed columns (docs/design/PERF.md).
    pub async fn albums(&self, order: AlbumOrder, editions: Editions, offset: u32, size: u32) -> Result<Vec<AlbumRow>> {
        let (offset, size, every) = (i64::from(offset), i64::from(size), editions == Editions::Every);
        let ids: Vec<i64> = match order {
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
                sqlx::query_scalar(
                    "SELECT ra.release_id FROM release_alias ra JOIN release r ON r.id = ra.release_id
                       WHERE ra.is_primary = 1 AND r.hidden = 0 AND r.owned = 1
                         AND (?3 OR r.id = (SELECT f.release_id FROM album_front f WHERE f.release_group_id = r.release_group_id))
                       ORDER BY ifnull(ra.sorts_as, ra.text) COLLATE NOCASE, ra.release_id LIMIT ?1 OFFSET ?2",
                )
                .bind(size)
                .bind(offset)
                .bind(every)
                .fetch_all(self.reader())
                .await?
            }
            AlbumOrder::AlphabeticalByArtist => {
                // By the first credited artist, walking a partial index (`artist_credit_part_first_by_name`). Every
                // release has a first credit (the store refuses uncredited files), so none is
                // missing from this order.
                sqlx::query_scalar(
                    "SELECT r.id FROM artist_credit_part c JOIN release r ON r.credit_id = c.credit_id
                       WHERE c.position = 0 AND r.hidden = 0 AND r.owned = 1
                         AND (?3 OR r.id = (SELECT f.release_id FROM album_front f WHERE f.release_group_id = r.release_group_id))
                       ORDER BY ifnull(c.sorts_as, c.credited_as) COLLATE NOCASE, c.credit_id, r.id LIMIT ?1 OFFSET ?2",
                )
                .bind(size)
                .bind(offset)
                .bind(every)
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
               JOIN release_group g ON g.id = s.release_group_id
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
    use crate::testutil::{add_file, artist, file, store};

    #[tokio::test]
    async fn albums_are_found_by_their_years() {
        let (store, _dir) = store().await;
        for (n, (album, year)) in [("Red", 1974), ("Blue", 1971), ("Green", 1988)].into_iter().enumerate() {
            let mut f = file(&format!("{album}/1.opus"), album, u32::try_from(n).unwrap() + 1, Codec::Opus);
            f.tags.album = album.to_owned();
            f.tags.edition.date = chorus_domain::release::PartialDate::year_only(year);
            add_file(&store, &f).await;
        }
        let years: Vec<_> = store.album_years().await.unwrap().iter().map(|y| (y.year, y.albums)).collect();
        assert_eq!(years, [(1988, 1), (1974, 1), (1971, 1)]);
        let seventies = store.albums_of_years((1979, 1970), Editions::Front, 0, 10).await.unwrap();
        assert_eq!(seventies.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Red", "Blue"]);
    }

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

    /// Two albums joined into one, by different artists: it stays an album of both.
    #[tokio::test]
    async fn an_album_with_an_edition_of_the_artist_is_theirs() {
        use crate::merge::{Actor, Decision, MergeKind};
        let (store, _dir) = store().await;
        for name in ["Ana", "Berta"] {
            let mut song = file(&format!("Sync/{name}/1.opus"), "One", 1, Codec::Opus);
            song.tags.album = format!("By {name}");
            (song.tags.artists, song.tags.album_artists) = (vec![artist(name)], vec![artist(name)]);
            add_file(&store, &song).await;
        }
        let groups: Vec<i64> =
            sqlx::query_scalar("SELECT id FROM release_group ORDER BY id").fetch_all(store.reader()).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let why = Decision::by_hand(&Actor::Scan);
        tx.merge(MergeKind::ReleaseGroup, groups[1], groups[0], &why).await.unwrap();
        tx.commit().await.unwrap();
        for who in store.artists().await.unwrap() {
            let shown = store.albums_by_artist(who.id, Editions::Front).await.unwrap();
            assert_eq!((shown.len(), who.album_count), (1, 1), "{}", who.name);
            let own = store.albums_by_artist(who.id, Editions::Every).await.unwrap();
            assert_eq!(own.iter().map(|a| a.name.clone()).collect::<Vec<_>>(), [format!("By {}", who.name)]);
        }
    }

    /// An album whose edition says no date stands where the year it shows puts it, not before all others.
    #[tokio::test]
    async fn an_album_without_a_date_stands_by_the_year_it_shows() {
        let (store, _dir) = store().await;
        for name in ["Early", "Late", "Undated"] {
            let mut song = file(&format!("Sync/{name}/1.opus"), name, 1, Codec::Opus);
            song.tags.album = name.into();
            add_file(&store, &song).await;
        }
        for (name, year, first) in
            [("Early", Some(1990), None), ("Late", Some(2020), None), ("Undated", None, Some("2007"))]
        {
            sqlx::query(
                "UPDATE release SET date_year = ?2, date_month = NULL, date_day = NULL
                 WHERE id = (SELECT release_id FROM release_alias WHERE text = ?1)",
            )
            .bind(name)
            .bind(year)
            .execute(&store.writer)
            .await
            .unwrap();
            sqlx::query(
                "UPDATE release_group SET first_date = ?2
                 WHERE id = (SELECT r.release_group_id FROM release r JOIN release_alias a ON a.release_id = r.id WHERE a.text = ?1)",
            )
            .bind(name)
            .bind(first)
            .execute(&store.writer)
            .await
            .unwrap();
        }
        let who = store.artists().await.unwrap()[0].id;
        let shown = store.albums_by_artist(who, Editions::Front).await.unwrap();
        let shown: Vec<_> = shown.iter().map(|a| (a.name.as_str(), a.year)).collect();
        assert_eq!(shown, [("Early", Some(1990)), ("Undated", Some(2007)), ("Late", Some(2020))]);
    }
}
