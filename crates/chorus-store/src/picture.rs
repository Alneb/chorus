//! Pictures fetched from outside (`image`, `release_image`, `release_group_image`, `artist_image`;
//! docs/design/COVER-ART.md §Fetched pictures): which one stands for an artist, album or edition.
//! What still lacks one is `picture_wanted`. The bytes are files of the server's art cache, named by
//! their hash; embedded and folder covers are found without these tables.

use std::collections::{BTreeSet, HashMap};

use chorus_domain::change::{Change, Op};
use chorus_domain::entity::{Artist, Release, ReleaseGroup};
use chorus_domain::id::{Id, Uid};
use chorus_domain::path::FileLoc;
use chorus_domain::source::Source;
use chorus_metadata::model::{EntityKind, LinkMethod};
use sqlx::Row;

use crate::browse::{id_list, uid_of};
use crate::{Result, Store, StoreError, WriteTx};

/// SQL built here from the constants of [`PictureOf::table`] (never from data).
fn audited(sql: String) -> sqlx::AssertSqlSafe<String> {
    sqlx::AssertSqlSafe(sql)
}

/// What a picture is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PictureOf {
    Artist(Id<Artist>),
    ReleaseGroup(Id<ReleaseGroup>),
    Release(Id<Release>),
}

impl PictureOf {
    const fn table(self) -> (&'static str, &'static str, i64) {
        match self {
            Self::Artist(id) => ("artist_image", "artist_id", id.raw()),
            Self::ReleaseGroup(id) => ("release_group_image", "release_group_id", id.raw()),
            Self::Release(id) => ("release_image", "release_id", id.raw()),
        }
    }

    fn of(entity: EntityKind, id: i64) -> Option<Self> {
        match entity {
            EntityKind::Artist => Some(Self::Artist(Id::from_raw(id))),
            EntityKind::ReleaseGroup => Some(Self::ReleaseGroup(Id::from_raw(id))),
            EntityKind::Release => Some(Self::Release(Id::from_raw(id))),
            EntityKind::Recording | EntityKind::Track => None,
        }
    }
}

/// A picture to keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPicture {
    pub hash: [u8; 32],
    pub mime: &'static str,
    /// Pixels, when the format could be read.
    pub size: Option<(u32, u32)>,
    pub page: Option<String>,
    pub credit: Option<String>,
    pub licence: Option<String>,
}

/// A kept picture: where its bytes are (the hash, in hex) and what to show with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptPicture {
    pub hash: String,
    pub source: Source,
    pub page: Option<String>,
    pub credit: Option<String>,
    pub licence: Option<String>,
}

impl WriteTx {
    /// `source`'s picture of `of`, in place of the one it gave before.
    pub async fn put_picture(&mut self, of: PictureOf, source: Source, p: &NewPicture) -> Result<()> {
        let (table, column, id) = of.table();
        let (hash, size) = (&p.hash[..], p.size.map(|(w, h)| (i64::from(w), i64::from(h))));
        let (width, height) = size.unzip();
        sqlx::query!(
            "INSERT INTO image (hash, mime, width, height, page, credit, licence) VALUES (?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (hash) DO UPDATE SET page = excluded.page, credit = excluded.credit, licence = excluded.licence",
            hash,
            p.mime,
            width,
            height,
            p.page,
            p.credit,
            p.licence
        )
        .execute(self.conn())
        .await?;
        sqlx::query(audited(format!("DELETE FROM {table} WHERE {column} = ? AND source = ?")))
            .bind(id)
            .bind(source.as_str())
            .execute(self.conn())
            .await?;
        let (kind, front) = if table == "release_image" { (", kind", ", 'front'") } else { ("", "") };
        // The same bytes from another source already: that row stands, unless this source is one of the
        // library's own and ranks before it. Not OR IGNORE: that also swallows a CHECK failure (a source
        // the table doesn't list), storing nothing silently.
        let over = match OWN.iter().position(|own| *own == source) {
            Some(rank) => {
                let before: Vec<String> = OWN[..rank].iter().map(|s| format!("'{}'", s.as_str())).collect();
                format!("UPDATE SET source = excluded.source WHERE source NOT IN ({})", before.join(", "))
            }
            None => "NOTHING".to_owned(),
        };
        let sql = format!(
            "INSERT INTO {table} ({column}, image_hash, source{kind}) VALUES (?, ?, ?{front})
             ON CONFLICT ({column}, image_hash) DO {over}"
        );
        sqlx::query(audited(sql)).bind(id).bind(hash).bind(source.as_str()).execute(self.conn()).await?;
        self.record_pictured(of).await
    }

