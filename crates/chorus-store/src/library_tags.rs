//! What the library says about a file, for writing it into the file or naming the file by it
//! (docs/design/TAGS-AND-RENAMER.md §The mapping, "filled by Library"), and which files a person
//! means by a song, an edition or an album.

use chorus_domain::catalog::CreditRole;
use chorus_domain::entity::{Artist, Recording, Release, ReleaseGroup};
use chorus_domain::id::{Id, LibraryDirId};
use chorus_domain::loudness::Loudness;
use chorus_domain::path::FileLoc;
use chorus_domain::release::{MediumFormat, PartialDate, PrimaryType, SecondaryType};
use chorus_domain::time::UnixMs;
use chorus_metadata::consensus::consensus;
use chorus_metadata::model::{Claim, EntityKind, FieldId, ReleaseField};
use serde::Deserialize;

use crate::library::FileFingerprint;
use crate::library_dir::stored_at;
use crate::{Result, Store, StoreError};

/// What a person means by "these files".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileScope {
    /// Every edition of an album.
    Group(Id<ReleaseGroup>),
    Release(Id<Release>),
    /// Every copy of a song.
    Recording(Id<Recording>),
    /// The songs and albums it is credited on.
    Artist(Id<Artist>),
    /// What lies at or below this path, in any of the library's directories.
    Folder(String),
    /// The whole library.
    Everything,
}

/// A folder with songs in it.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct SongFolder {
    pub name: String,
    /// The songs' files at any depth below it.
    pub files: u32,
}

/// A path the index holds, present or not.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct KnownPath {
    pub file: i64,
    pub dir: i64,
    pub path: String,
}

/// A present audio file, as the index knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedFile {
    pub file: i64,
    pub dir: LibraryDirId,
    pub at: FileLoc,
    pub fp: FileFingerprint,
    /// It holds several songs [G-060]: nothing may change it for one of them.
    pub divided: bool,
}

/// A row of [`Store::files_in`].
#[derive(sqlx::FromRow)]
struct IndexedRow {
    file: i64,
    dir: i64,
    dir_path: String,
    path: String,
    size: i64,
    mtime: i64,
    divided: bool,
}

/// One name of a credit: the artist's name as printed, what joins it to the next, who it is, and the name it goes by.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CreditName(pub String, pub String, pub Option<String>, pub Option<String>, pub Option<String>);

impl CreditName {
    pub fn name(&self) -> &str {
        &self.0
    }
    pub fn join(&self) -> &str {
        &self.1
    }
    pub fn sort(&self) -> Option<&str> {
        self.2.as_deref()
    }
    pub fn mbid(&self) -> Option<&str> {
        self.3.as_deref()
    }
    /// The one name of this artist, however this credit spells it.
    pub fn own(&self) -> &str {
        self.4.as_deref().unwrap_or(&self.0)
    }
}

/// A credit as printed.
pub fn printed(credit: &[CreditName]) -> String {
    credit.iter().flat_map(|p| [p.name(), p.join()]).collect()
}

/// The library's values for one file's song on its edition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryTags {
    pub release: Id<Release>,
    pub recording_uuid: String,
    pub title: String,
    pub credit: Vec<CreditName>,
    pub recording_mbid: Option<String>,
    pub isrcs: Vec<String>,
    pub genres: Vec<String>,
    pub album: String,
    pub album_credit: Vec<CreditName>,
    pub release_mbid: Option<String>,
    pub group_mbid: Option<String>,
    pub track: Option<u32>,
    pub track_total: Option<u32>,
    pub disc: Option<u32>,
    pub disc_total: Option<u32>,
    pub disc_title: Option<String>,
    pub media: Option<MediumFormat>,
    /// As the source that knows the edition best has them.
    pub labels: Vec<String>,
    pub catalog_numbers: Vec<String>,
    pub date: Option<PartialDate>,
    /// The earliest edition's.
    pub original_date: Option<PartialDate>,
    pub primary_type: Option<PrimaryType>,
    pub secondary_types: Vec<SecondaryType>,
    pub status: Option<String>,
    pub country: Option<String>,
    pub barcode: Option<String>,
    /// Who did what besides the artists, by name; the same person once for each thing.
    pub people: Vec<(CreditRole, String)>,
    /// Measured on this very file; `None` until then.
    pub loudness: Option<Loudness>,
}

