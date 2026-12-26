//! The two sides of a review item, as the library holds them today.

use chorus_domain::curation::LibraryEntity;
use chorus_domain::entity::{Artist, Recording, Release, ReleaseGroup};
use chorus_domain::id::{Id, Uid};

use super::corrupt;
use crate::{Result, Store};

/// One side of a review item, as the library holds it today.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideFacts {
    /// The uuid of the row that holds the subject now (itself, or what it was merged into).
    pub holder: String,
    pub title: String,
    pub artist: Option<String>,
    pub year: Option<i64>,
    pub duration_ms: Option<i64>,
    /// Recordings: the albums it is on, artists: some of theirs (at most [`SIDE_ALBUMS`]). Releases and groups: empty.
    pub albums: Vec<String>,
    /// Releases and groups: their tracks. Recordings: their files. Artists: their
    /// songs.
    pub count: i64,
    /// What tells an edition or a take apart, as its source words it ("Deluxe", "live").
    pub version: Option<String>,
    /// The codecs of its copies, the best first ("flac", "opus").
    pub codecs: Vec<String>,
    /// Where its best copy is: the file's folder, or the provider it streams from. Of an artist or an album, a
    /// file's when one of its songs has one.
    pub folder: Option<String>,
    pub provider: Option<String>,
    /// The ids that tell two apart: a recording's ISRC, a release's barcode, and MusicBrainz's.
    pub code: Option<String>,
    pub mbid: Option<String>,
}

/// The codecs a side's copies have, as the queries below collect them.
fn codecs(json: &str) -> Result<Vec<String>> {
    serde_json::from_str(json).map_err(|_| corrupt("copy", "codec", json.to_owned()))
}

/// The folder a file lies in; `None` at the top of its library directory.
fn folder_of(path: Option<&str>) -> Option<String> {
    path.and_then(|p| p.rsplit_once('/')).map(|(folder, _)| folder.to_owned())
}

/// Albums listed per recording side.
const SIDE_ALBUMS: i64 = 5;

impl Store {
    /// One side of a review item as it is today; `None` when it no longer exists.
    pub async fn review_side(&self, entity: LibraryEntity, uuid: &str) -> Result<Option<SideFacts>> {
        let mut conn = self.reader().acquire().await?;
        let holder = match entity {
            LibraryEntity::Recording => self.holder::<Recording>(&mut conn, uuid).await?,
            LibraryEntity::Release => self.holder::<Release>(&mut conn, uuid).await?,
            LibraryEntity::ReleaseGroup => self.holder::<ReleaseGroup>(&mut conn, uuid).await?,
            LibraryEntity::Artist => self.holder::<Artist>(&mut conn, uuid).await?,
            // No review asks about genres.
            LibraryEntity::Genre => return Ok(None),
        };
        // Each side takes a connection of its own.
        drop(conn);
        let Some(id) = holder else { return Ok(None) };
        match entity {
            LibraryEntity::Recording => self.recording_side(id).await,
            LibraryEntity::Release => self.release_side(id).await,
            LibraryEntity::ReleaseGroup => self.group_side(id).await,
            LibraryEntity::Artist => self.artist_side(id).await,
            LibraryEntity::Genre => Ok(None),
        }
    }

    async fn holder<T: crate::HasUid>(&self, conn: &mut sqlx::SqliteConnection, uuid: &str) -> Result<Option<i64>> {
        let Ok(public) = Uid::<T>::parse(uuid) else { return Ok(None) };
        Ok(crate::uid::resolve_in(conn, public).await?.id().map(Id::raw))
    }

    /// The best copy among the songs `songs` selects by `?1`, a file before a stream: its path and its provider.
    async fn best_copy(&self, songs: &str, id: i64) -> Result<(Option<String>, Option<String>)> {
        let sql = format!(
            "SELECT f.path, copy.provider FROM copy LEFT JOIN file f ON f.id = copy.file_id
              WHERE copy.status = 'present' AND copy.recording_id IN ({songs})
              ORDER BY f.id IS NULL, copy.pick_rank DESC, copy.id LIMIT 1"
        );
        let found: Option<(Option<String>, Option<String>)> =
            sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(id).fetch_optional(self.reader()).await?;
        Ok(found.unwrap_or_default())
    }