    /// Forget `source`'s picture of `of`; the next one in order stands for it again. `false`: there was none.
    pub async fn drop_picture(&mut self, of: PictureOf, source: Source) -> Result<bool> {
        let (table, column, id) = of.table();
        let gone = sqlx::query(audited(format!("DELETE FROM {table} WHERE {column} = ? AND source = ?")))
            .bind(id)
            .bind(source.as_str())
            .execute(self.conn())
            .await?
            .rows_affected()
            > 0;
        if gone {
            self.record_pictured(of).await?;
        }
        Ok(gone)
    }

    /// Clients learn of a new picture through the entity's change.
    async fn record_pictured(&mut self, of: PictureOf) -> Result<()> {
        match of {
            PictureOf::Artist(id) => self.record(Change::Artist { id, op: Op::Upsert }),
            PictureOf::Release(id) => self.record(Change::Release { id, op: Op::Upsert }),
            PictureOf::ReleaseGroup(group) => {
                let group = group.raw();
                let editions =
                    sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM release WHERE release_group_id = ?"#, group)
                        .fetch_all(self.conn())
                        .await?;
                for id in editions {
                    self.record(Change::Release { id: Id::from_raw(id), op: Op::Upsert });
                }
            }
        }
        Ok(())
    }

    /// Forget pictures whose files are gone (hashes in hex): they are fetched again.
    pub async fn forget_pictures(&mut self, hashes: &[String]) -> Result<()> {
        let list = serde_json::to_string(hashes).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        for table in ["release_image", "release_group_image", "artist_image"] {
            let sql = format!("DELETE FROM {table} WHERE lower(hex(image_hash)) IN (SELECT value FROM json_each(?))");
            sqlx::query(audited(sql)).bind(&list).execute(self.conn()).await?;
        }
        sqlx::query!("DELETE FROM image WHERE lower(hex(hash)) IN (SELECT value FROM json_each(?))", list)
            .execute(self.conn())
            .await?;
        Ok(())
    }

    /// Forget every picture of an edition whose address has `part` in it (a provider's placeholder). Returns
    /// how many editions had one.
    pub async fn drop_pictures_at(&mut self, part: &str) -> Result<u64> {
        let of: Vec<(i64, String)> = sqlx::query_as(
            "SELECT i.release_id, lower(hex(i.image_hash)) FROM release_image i JOIN image p ON p.hash = i.image_hash
             WHERE instr(p.page, ?) > 0",
        )
        .bind(part)
        .fetch_all(self.conn())
        .await?;
        if of.is_empty() {
            return Ok(0);
        }
        let hashes: BTreeSet<String> = of.iter().map(|(_, hash)| hash.clone()).collect();
        self.forget_pictures(&hashes.into_iter().collect::<Vec<_>>()).await?;
        for (id, _) in &of {
            self.record_pictured(PictureOf::Release(Id::from_raw(*id))).await?;
        }
        Ok(of.len() as u64)
    }

    /// A link to `source` was lifted: what rested on it goes too. Without its MusicBrainz match an
    /// entity loses the records that match named ([`LinkMethod::Record`]) and their claims; without
    /// that or its Wikidata item it loses its fetched pictures (they may show another artist). If
    /// the unlink is undone, the next pass links and fetches again.
    pub(crate) async fn drop_derived(&mut self, entity: EntityKind, id: i64, source: Source) -> Result<()> {
        match source {
            Source::MusicBrainz => {
                self.drop_named_records(entity, id).await?;
                self.drop_fetched_pictures(entity, id).await
            }
            Source::Wikidata => self.drop_fetched_pictures(entity, id).await,
            _ => Ok(()),
        }
    }