impl LibraryTags {
    /// The people who did `role`.
    pub fn named(&self, role: CreditRole) -> impl Iterator<Item = &str> {
        self.people.iter().filter(move |(r, _)| *r == role).map(|(_, name)| name.as_str())
    }
}

fn list<T: for<'de> Deserialize<'de>>(column: &'static str, json: &str) -> Result<Vec<T>> {
    serde_json::from_str(json).map_err(|_| StoreError::Corrupt { table: "release", column, value: json.to_owned() })
}

fn date(y: Option<i64>, m: Option<i64>, d: Option<i64>) -> Option<PartialDate> {
    let part = |n: Option<i64>| n.and_then(|n| u8::try_from(n).ok());
    PartialDate::new(i32::try_from(y?).ok()?, part(m), part(d))
}

fn number(n: Option<i64>) -> Option<u32> {
    n.and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0)
}

/// What the source shown for `field` says of an edition, all of it: one edition may come out on two
/// labels, each with its number.
pub(crate) fn all_said(field: ReleaseField, claims: &[Claim]) -> Vec<String> {
    let field = FieldId::Release(field);
    let Some(best) = consensus(field, claims).shown.into_iter().next() else { return Vec::new() };
    let mut said: Vec<String> = Vec::new();
    for c in claims.iter().filter(|c| c.is_current() && c.field == field) {
        // MusicBrainz writes "[no label]" and "[none]" for an edition without one.
        let nothing = c.value.starts_with('[') && c.value.ends_with(']');
        if !nothing && (c.source, &c.record) == (best.source, &best.record) && !said.contains(&c.value) {
            said.push(c.value.clone());
        }
    }
    said
}

impl Store {
    /// Every path the index holds, files gone missing included: their names are taken.
    pub async fn known_paths(&self) -> Result<Vec<KnownPath>> {
        Ok(sqlx::query_as("SELECT id AS file, dir_id AS dir, path FROM file").fetch_all(self.reader()).await?)
    }

    /// [`Self::known_paths`], those of every library.
    pub async fn all_known_paths(&self) -> Result<Vec<KnownPath>> {
        crate::own_library::over_all(self.known_paths()).await
    }

    /// Where a file is now, in its directory, and as what the index knows it.
    pub async fn indexed_as(&self, file: i64) -> Result<Option<(String, FileFingerprint)>> {
        let row: Option<(String, i64, i64)> = sqlx::query_as("SELECT path, size, mtime_ms FROM file WHERE id = ?")
            .bind(file)
            .fetch_optional(self.reader())
            .await?;
        Ok(row.map(|(path, size, mtime)| {
            (path, FileFingerprint { size: u64::try_from(size).unwrap_or(0), mtime: UnixMs(mtime) })
        }))
    }