    /// An artist: its name, what tells it from another, some albums and how many songs.
    async fn artist_side(&self, id: i64) -> Result<Option<SideFacts>> {
        #[derive(sqlx::FromRow)]
        struct Row {
            uuid: String,
            name: String,
            version: Option<String>,
            mbid: Option<String>,
            songs: i64,
            albums: String,
        }
        let row: Option<Row> = sqlx::query_as(
            "SELECT a.uuid, n.text AS name, a.disambiguation AS version, a.mbid,
                    (SELECT COUNT(*) FROM recording r
                      WHERE r.credit_id IN (SELECT credit_id FROM artist_credit_part WHERE artist_id = a.id)) AS songs,
                    (SELECT json_group_array(title) FROM (SELECT DISTINCT ra.text AS title FROM artist_credit_part p
                       JOIN release r ON r.credit_id = p.credit_id
                       JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
                      WHERE p.artist_id = a.id ORDER BY ra.text LIMIT ?2)) AS albums
             FROM artist a JOIN artist_alias n ON n.artist_id = a.id AND n.is_primary = 1 WHERE a.id = ?1",
        )
        .bind(id)
        .bind(SIDE_ALBUMS)
        .fetch_optional(self.reader())
        .await?;
        let songs = "SELECT r.id FROM recording r JOIN artist_credit_part p ON p.credit_id = r.credit_id WHERE p.artist_id = ?1";
        let (path, provider) = self.best_copy(songs, id).await?;
        row.map(|r| {
            Ok(SideFacts {
                holder: r.uuid,
                title: r.name,
                artist: None,
                year: None,
                duration_ms: None,
                albums: serde_json::from_str(&r.albums).map_err(|_| corrupt("release_alias", "text", r.albums))?,
                count: r.songs,
                version: r.version,
                codecs: Vec::new(),
                folder: folder_of(path.as_deref()),
                provider,
                code: None,
                mbid: r.mbid,
            })
        })
        .transpose()
    }