    async fn drop_named_records(&mut self, entity: EntityKind, id: i64) -> Result<()> {
        let (column, method, now) = (crate::claim::target(entity), LinkMethod::Record.as_str(), self.now().0);
        let sources: Vec<String> = sqlx::query_scalar(audited(format!(
            "DELETE FROM source_link WHERE {column} = ? AND method = ? AND state = 'linked' RETURNING source"
        )))
        .bind(id)
        .bind(method)
        .fetch_all(self.conn())
        .await?;
        for source in sources {
            let sql = format!(
                "UPDATE claim SET superseded_at = ? WHERE {column} = ? AND source = ? AND superseded_at IS NULL"
            );
            sqlx::query(audited(sql)).bind(now).bind(id).bind(source).execute(self.conn()).await?;
        }
        Ok(())
    }

    async fn drop_fetched_pictures(&mut self, entity: EntityKind, id: i64) -> Result<()> {
        if let Some(of) = PictureOf::of(entity, id) {
            let (table, column, id) = of.table();
            let sql = format!("DELETE FROM {table} WHERE {column} = ? AND source NOT IN (?, ?)");
            let [person, beside] = OWN.map(Source::as_str);
            sqlx::query(audited(sql)).bind(id).bind(person).bind(beside).execute(self.conn()).await?;
        }
        Ok(())
    }
}

/// The library's own pictures: a person's choice, then a file beside the music. Never fetched, so
/// losing a link doesn't drop them.
const OWN: [Source; 2] = [Source::User, Source::Sidecar];

/// The fetched ones, the best first; any other source comes after them.
const FETCHED: [Source; 3] = [Source::CoverArtArchive, Source::Fanart, Source::Wikidata];

/// The order pictures are shown in, as SQL over `x.source`.
fn order() -> String {
    let ranked = OWN.iter().chain(&FETCHED).enumerate();
    let cases: Vec<String> = ranked.map(|(rank, s)| format!("WHEN '{}' THEN {rank}", s.as_str())).collect();
    format!("CASE x.source {} ELSE {} END", cases.join(" "), OWN.len() + FETCHED.len())
}

impl Store {
    /// The kept pictures of one thing, the one to show first.
    pub async fn pictures(&self, of: PictureOf) -> Result<Vec<KeptPicture>> {
        let (table, column, id) = of.table();
        let sql = format!(
            "SELECT lower(hex(i.hash)), x.source, i.page, i.credit, i.licence
             FROM {table} x JOIN image i ON i.hash = x.image_hash WHERE x.{column} = ? ORDER BY {}, i.hash",
            order()
        );
        sqlx::query(audited(sql))
            .bind(id)
            .fetch_all(self.reader())
            .await?
            .into_iter()
            .map(|r| {
                let source: String = r.try_get(1)?;
                Ok(KeptPicture {
                    hash: r.try_get(0)?,
                    source: Source::parse(&source).ok_or(StoreError::Corrupt {
                        table: "image",
                        column: "source",
                        value: source,
                    })?,
                    page: r.try_get(2)?,
                    credit: r.try_get(3)?,
                    licence: r.try_get(4)?,
                })
            })
            .collect()
    }

    /// Where a picture of each artist may lie (`artist.jpg` in their folder): the artist of an owned album,
    /// and one file of it. An album credited to several artists is nobody's folder.
    pub async fn artist_folder_files(&self) -> Result<Vec<(Id<Artist>, FileLoc)>> {
        let rows = sqlx::query!(
            r#"SELECT min(p.artist_id) AS "artist!: i64", d.path AS "dir!: String",
                      (SELECT f.path FROM track t JOIN copy c ON c.track_id = t.id JOIN file f ON f.id = c.file_id
                       WHERE t.release_id = r.id AND c.kind = 'local' AND c.status = 'present' AND f.dir_id = d.id
                       ORDER BY f.id LIMIT 1) AS "path?: String"
               FROM release r JOIN artist_credit_part p ON p.credit_id = r.credit_id CROSS JOIN library_dir d
               WHERE r.owned = 1 AND r.hidden = 0
               GROUP BY r.id, d.id HAVING count(DISTINCT p.artist_id) = 1"#
        )
        .fetch_all(self.reader())
        .await?;
        let placed =
            rows.into_iter().filter_map(|r| Some((Id::from_raw(r.artist), FileLoc::read(&r.dir, &r.path?).ok()?)));
        Ok(placed.collect())
    }