    /// The people named on a file's song, each once for what they did, the first named first. Not those only
    /// MusicBrainz names: they aren't the file's.
    async fn people_of_file(&self, file: i64) -> Result<Vec<(CreditRole, String)>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT cr.role, al.text FROM copy c JOIN credit_role cr ON cr.recording_id = c.recording_id
             JOIN artist_alias al ON al.artist_id = cr.artist_id AND al.is_primary = 1
             WHERE c.file_id = ? AND cr.source <> 'musicbrainz' GROUP BY cr.role, cr.artist_id ORDER BY MIN(cr.id)",
        )
        .bind(file)
        .fetch_all(self.reader())
        .await?;
        // The schema admits only the roles there are.
        Ok(rows.into_iter().filter_map(|(role, name)| Some((CreditRole::parse(&role)?, name))).collect())
    }

    /// The present audio files of `scope`, by directory and path.
    pub async fn files_in(&self, scope: FileScope) -> Result<Vec<IndexedFile>> {
        let (mut group, mut release, mut recording, mut artist, mut folder) = (None, None, None, None, None);
        match scope {
            FileScope::Group(g) => group = Some(g.raw()),
            FileScope::Release(r) => release = Some(r.raw()),
            FileScope::Recording(r) => recording = Some(r.raw()),
            FileScope::Artist(a) => artist = Some(a.raw()),
            FileScope::Folder(path) => folder = Some(path),
            FileScope::Everything => {}
        }
        let rows: Vec<IndexedRow> = sqlx::query_as(
            "SELECT f.id AS file, f.dir_id AS dir, d.path AS dir_path, f.path, f.size, f.mtime_ms AS mtime,
                    max(c.segment_start_ms IS NOT NULL) AS divided
             FROM file f JOIN library_dir d ON d.id = f.dir_id AND d.enabled = 1 AND d.role = 'library'
             JOIN copy c ON c.file_id = f.id AND c.kind = 'local'
             JOIN track t ON t.id = c.track_id JOIN release r ON r.id = t.release_id
             WHERE f.kind = 'audio' AND f.missing_since IS NULL
               AND (?1 IS NULL OR r.release_group_id = ?1)
               AND (?2 IS NULL OR r.id = ?2)
               AND (?3 IS NULL OR c.recording_id = ?3)
               AND (?4 IS NULL OR EXISTS (SELECT 1 FROM artist_credit_part p
                                          WHERE p.artist_id = ?4 AND p.credit_id IN (r.credit_id, t.credit_id)))
               AND (?5 IS NULL OR f.path = ?5 OR substr(f.path, 1, length(?5) + 1) = ?5 || '/')
             GROUP BY f.id
             ORDER BY f.dir_id, f.path",
        )
        .bind(group)
        .bind(release)
        .bind(recording)
        .bind(artist)
        .bind(folder)
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(IndexedFile {
                    file: r.file,
                    dir: LibraryDirId::from_raw(r.dir),
                    at: stored_at(&r.dir_path, &r.path)?,
                    fp: FileFingerprint { size: u64::try_from(r.size).unwrap_or(0), mtime: UnixMs(r.mtime) },
                    divided: r.divided,
                })
            })
            .collect()
    }

    /// The folders right below `under` ("" for the top) that have songs of the library in them, by name.
    pub async fn song_folders(&self, under: &str) -> Result<Vec<SongFolder>> {
        let below = if under.is_empty() { String::new() } else { format!("{under}/") };
        Ok(sqlx::query_as(
            "WITH below AS (
                 SELECT DISTINCT f.id, substr(f.path, length(?1) + 1) AS path
                 FROM file f JOIN library_dir d ON d.id = f.dir_id AND d.enabled = 1 AND d.role = 'library'
                 JOIN copy c ON c.file_id = f.id AND c.kind = 'local'
                 WHERE f.kind = 'audio' AND f.missing_since IS NULL AND substr(f.path, 1, length(?1)) = ?1)
             SELECT substr(path, 1, instr(path, '/') - 1) AS name, COUNT(*) AS files FROM below
             WHERE instr(path, '/') > 0 GROUP BY 1 ORDER BY name COLLATE NOCASE",
        )
        .bind(below)
        .fetch_all(self.reader())
        .await?)
    }

    /// What the library says about a file; `None` for one on no edition (nothing to say).
    pub async fn library_tags(&self, file: i64) -> Result<Option<LibraryTags>> {
        let Some(r) = sqlx::query!(
            r#"SELECT rec.id AS "rec!: i64", rec.uuid AS "rec_uuid!: String", rec.mbid AS "rec_mbid: String", rec.isrc AS "isrc: String",
                      t.id AS "track!: i64",
                      -- A song renamed by hand; a track keeps what its file prints.
                      COALESCE((SELECT al.text FROM recording_alias al WHERE al.recording_id = rec.id AND al.is_primary = 1
                                 AND al.source = 'user'), t.title) AS "title!: String", t.position AS "position: i64",
                      t.credit_id AS "credit!: i64", r.credit_id AS "album_credit!: i64",
                      m.position AS "disc!: i64", m.title AS "disc_title: String", m.format AS "media: String",
                      (SELECT COUNT(*) FROM track x WHERE x.medium_id = m.id) AS "track_total!: i64",
                      (SELECT COUNT(*) FROM medium x WHERE x.release_id = r.id) AS "disc_total!: i64",
                      ra.text AS "album!: String", r.id AS "release!: i64", r.mbid AS "release_mbid: String",
                      r.status AS "status: String", r.country AS "country: String", r.barcode AS "barcode: String",
                      r.date_year, r.date_month, r.date_day,
                      g.id AS "grp!: i64", g.mbid AS "group_mbid: String", g.primary_type AS "primary_type: String",
                      g.secondary_types AS "secondary_types!: String", c.loudness AS "loudness: String"
               FROM copy c JOIN recording rec ON rec.id = c.recording_id
               JOIN track t ON t.id = c.track_id
               JOIN medium m ON m.id = t.medium_id
               JOIN release r ON r.id = t.release_id
               JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
               JOIN release_group g ON g.id = r.release_group_id
               WHERE c.file_id = ? AND c.segment_start_ms IS NULL LIMIT 1"#,
            file
        )
        .fetch_optional(self.reader())
        .await?
        else {
            return Ok(None);
        };
        let secondary: Vec<String> = list("secondary_types", &r.secondary_types)?;
        let mut isrcs = self.isrcs_of(r.rec).await?;
        if isrcs.is_empty() {
            isrcs.extend(r.isrc);
        }
        let claims = self.claims(EntityKind::Release, r.release).await?;
        Ok(Some(LibraryTags {
            release: Id::from_raw(r.release),
            recording_uuid: r.rec_uuid,
            title: r.title,
            credit: self.credit_names(r.credit).await?,
            recording_mbid: r.rec_mbid,
            isrcs,
            genres: self.genre_names(r.track).await?,
            album: r.album,
            album_credit: self.credit_names(r.album_credit).await?,
            release_mbid: r.release_mbid,
            group_mbid: r.group_mbid,
            track: number(r.position),
            track_total: number(Some(r.track_total)),
            disc: number(Some(r.disc)),
            disc_total: number(Some(r.disc_total)),
            disc_title: r.disc_title,
            media: r.media.as_deref().and_then(MediumFormat::parse),
            labels: all_said(ReleaseField::Label, &claims),
            catalog_numbers: all_said(ReleaseField::CatalogueNumber, &claims),
            date: date(r.date_year, r.date_month, r.date_day),
            original_date: self.first_date(r.grp).await?,
            primary_type: r.primary_type.as_deref().and_then(PrimaryType::parse),
            secondary_types: secondary.iter().filter_map(|s| SecondaryType::parse(s)).collect(),
            status: r.status,
            country: r.country,
            barcode: r.barcode,
            people: self.people_of_file(file).await?,
            loudness: crate::loudness::loudness_of(r.loudness)?,
        }))
    }

    async fn credit_names(&self, credit: i64) -> Result<Vec<CreditName>> {
        let json: String = sqlx::query_scalar(
            "SELECT json_group_array(json_array(p.credited_as, p.join_phrase, a.sort_name, a.mbid,
                        (SELECT al.text FROM artist_alias al WHERE al.artist_id = a.id AND al.is_primary = 1)) ORDER BY p.position)
             FROM artist_credit_part p JOIN artist a ON a.id = p.artist_id WHERE p.credit_id = ?",
        )
        .bind(credit)
        .fetch_one(self.reader())
        .await?;
        list("credit_id", &json)
    }

    async fn isrcs_of(&self, recording: i64) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar!(
            r#"SELECT DISTINCT value AS "v!: String" FROM external_id WHERE namespace = 'isrc' AND recording_id = ? ORDER BY value"#,
            recording
        )
        .fetch_all(self.reader())
        .await?)
    }

    /// A track's genres, the strongest first (GENRES.md): at most five, as clients show them.
    async fn genre_names(&self, track: i64) -> Result<Vec<String>> {
        let mut genres = self.genres_of_tracks(&crate::browse::id_list(&[track])?).await?;
        Ok(genres.remove(&track).unwrap_or_default())
    }

    async fn first_date(&self, group: i64) -> Result<Option<PartialDate>> {
        let r = sqlx::query!(
            "SELECT date_year, date_month, date_day FROM release WHERE release_group_id = ? AND date_year IS NOT NULL
             ORDER BY date_year, ifnull(date_month, 13), ifnull(date_day, 32) LIMIT 1",
            group
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(r.and_then(|r| date(r.date_year, r.date_month, r.date_day)))
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec::Opus;
    use chorus_domain::why::Confidence;
    use chorus_metadata::model::{RecordKind, RecordRef, Source};

    use super::*;
    use crate::testutil::{add_file, file, store};

    #[tokio::test]
    async fn a_file_knows_what_the_library_says() {
        let (store, _dir) = store().await;
        add_file(&store, &file("Sync/U/1.opus", "Archangel", 1, Opus)).await;
        add_file(&store, &file("Sync/U/2.opus", "Near Dark", 2, Opus)).await;
        let song = store.tracks_page(1, 0).await.unwrap().remove(0);
        let album = store.edition(song.album_id).await.unwrap().unwrap();
        let all = store.files_in(FileScope::Group(album.group)).await.unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(store.files_in(FileScope::Release(song.album_id)).await.unwrap(), all);
        assert_eq!(store.files_in(FileScope::Recording(song.recording)).await.unwrap().len(), 1);
        let t = store.library_tags(all[0].file).await.unwrap().unwrap();
        assert_eq!((t.title.as_str(), t.track, t.track_total), ("Archangel", Some(1), Some(2)));
        assert!(!printed(&t.credit).is_empty() && !t.album.is_empty());
        assert!(t.labels.is_empty() && t.catalog_numbers.is_empty(), "nobody said");
    }

    #[test]
    fn labels_come_from_one_record_and_are_left_out_when_there_is_none() {
        let says = |record: &str, field: ReleaseField, value: &str| Claim {
            entity: EntityKind::Release,
            entity_id: 1,
            field: FieldId::Release(field),
            value: value.into(),
            source: Source::MusicBrainz,
            record: RecordRef::new(Source::MusicBrainz, RecordKind::Release, record).ok(),
            confidence: Confidence::new(1.0).unwrap(),
            observed_at: UnixMs(1),
            superseded_at: None,
        };
        let two = [
            says("one", ReleaseField::Label, "Quay Records"),
            says("one", ReleaseField::Label, "Harbour"),
            says("one", ReleaseField::Label, "Quay Records"),
            says("one", ReleaseField::CatalogueNumber, "QUAY 01"),
        ];
        assert_eq!(all_said(ReleaseField::Label, &two), ["Quay Records", "Harbour"]);
        assert_eq!(all_said(ReleaseField::CatalogueNumber, &two), ["QUAY 01"]);
        let own =
            [says("one", ReleaseField::Label, "[no label]"), says("one", ReleaseField::CatalogueNumber, "[none]")];
        assert_eq!(all_said(ReleaseField::Label, &own), [""; 0]);
        assert_eq!(all_said(ReleaseField::CatalogueNumber, &own), [""; 0]);
        let others = [says("one", ReleaseField::Label, "Harbour"), says("two", ReleaseField::Label, "Quay Records")];
        assert_eq!(all_said(ReleaseField::Label, &others).len(), 1, "two records are not mixed");
    }
}
