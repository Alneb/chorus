//! The series albums belong to [G-057] (docs/design/STORE.md, "Series"), as MusicBrainz tells them.
//!
//! `release_group_series` is derived: [`settle`] writes one album's rows from its claims whenever they change
//! (`claim.rs`). A series is known by its MusicBrainz id; its name is the one said last.

use chorus_domain::entity::ReleaseGroup;
use chorus_domain::id::Id;
use chorus_metadata::model::{EntityKind, FieldId, ReleaseGroupField};
use chorus_metadata::series::{SeriesPlace, number_key};
use sqlx::SqliteConnection;

use crate::claim::read_claims;
use crate::labels::IN_FRONT;
use crate::{AlbumRow, Result, Store};

/// A series and the albums of it that are here, by their numbers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeriesRow {
    pub name: String,
    /// Each with its number in the series.
    pub albums: Vec<(Option<String>, AlbumRow)>,
}

/// Write the series an album's claims name.
pub(crate) async fn settle(conn: &mut SqliteConnection, group: i64) -> Result<()> {
    let field = FieldId::ReleaseGroup(ReleaseGroupField::Series);
    let claims = read_claims(&mut *conn, EntityKind::ReleaseGroup, group, Some(field)).await?;
    sqlx::query("DELETE FROM release_group_series WHERE release_group_id = ?").bind(group).execute(&mut *conn).await?;
    for place in claims.iter().filter(|c| c.is_current()).filter_map(|c| SeriesPlace::parse(&c.value)) {
        sqlx::query(
            "INSERT INTO series (uuid, mbid, kind, name) VALUES (?, ?, 'release_series', ?)
             ON CONFLICT (mbid) DO UPDATE SET name = excluded.name WHERE name IS NOT excluded.name",
        )
        .bind(crate::library::public_id())
        .bind(&place.mbid)
        .bind(&place.name)
        .execute(&mut *conn)
        .await?;
        // Said twice (two numbers in one series): the first counts.
        sqlx::query(
            "INSERT INTO release_group_series (release_group_id, series_id, position)
             SELECT ?, id, ? FROM series WHERE mbid = ? ON CONFLICT DO NOTHING",
        )
        .bind(group)
        .bind(&place.number)
        .bind(&place.mbid)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

impl Store {
    /// The series an album belongs to, by name.
    pub async fn album_series(&self, album: Id<ReleaseGroup>) -> Result<Vec<SeriesPlace>> {
        let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
            "SELECT s.mbid, s.name, gs.position FROM release_group_series gs JOIN series s ON s.id = gs.series_id
             WHERE gs.release_group_id = ? AND s.mbid IS NOT NULL ORDER BY s.name COLLATE NOCASE, s.id",
        )
        .bind(album.raw())
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(|(mbid, name, number)| SeriesPlace { mbid, name, number }).collect())
    }

    /// The series of this MusicBrainz id. `None`: no album here was ever said to be in it.
    pub async fn series(&self, mbid: &str) -> Result<Option<SeriesRow>> {
        let known: Option<(i64, String)> = sqlx::query_as("SELECT id, name FROM series WHERE mbid = ?")
            .bind(mbid)
            .fetch_optional(self.reader())
            .await?;
        let Some((id, name)) = known else { return Ok(None) };
        let sql = format!(
            "SELECT r.id, gs.position FROM release_group_series gs JOIN release_group g ON g.id = gs.release_group_id
               {IN_FRONT}
             WHERE gs.series_id = ?
             ORDER BY y.year IS NULL, y.year, ifnull(ra.sorts_as, ra.text) COLLATE NOCASE, r.id"
        );
        let mut places: Vec<(i64, Option<String>)> =
            sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(id).fetch_all(self.reader()).await?;
        // Stable: those of one number, and those without any, stay by year.
        places.sort_by_cached_key(|(_, number)| number_key(number.as_deref()));
        let ids: Vec<i64> = places.iter().map(|(r, _)| *r).collect();
        let mut rows = self.album_rows(&ids).await?;
        let albums = places.into_iter().filter_map(|(r, number)| {
            let at = rows.iter().position(|a| a.id.raw() == r)?;
            Some((number, rows.swap_remove(at)))
        });
        Ok(Some(SeriesRow { name, albums: albums.collect() }))
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_metadata::model::{RecordKind, RecordRef, Share, Source};

    use super::*;
    use crate::claim::{NewClaim, Origin};
    use crate::testutil::{add_file, file, store};

    const BOOTLEGS: &str = "b1a9c0e9-d987-4042-ae91-78d6a3267d69";
    const LIVE: &str = "0a1b2c3d-d987-4042-ae91-78d6a3267d69";

    async fn album(store: &Store, name: &str, year: i32) -> Id<ReleaseGroup> {
        let mut song = file(&format!("Sync/{name}/1.opus"), &format!("Song of {name}"), 1, Codec::Opus);
        song.tags.album = name.to_owned();
        song.tags.edition.date = chorus_domain::release::PartialDate::year_only(year);
        add_file(store, &song).await;
        let group: i64 = sqlx::query_scalar(
            "SELECT r.release_group_id FROM release r JOIN release_alias a ON a.release_id = r.id WHERE a.text = ?",
        )
        .bind(name)
        .fetch_one(store.reader())
        .await
        .unwrap();
        Id::from_raw(group)
    }

    /// The album's record says these series, in place of what it said before.
    async fn says(store: &Store, group: Id<ReleaseGroup>, series: &[(&str, &str, Option<&str>)]) {
        let mut tx = store.write().await.unwrap();
        let record = RecordRef::new(Source::MusicBrainz, RecordKind::ReleaseGroup, group.raw().to_string()).unwrap();
        let row = tx.put_payload(&record, "{}").await.unwrap();
        let claim = |(mbid, name, number): &(&str, &str, Option<&str>)| NewClaim {
            field: FieldId::ReleaseGroup(ReleaseGroupField::Series),
            entity: group.raw(),
            value: SeriesPlace::new(mbid, name, *number).unwrap().to_string(),
            source: Source::MusicBrainz,
            share: Share::FULL,
        };
        tx.put_claims(Origin::Record(row), &series.iter().map(claim).collect::<Vec<_>>()).await.unwrap();
        tx.commit().await.unwrap();
    }

    async fn of(store: &Store, mbid: &str) -> Vec<(Option<String>, String)> {
        let row = store.series(mbid).await.unwrap().unwrap();
        row.albums.into_iter().map(|(n, a)| (n, a.name)).collect()
    }

    #[tokio::test]
    async fn a_series_lists_its_albums_by_their_numbers() {
        let (store, _dir) = store().await;
        for (name, year, number) in
            [("Tenth", 2001, Some("10")), ("Extra", 1999, None), ("Second", 2003, Some("2")), ("Early", 1990, None)]
        {
            let group = album(&store, name, year).await;
            says(&store, group, &[(BOOTLEGS, "The Bootleg Series", number)]).await;
        }
        let named = |n: Option<&str>, name: &str| (n.map(str::to_owned), name.to_owned());
        assert_eq!(
            of(&store, BOOTLEGS).await,
            [named(Some("2"), "Second"), named(Some("10"), "Tenth"), named(None, "Early"), named(None, "Extra")]
        );
        assert!(store.series(LIVE).await.unwrap().is_none());
    }

    /// The source corrected itself, and gave a series another name.
    #[tokio::test]
    async fn an_album_follows_what_is_said_of_its_series() {
        let (store, _dir) = store().await;
        let group = album(&store, "One", 1999).await;
        says(&store, group, &[(BOOTLEGS, "Bootlegs", Some("1")), (LIVE, "Live", None)]).await;
        let places = store.album_series(group).await.unwrap();
        assert_eq!(places.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Bootlegs", "Live"]);
        says(&store, group, &[(BOOTLEGS, "The Bootleg Series", Some("3"))]).await;
        let places = store.album_series(group).await.unwrap();
        assert_eq!(places, [SeriesPlace::new(BOOTLEGS, "The Bootleg Series", Some("3")).unwrap()]);
        assert_eq!(of(&store, LIVE).await.len(), 0);
        says(&store, group, &[]).await;
        assert_eq!(store.album_series(group).await.unwrap().len(), 0);
    }
}