    /// The artists with a picture from their folder.
    pub async fn artists_pictured_beside(&self) -> Result<Vec<Id<Artist>>> {
        let rows =
            sqlx::query_scalar!(r#"SELECT artist_id AS "artist!: i64" FROM artist_image WHERE source = 'sidecar'"#)
                .fetch_all(self.reader())
                .await?;
        Ok(rows.into_iter().map(Id::from_raw).collect())
    }

    /// The picture a person chose for the album `release` is an edition of (its hash, in hex): every edition
    /// shows it before any other [G-335].
    pub async fn chosen_cover(&self, release: Id<Release>) -> Result<Option<String>> {
        Ok(sqlx::query_scalar(
            "SELECT lower(hex(i.image_hash)) FROM release r
             JOIN release_group_image i ON i.release_group_id = r.release_group_id AND i.source = 'user'
             WHERE r.id = ? ORDER BY i.image_hash LIMIT 1",
        )
        .bind(release.raw())
        .fetch_optional(self.reader())
        .await?)
    }

    /// An edition's kept pictures: its own, then its album's (release-group art stands for
    /// editions without their own).
    pub async fn release_pictures(&self, release: Id<Release>) -> Result<Vec<KeptPicture>> {
        let mut out = self.pictures(PictureOf::Release(release)).await?;
        if let Some(group) = self.album_of(release).await? {
            out.extend(self.pictures(PictureOf::ReleaseGroup(group)).await?);
        }
        Ok(out)
    }

    /// The album an edition belongs to.
    pub async fn album_of(&self, release: Id<Release>) -> Result<Option<Id<ReleaseGroup>>> {
        let raw = release.raw();
        let group = sqlx::query_scalar!(r#"SELECT release_group_id AS "g!: i64" FROM release WHERE id = ?"#, raw)
            .fetch_optional(self.reader())
            .await?;
        Ok(group.map(Id::from_raw))
    }

    /// The other editions of `release`'s album whose covers may stand for it, the one in front first. One a
    /// person hid is none of them.
    pub async fn editions_beside(&self, release: Id<Release>) -> Result<Vec<Id<Release>>> {
        let raw = release.raw();
        let ids = sqlx::query_scalar!(
            r#"SELECT e.id AS "id!: i64" FROM release r
               JOIN release e ON e.release_group_id = r.release_group_id AND e.id <> r.id AND e.hidden = 0
               JOIN release_group g ON g.id = r.release_group_id
               WHERE r.id = ? ORDER BY (e.id IS g.default_release_id) DESC, e.owned DESC, e.id LIMIT 12"#,
            raw
        )
        .fetch_all(self.reader())
        .await?;
        Ok(ids.into_iter().map(Id::from_raw).collect())
    }

    /// Every kept picture's hash, in hex.
    pub async fn picture_hashes(&self) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar!(r#"SELECT lower(hex(hash)) AS "h!: String" FROM image"#)
            .fetch_all(self.reader())
            .await?)
    }
}

impl Store {
    /// The edition whose cover stands for each of these artists: one of theirs with files first, then one with
    /// a kept picture, then the newest.
    pub(crate) async fn covers_of_artists(&self, ids: &[i64]) -> Result<HashMap<i64, Uid<Release>>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT artist, uuid FROM (
                 SELECT c.artist_id AS artist, r.uuid, row_number() OVER (PARTITION BY c.artist_id ORDER BY r.owned DESC,
                     (EXISTS (SELECT 1 FROM release_image i WHERE i.release_id = r.id)
                      OR EXISTS (SELECT 1 FROM release_group_image i WHERE i.release_group_id = r.release_group_id)) DESC,
                     r.date_year DESC, r.id) AS n
                 FROM artist_credit_part c JOIN release r ON r.credit_id = c.credit_id AND r.hidden = 0
                 WHERE c.artist_id IN (SELECT value FROM json_each(?)))
             WHERE n = 1",
        )
        .bind(id_list(ids)?)
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(|(artist, uuid)| Ok((artist, uid_of("release", uuid)?))).collect()
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use super::*;
    use crate::testutil::{add_file, file, store};

