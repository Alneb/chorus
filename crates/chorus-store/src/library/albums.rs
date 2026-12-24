//! Finding or making the album and the edition a file belongs to.

use chorus_domain::change::{Change, Op};
use chorus_domain::credit::AliasSource;
use chorus_domain::entity::{Artist, Release};
use chorus_domain::id::Id;
use chorus_domain::release::{MediumFormat, PartialDate, PrimaryType};
use chorus_domain::title::album_core;

use super::{EditionFacts, TagFacts, country_code, credit_display, key_part, public_id};
use crate::{Result, WriteTx};

impl WriteTx {
    /// The release these facts name, created if new. `place`: where the file lies, so one folder is
    /// one album ([`Self::release_in_folder`]); a stream lies nowhere. `key`: [`super::release_key`], but for
    /// another album of the name.
    pub(crate) async fn resolve_release(
        &mut self,
        t: &TagFacts,
        place: Option<(i64, &str)>,
        key: String,
    ) -> Result<Id<Release>> {
        let mbid = t.release_mbid.map(|m| m.to_string());
        let found = sqlx::query_scalar!(
            r#"SELECT id AS "id!: i64" FROM release WHERE mbid = ? OR tag_key = ? ORDER BY mbid IS NULL LIMIT 1"#,
            mbid,
            key
        )
        .fetch_optional(self.conn())
        .await?;
        if let Some(id) = found {
            return Ok(Id::from_raw(id));
        }
        let artists = self.resolve_artists(&t.album_artists, t.edition.album_from.name_source()).await?;
        let credit = self.credit_for(&t.album_artists, &artists).await?;
        if let Some((dir, path)) = place
            && let Some(id) = self.release_in_folder(t, dir, path, credit).await?
        {
            return Ok(id);
        }
        let group = self.resolve_group(&t.edition, credit).await?;
        let now = self.now().0;
        let e = &t.edition;
        let (year, month, day) = (
            e.date.map(|d| i64::from(d.year())),
            e.date.and_then(PartialDate::month).map(i64::from),
            e.date.and_then(PartialDate::day).map(i64::from),
        );
        let country = country_code(e);
        let barcode = e.barcode.as_deref().map(str::trim).filter(|b| !b.is_empty());
        let uuid = public_id();
        // An MBID'd release still stores its tag key, so later untagged copies of it find it.
        let id = sqlx::query_scalar!(
            r#"INSERT INTO release (uuid, release_group_id, mbid, credit_id, date_year, date_month, date_day, country, barcode, tag_key, created_at)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id AS "id!: i64""#,
            uuid,
            group,
            mbid,
            credit,
            year,
            month,
            day,
            country,
            barcode,
            key,
            now
        )
        .fetch_one(self.conn())
        .await?;
        let id = self.own_id("release", id).await?;
        let src = t.edition.album_from.alias_source().as_str();
        sqlx::query!(
            "INSERT OR IGNORE INTO release_alias (release_id, text, source, is_primary) VALUES (?, ?, ?, 1)",
            id,
            t.album,
            src
        )
        .execute(self.conn())
        .await?;
        self.record(Change::Release { id: Id::from_raw(id), op: Op::Upsert });
        Ok(Id::from_raw(id))
    }