    async fn recording_side(&self, id: i64) -> Result<Option<SideFacts>> {
        let r = sqlx::query!(
            r#"SELECT rec.uuid AS "uuid!: String", a.text AS "title!: String", rec.duration_ms,
                      (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position)
                         FROM artist_credit_part c WHERE c.credit_id = rec.credit_id) AS "artist?: String",
                      (SELECT MIN(rel.date_year) FROM track t JOIN release rel ON rel.id = t.release_id
                         WHERE t.recording_id = rec.id) AS "year?: i64",
                      (SELECT json_group_array(title) FROM (SELECT DISTINCT ra.text AS title FROM track t
                         JOIN release_alias ra ON ra.release_id = t.release_id AND ra.is_primary = 1
                         WHERE t.recording_id = rec.id ORDER BY ra.text LIMIT ?2)) AS "albums!: String",
                      (SELECT COUNT(*) FROM copy WHERE copy.recording_id = rec.id) AS "files!: i64",
                      rec.version AS "version?: String", rec.isrc AS "isrc?: String", rec.mbid AS "mbid?: String",
                      (SELECT json_group_array(codec) FROM (SELECT codec FROM copy WHERE copy.recording_id = rec.id
                         AND copy.status = 'present' GROUP BY codec ORDER BY MAX(pick_rank) DESC)) AS "codecs!: String",
                      (SELECT f.path FROM copy JOIN file f ON f.id = copy.file_id WHERE copy.recording_id = rec.id
                         AND copy.status = 'present' ORDER BY copy.pick_rank DESC, copy.id LIMIT 1) AS "path?: String",
                      (SELECT copy.provider FROM copy WHERE copy.recording_id = rec.id AND copy.status = 'present'
                         ORDER BY copy.pick_rank DESC, copy.id LIMIT 1) AS "provider?: String"
               FROM recording rec JOIN recording_alias a ON a.recording_id = rec.id AND a.is_primary = 1
               WHERE rec.id = ?1"#,
            id,
            SIDE_ALBUMS
        )
        .fetch_optional(self.reader())
        .await?;
        r.map(|r| {
            Ok(SideFacts {
                holder: r.uuid,
                title: r.title,
                artist: r.artist,
                year: r.year,
                duration_ms: r.duration_ms,
                albums: serde_json::from_str(&r.albums).map_err(|_| corrupt("release_alias", "text", r.albums))?,
                count: r.files,
                // The plain studio take is what everybody expects: only another kind is worth saying.
                version: r.version.filter(|v| !matches!(v.as_str(), "original" | "unknown" | "other")),
                codecs: codecs(&r.codecs)?,
                folder: folder_of(r.path.as_deref()),
                provider: r.provider,
                code: r.isrc,
                mbid: r.mbid,
            })
        })
        .transpose()
    }

    async fn release_side(&self, id: i64) -> Result<Option<SideFacts>> {
        let r = sqlx::query!(
            r#"SELECT rel.uuid AS "uuid!: String", a.text AS "title!: String", rel.date_year AS "year?: i64",
                      (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position)
                         FROM artist_credit_part c WHERE c.credit_id = rel.credit_id) AS "artist?: String",
                      (SELECT SUM(rec.duration_ms) FROM track t JOIN recording rec ON rec.id = t.recording_id
                         WHERE t.release_id = rel.id) AS "duration_ms?: i64",
                      (SELECT COUNT(*) FROM track t WHERE t.release_id = rel.id) AS "tracks!: i64",
                      rel.disambiguation AS "version?: String", rel.barcode AS "barcode?: String",
                      rel.mbid AS "mbid?: String",
                      (SELECT json_group_array(codec) FROM (SELECT copy.codec FROM track t
                         JOIN copy ON copy.recording_id = t.recording_id AND copy.status = 'present'
                         WHERE t.release_id = rel.id AND (copy.track_id IS NULL OR copy.track_id = t.id)
                         GROUP BY copy.codec ORDER BY COUNT(*) DESC)) AS "codecs!: String",
                      (SELECT f.path FROM track t JOIN copy ON copy.track_id = t.id AND copy.status = 'present'
                         JOIN file f ON f.id = copy.file_id
                         WHERE t.release_id = rel.id ORDER BY t.id LIMIT 1) AS "path?: String",
                      (SELECT copy.provider FROM track t JOIN copy ON copy.recording_id = t.recording_id
                         AND copy.status = 'present' WHERE t.release_id = rel.id
                         ORDER BY copy.pick_rank DESC, copy.id LIMIT 1) AS "provider?: String"
               FROM release rel JOIN release_alias a ON a.release_id = rel.id AND a.is_primary = 1
               WHERE rel.id = ?"#,
            id
        )
        .fetch_optional(self.reader())
        .await?;
        r.map(|r| {
            Ok(SideFacts {
                holder: r.uuid,
                title: r.title,
                artist: r.artist,
                year: r.year,
                duration_ms: r.duration_ms,
                albums: Vec::new(),
                count: r.tracks,
                version: r.version,
                codecs: codecs(&r.codecs)?,
                folder: folder_of(r.path.as_deref()),
                provider: r.provider,
                code: r.barcode,
                mbid: r.mbid,
            })
        })
        .transpose()
    }

    /// A release group, named and dated by its default release, or its first until one is chosen.
    async fn group_side(&self, id: i64) -> Result<Option<SideFacts>> {
        let r = sqlx::query!(
            r#"SELECT g.uuid AS "uuid!: String", a.text AS "title!: String", rel.date_year AS "year?: i64",
                      (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position)
                         FROM artist_credit_part c WHERE c.credit_id = g.credit_id) AS "artist?: String",
                      (SELECT COUNT(*) FROM track t JOIN release r2 ON r2.id = t.release_id
                         WHERE r2.release_group_id = g.id) AS "tracks!: i64",
                      g.mbid AS "mbid?: String"
               FROM release_group g JOIN release rel ON rel.id = COALESCE(g.default_release_id,
                      (SELECT MIN(x.id) FROM release x WHERE x.release_group_id = g.id))
               JOIN release_alias a ON a.release_id = rel.id AND a.is_primary = 1
               WHERE g.id = ?"#,
            id
        )
        .fetch_optional(self.reader())
        .await?;
        let songs =
            "SELECT t.recording_id FROM track t JOIN release r ON r.id = t.release_id WHERE r.release_group_id = ?1";
        let (path, provider) = self.best_copy(songs, id).await?;
        Ok(r.map(|r| SideFacts {
            holder: r.uuid,
            title: r.title,
            artist: r.artist,
            year: r.year,
            duration_ms: None,
            albums: Vec::new(),
            count: r.tracks,
            version: None,
            codecs: Vec::new(),
            folder: folder_of(path.as_deref()),
            provider,
            code: None,
            mbid: r.mbid,
        }))
    }
}