    fn picture(n: u8) -> NewPicture {
        NewPicture {
            hash: [n; 32],
            mime: "image/jpeg",
            size: Some((1200, 1200)),
            page: Some(format!("https://example.org/{n}")),
            credit: None,
            licence: None,
        }
    }

    /// One artist, one album with one edition.
    async fn library(store: &Store) -> (Id<Artist>, Id<ReleaseGroup>, Id<Release>) {
        add_file(store, &file("Sync/Burial/Untrue/01.opus", "Archangel", 1, Codec::Opus)).await;
        let id = async |t: &str| -> i64 {
            sqlx::query_scalar(audited(format!("SELECT id FROM {t} ORDER BY id LIMIT 1")))
                .fetch_one(store.reader())
                .await
                .unwrap()
        };
        (Id::from_raw(id("artist").await), Id::from_raw(id("release_group").await), Id::from_raw(id("release").await))
    }

    #[tokio::test]
    async fn an_editions_picture_wins_over_its_albums_and_sources_replace_their_own() {
        let (store, _dir) = store().await;
        let (artist, group, release) = library(&store).await;
        let mut tx = store.write().await.unwrap();
        tx.put_picture(PictureOf::ReleaseGroup(group), Source::CoverArtArchive, &picture(1)).await.unwrap();
        tx.put_picture(PictureOf::Release(release), Source::CoverArtArchive, &picture(2)).await.unwrap();
        tx.put_picture(PictureOf::Artist(artist), Source::Wikidata, &picture(3)).await.unwrap();
        tx.put_picture(PictureOf::Artist(artist), Source::Fanart, &picture(4)).await.unwrap();
        tx.put_picture(PictureOf::Artist(artist), Source::Fanart, &picture(5)).await.unwrap();
        tx.commit().await.unwrap();
        let first = |v: Vec<KeptPicture>| v.into_iter().map(|p| p.hash[..2].to_owned()).collect::<Vec<_>>();
        assert_eq!(first(store.release_pictures(release).await.unwrap()), ["02", "01"]);
        assert_eq!(first(store.pictures(PictureOf::Artist(artist)).await.unwrap()), ["05", "03"]);
        assert_eq!(store.releases_to_picture().await.unwrap().len(), 0);

        let mut tx = store.write().await.unwrap();
        tx.forget_pictures(&["05".repeat(32)]).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(first(store.pictures(PictureOf::Artist(artist)).await.unwrap()), ["03"]);

        // A provider's placeholder goes from the edition, any other picture stays.
        let mut tx = store.write().await.unwrap();
        assert_eq!(tx.drop_pictures_at("example.org/9").await.unwrap(), 0);
        assert_eq!(tx.drop_pictures_at("example.org/2").await.unwrap(), 1);
        tx.commit().await.unwrap();
        assert_eq!(first(store.release_pictures(release).await.unwrap()), ["01"]);
    }

    /// Review of 2026-12-15, N2: the SQL still named `'folder'`, which nothing can store since
    /// migration 0009, so a picture beside the music ranked last and went with a lifted link.
    #[tokio::test]
    async fn a_picture_beside_the_music_comes_before_fetched_ones_and_outlives_a_link() {
        let (store, _dir) = store().await;
        let (artist, ..) = library(&store).await;
        let of = PictureOf::Artist(artist);
        let mut tx = store.write().await.unwrap();
        tx.put_picture(of, Source::Fanart, &picture(1)).await.unwrap();
        tx.put_picture(of, Source::Sidecar, &picture(2)).await.unwrap();
        tx.put_picture(of, Source::User, &picture(3)).await.unwrap();
        tx.commit().await.unwrap();
        let sources =
            async || -> Vec<Source> { store.pictures(of).await.unwrap().into_iter().map(|p| p.source).collect() };
        assert_eq!(sources().await, [Source::User, Source::Sidecar, Source::Fanart]);
        let mut tx = store.write().await.unwrap();
        tx.drop_derived(EntityKind::Artist, artist.raw(), Source::Wikidata).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(sources().await, [Source::User, Source::Sidecar]);
    }