    /// A release of the same album artist already in this file's folder whose title agrees with
    /// the file's once a leading "[1985] " or "Album Artist - " is dropped (`album_core`): one
    /// album whose files disagree on that noise. The file's title is kept as an alias, and the
    /// clean form (the core itself) becomes the primary title whichever file came first.
    /// The folder is in `lib`, the file's directory: the same folder name in two directories is
    /// two albums.
    async fn release_in_folder(
        &mut self,
        t: &TagFacts,
        lib: i64,
        path: &str,
        credit: i64,
    ) -> Result<Option<Id<Release>>> {
        let Some(cut) = path.rfind('/') else { return Ok(None) };
        let dir = &path[..=cut];
        // Every path in `dir` sorts between "dir/" and "dir0" ('0' follows '/'), so the
        // `file.path` index serves the range; deeper folders are filtered out after.
        let upper = format!("{}0", &path[..cut]);
        let artist = credit_display(&t.album_artists);
        let mine = key_part(album_core(&t.album, &artist));
        let rows = sqlx::query!(
            r#"SELECT DISTINCT r.id AS "id!: i64", ra.text, ra.is_primary AS "primary!: bool", ra.source
               FROM file f JOIN copy c ON c.file_id = f.id JOIN track tr ON tr.id = c.track_id
               JOIN release r ON r.id = tr.release_id JOIN release_alias ra ON ra.release_id = r.id
               WHERE f.dir_id = ?4 AND f.path > ?1 AND f.path < ?2 AND instr(substr(f.path, length(?1) + 1), '/') = 0
                 AND r.credit_id = ?3"#,
            dir,
            upper,
            credit,
            lib
        )
        .fetch_all(self.conn())
        .await?;
        let Some(id) = rows.iter().find(|r| key_part(album_core(&r.text, &artist)) == mine).map(|r| r.id) else {
            return Ok(None);
        };
        let src = AliasSource::FileTag.as_str();
        let clean = album_core(&t.album, &artist) == t.album.trim();
        // A title someone chose (user, MusicBrainz) is never replaced by a tag's.
        let primary_is_kept = rows
            .iter()
            .any(|r| r.id == id && r.primary && (r.source != src || album_core(&r.text, &artist) == r.text.trim()));
        let primary = clean && !primary_is_kept;
        if primary {
            sqlx::query!("UPDATE release_alias SET is_primary = 0 WHERE release_id = ? AND is_primary = 1", id)
                .execute(self.conn())
                .await?;
        }
        sqlx::query!(
            "INSERT INTO release_alias (release_id, text, source, is_primary) VALUES (?, ?, ?, ?)
             ON CONFLICT (release_id, text) DO UPDATE SET is_primary = max(is_primary, excluded.is_primary)",
            id,
            t.album,
            src,
            primary
        )
        .execute(self.conn())
        .await?;
        if primary {
            self.record(Change::Release { id: Id::from_raw(id), op: Op::Upsert });
        }
        Ok(Some(Id::from_raw(id)))
    }

    /// The release group a new release joins: the one with the tags' release group MBID, else a
    /// new one with the release's credit and types (identification then groups editions; REFACTOR §5.5).
    async fn resolve_group(&mut self, e: &EditionFacts, credit: i64) -> Result<i64> {
        let mbid = e.group_mbid.map(|m| m.to_string());
        if let Some(m) = &mbid {
            let found = sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM release_group WHERE mbid = ?"#, m)
                .fetch_optional(self.conn())
                .await?;
            if let Some(id) = found {
                return Ok(id);
            }
        }
        let primary = e.primary_type.map(PrimaryType::as_str);
        let secondary = serde_json::to_string(&e.secondary_types.iter().map(|t| t.as_str()).collect::<Vec<_>>())
            .unwrap_or_else(|_| "[]".into());
        let uuid = public_id();
        let now = self.now().0;
        let id = sqlx::query_scalar!(
            r#"INSERT INTO release_group (uuid, mbid, credit_id, primary_type, secondary_types, created_at)
               VALUES (?, ?, ?, ?, ?, ?) RETURNING id AS "id!: i64""#,
            uuid,
            mbid,
            credit,
            primary,
            secondary,
            now
        )
        .fetch_one(self.conn())
        .await?;
        self.own_id("release_group", id).await
    }

    /// The medium a file's track is on (its disc number; 1 without one), created on first sight
    /// with the tags' format and disc title.
    pub(super) async fn ensure_medium(&mut self, release: Id<Release>, t: &TagFacts) -> Result<i64> {
        let rel = release.raw();
        let position = i64::from(t.disc.unwrap_or(1));
        let format = t.edition.media.map(MediumFormat::as_str);
        let title = t.edition.disc_title.as_deref().map(str::trim).filter(|s| !s.is_empty());
        sqlx::query!(
            "INSERT INTO medium (release_id, position, format, title) VALUES (?, ?, ?, ?)
             ON CONFLICT (release_id, position) DO NOTHING",
            rel,
            position,
            format,
            title
        )
        .execute(self.conn())
        .await?;
        Ok(sqlx::query_scalar!(
            r#"SELECT id AS "id!: i64" FROM medium WHERE release_id = ? AND position = ?"#,
            rel,
            position
        )
        .fetch_one(self.conn())
        .await?)
    }
}