    /// The portrait somebody puts beside the music is often the one a service has: it is theirs then,
    /// in place of the one that was there before.
    #[tokio::test]
    async fn an_own_picture_that_was_fetched_too_is_the_librarys_own() {
        let (store, _dir) = store().await;
        let (artist, ..) = library(&store).await;
        let of = PictureOf::Artist(artist);
        let mut tx = store.write().await.unwrap();
        tx.put_picture(of, Source::Sidecar, &picture(1)).await.unwrap();
        tx.put_picture(of, Source::Fanart, &picture(2)).await.unwrap();
        tx.put_picture(of, Source::Wikidata, &picture(3)).await.unwrap();
        tx.put_picture(of, Source::Sidecar, &picture(3)).await.unwrap();
        tx.commit().await.unwrap();
        let kept = async || -> Vec<(String, Source)> {
            let all = store.pictures(of).await.unwrap();
            all.into_iter().map(|p| (p.hash[..2].to_owned(), p.source)).collect()
        };
        assert_eq!(kept().await, [("03".to_owned(), Source::Sidecar), ("02".to_owned(), Source::Fanart)]);
        // The address says which one is shown, or a browser goes on with the one it has.
        let mark = async || store.artist(artist).await.unwrap().unwrap().image_mark;
        let before = mark().await;
        let mut tx = store.write().await.unwrap();
        tx.put_picture(of, Source::User, &picture(2)).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(kept().await, [("02".to_owned(), Source::User), ("03".to_owned(), Source::Sidecar)]);
        assert_ne!(mark().await, before);
        let row = store.artist_rows(&[artist.raw()]).await.unwrap().remove(0);
        assert_eq!((row.has_image, row.image_mark), (true, mark().await));
        let mut tx = store.write().await.unwrap();
        tx.put_picture(of, Source::Sidecar, &picture(3)).await.unwrap();
        tx.drop_picture(of, Source::User).await.unwrap();
        tx.commit().await.unwrap();
        // A service that has a person's own picture doesn't take it.
        let mut tx = store.write().await.unwrap();
        tx.put_picture(of, Source::Wikidata, &picture(3)).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(kept().await[0], ("03".to_owned(), Source::Sidecar));
    }

    /// Every name `Source` can have is one the picture tables' CHECK accepts (0009_picture_sources):
    /// a source outside the list was silently dropped before (`INSERT OR IGNORE` ignores CHECK).
    #[tokio::test]
    async fn every_source_a_picture_can_have_is_kept() {
        let (store, _dir) = store().await;
        let (artist, group, release) = library(&store).await;
        let mut tx = store.write().await.unwrap();
        for (i, source) in Source::ALL.iter().copied().enumerate() {
            let n = u8::try_from(i + 1).unwrap();
            tx.put_picture(PictureOf::Release(release), source, &picture(n)).await.unwrap();
            tx.put_picture(PictureOf::ReleaseGroup(group), source, &picture(n)).await.unwrap();
            tx.put_picture(PictureOf::Artist(artist), source, &picture(n)).await.unwrap();
        }
        tx.commit().await.unwrap();
        assert_eq!(store.pictures(PictureOf::Release(release)).await.unwrap().len(), Source::ALL.len());
        assert_eq!(store.pictures(PictureOf::ReleaseGroup(group)).await.unwrap().len(), Source::ALL.len());
        assert_eq!(store.pictures(PictureOf::Artist(artist)).await.unwrap().len(), Source::ALL.len());
        assert_eq!(store.release_pictures(release).await.unwrap().len(), 2 * Source::ALL.len());
        assert_eq!(store.releases_to_picture().await.unwrap().len(), 0);
    }
}
