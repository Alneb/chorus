//! Read models of the library *as modelled* (docs/design/API-LIBRARY-MODEL.md): release groups
//! and their editions with the default edition's reason, an edition's media and printed tracks,
//! a recording with its appearances and roles, its copies (the format selector), and an
//! artist's profile (aliases, relations, albums).
//!
//! The browse rows (`browse.rs`) stay as they are: they are the flat Subsonic-shaped views.
//! These are the full shapes, for the native API and the web UI.
//!
//! **Hidden rows.** Every read takes a [`HiddenRows`]: with `Exclude` a hidden row reads as
//! absent, the same as the browse reads; for copies it also means "present copies only". Lists
//! name owned albums only; a read by id and the snapshot walk answer whatever nobody hid
//! (DISCOVERY.md §Reachable, owned, hidden).
//!
//! **Not applied yet:** `user_override`. The manual-edits step (A6, next) is its first writer
//! and adds it to these reads (decided by the owner's coordinator, session 007).

use std::collections::HashMap;

use chorus_domain::asset::{CopyKind, CopyMedia, CopyStatus, Provenance, Service};
use chorus_domain::audio::Codec;
use chorus_domain::catalog::{ArtistKind, ArtistRelationKind, CreditRole, EditionRank, FactSource, HiddenRows};
use chorus_domain::copy_rule::Network;
use chorus_domain::credit::{AliasKind, AliasSource};
use chorus_domain::entity::{self, Artist, Recording, Release, ReleaseGroup, Track};
use chorus_domain::id::{Id, Uid, UserId};
use chorus_domain::release::{MediumFormat, PartialDate, PrimaryType, ReleaseStatus, SecondaryType};
use chorus_domain::stream::ProviderId;
use chorus_domain::title::RecordingVersion;

use crate::browse::u32_of;
use crate::browse::{PlaySource, PlayableFile, PlayableStream, id_list, served_copies, uid_of};
use crate::{RelatedHere, Result, Store, StoreError, VersionHere};

/// The catalogue entities a bulk snapshot walks ([`Store::catalog_ids_after`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogKind {
    ReleaseGroup,
    Release,
    Recording,
    Artist,
}

/// One part of a display credit: the name as printed, and the artist it links to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreditPartRow {
    pub artist: Id<Artist>,
    pub artist_uid: Uid<Artist>,
    /// The artist's main name (primary alias), which the credit may print differently.
    pub name: String,
    pub credited_as: String,
    pub join: String,
}

/// A release group (an album, every edition together).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupRow {
    pub id: Id<ReleaseGroup>,
    pub uid: Uid<ReleaseGroup>,
    /// The default edition's printed title (or the oldest edition's, while there is no default).
    pub title: String,
    pub credit: Vec<CreditPartRow>,
    pub primary_type: Option<PrimaryType>,
    pub secondary_types: Vec<SecondaryType>,
    /// The earliest year of its editions.
    pub first_year: Option<i32>,
    /// Editions the read's [`HiddenRows`] shows.
    pub editions: u32,
    pub default_release: Option<Id<Release>>,
    pub default_release_uid: Option<Uid<Release>>,
    pub pinned: bool,
    pub mbid: Option<String>,
    /// Every edition is hidden.
    pub hidden: bool,
    /// An edition is owned, one nobody hid when there is such: the album is in the library's lists.
    pub owned: bool,
    /// When the library first held it (its row was made: the first scan that found it).
    pub added: chorus_domain::time::UnixMs,
}

/// One edition (release) of a group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditionRow {
    pub id: Id<Release>,
    pub uid: Uid<Release>,
    pub group: Id<ReleaseGroup>,
    pub group_uid: Uid<ReleaseGroup>,
    pub title: String,
    pub credit: Vec<CreditPartRow>,
    pub date: Option<PartialDate>,
    pub status: Option<ReleaseStatus>,
    pub country: Option<String>,
    pub barcode: Option<String>,
    pub packaging: Option<String>,
    pub disambiguation: Option<String>,
    pub mbid: Option<String>,
    pub media: u32,
    /// Distinct medium formats, in medium order.
    pub formats: Vec<MediumFormat>,
    /// What the default-edition rule ranks it on (tracks counted hidden or not).
    pub rank: EditionRank<Id<Release>>,
}

/// One medium (disc) of an edition, with its tracks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediumRow {
    pub position: u32,
    pub format: Option<MediumFormat>,
    pub title: Option<String>,
    pub tracks: Vec<EditionTrackRow>,
}

/// A track as printed on an edition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditionTrackRow {
    pub id: Id<Track>,
    pub uid: Uid<Track>,
    pub recording_uid: Uid<Recording>,
    pub position: Option<u32>,
    /// As printed: "3", "A1".
    pub number: Option<String>,
    pub title: String,
    pub credit: Vec<CreditPartRow>,
    pub duration_ms: Option<u64>,
    /// A person hid its recording.
    pub hidden: bool,
    /// `/stream/{track}` has a file to play for it.
    pub playable: bool,
    /// The provider it plays from; `None` when a file here does.
    pub streamed: Option<ProviderId>,
    /// The provider that has it too, when a file here plays.
    pub also_streams: Option<ProviderId>,
}

/// A recording with where it appears and who did what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingDetail {
    pub id: Id<Recording>,
    pub uid: Uid<Recording>,
    pub title: String,
    pub credit: Vec<CreditPartRow>,
    pub duration_ms: Option<u64>,
    pub isrc: Option<String>,
    pub mbid: Option<String>,
    pub version: Option<RecordingVersion>,
    pub hidden: bool,
    /// A file of it is here.
    pub owned: bool,
    pub appearances: Vec<AppearanceRow>,
    pub roles: Vec<RoleRow>,
    /// The song it is a version of, and the other versions here.
    pub versions: Vec<VersionHere>,
    /// The songs here it was made from, or that were made from it.
    pub related: Vec<RelatedHere>,
}

/// A recording on one edition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppearanceRow {
    pub track_uid: Uid<Track>,
    pub release_uid: Uid<Release>,
    pub release_title: String,
    pub group_uid: Uid<ReleaseGroup>,
    pub disc: u32,
    pub position: Option<u32>,
    pub number: Option<String>,
    /// The title as this edition prints it.
    pub title: String,
}

/// "Who did what" on a recording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleRow {
    pub artist_uid: Uid<Artist>,
    pub name: String,
    pub role: CreditRole,
    pub credited_as: Option<String>,
    pub source: FactSource,
}

/// Whether a copy plays for the reader, and whether by their pin.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CopyChoice {
    /// What `/stream/{track}` plays for this recording's playable track today, for the reader
    /// (their pin, else the default pick).
    pub plays: bool,
    /// The reader pinned this copy on every edition (`copy_preference`).
    pub pinned: bool,
    /// The editions on which the reader pinned this copy.
    pub pinned_on: Vec<Uid<entity::Release>>,
}

/// One copy of a recording (the format selector's row).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyRow {
    pub id: Id<entity::Copy>,
    pub uid: Uid<entity::Copy>,
    pub kind: CopyKind,
    pub media: CopyMedia,
    pub codec: Codec,
    /// The codec was read from what plays (`false`: a stream's provider's usual codec, until it plays).
    pub codec_known: bool,
    pub lossless: bool,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u32>,
    pub channels: Option<u32>,
    pub duration_ms: Option<u64>,
    pub provenance: Provenance,
    /// The service a download or purchase came from, when known.
    pub service: Option<Service>,
    pub status: CopyStatus,
    /// `(start, end)` in ms when the copy is a range of its file; `None` end = to the end.
    pub segment: Option<(u64, Option<u64>)>,
    /// The library file, for local and cached copies.
    pub path: Option<String>,
    pub provider: Option<String>,
    /// The track (and its release) whose tags named this copy.
    pub found_on: Option<(Uid<Track>, Uid<Release>)>,
    pub added_at: i64,
    /// Whether it plays, and why, for the reader.
    pub choice: CopyChoice,
    /// `/stream/copies/{id}` can play it (a present local whole file).
    pub streamable: bool,
}

/// One spelling of an artist's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AliasRow {
    pub text: String,
    pub kind: AliasKind,
    pub source: AliasSource,
    pub primary: bool,
}

/// A relation, seen from the artist asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationRow {
    pub kind: ArtistRelationKind,
    /// `true`: "this artist `kind` other" (from → to); `false`: "other `kind` this artist".
    pub outgoing: bool,
    pub other_uid: Uid<Artist>,
    pub other_name: String,
    pub begin: Option<String>,
    pub end: Option<String>,
    pub source: FactSource,
}

/// An artist's profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistProfileRow {
    pub id: Id<Artist>,
    pub uid: Uid<Artist>,
    pub name: String,
    pub sort_name: Option<String>,
    pub kind: Option<ArtistKind>,
    pub disambiguation: Option<String>,
    pub mbid: Option<String>,
    pub hidden: bool,
    /// An owned release credits them: they are in the library's artist list.
    pub owned: bool,
    /// What they play, the strongest first.
    pub genres: Vec<String>,
    pub aliases: Vec<AliasRow>,
    pub relations: Vec<RelationRow>,
    /// The albums whose editions credit the artist, oldest first.
    pub groups: Vec<GroupRow>,
}

fn u64_of(v: i64) -> u64 {
    u64::try_from(v).unwrap_or(0)
}

/// A stored wire name read back through its enum's parser (unknown = corrupt, never a default).
pub(crate) fn wire<E>(table: &'static str, column: &'static str, s: String, parse: fn(&str) -> Option<E>) -> Result<E> {
    parse(&s).ok_or(StoreError::Corrupt { table, column, value: s })
}

pub(crate) fn opt_wire<E>(
    table: &'static str,
    column: &'static str,
    s: Option<String>,
    parse: fn(&str) -> Option<E>,
) -> Result<Option<E>> {
    s.map(|s| wire(table, column, s, parse)).transpose()
}

fn date_of(y: Option<i64>, m: Option<i64>, d: Option<i64>) -> Option<PartialDate> {
    let part = |v: Option<i64>| v.and_then(|v| u8::try_from(v).ok());
    PartialDate::new(i32::try_from(y?).ok()?, part(m), part(d))
}

fn secondary_types(json: &str) -> Result<Vec<SecondaryType>> {
    let corrupt = || StoreError::Corrupt { table: "release_group", column: "secondary_types", value: json.to_owned() };
    let names: Vec<String> = serde_json::from_str(json).map_err(|_| corrupt())?;
    names.iter().map(|n| SecondaryType::parse(n).ok_or_else(corrupt)).collect()
}

impl Store {
    /// Display credits by id, each in part order (one query for many credits).
    async fn credits(&self, ids: &[i64]) -> Result<HashMap<i64, Vec<CreditPartRow>>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let list = id_list(ids)?;
        let rows = sqlx::query!(
            r#"SELECT p.credit_id AS "credit!: i64", p.artist_id AS "artist!: i64", a.uuid AS "uid!: String",
                      al.text AS "name!: String", p.credited_as AS "credited_as!: String", p.join_phrase AS "join!: String"
               FROM artist_credit_part p
               JOIN artist a ON a.id = p.artist_id
               JOIN artist_alias al ON al.artist_id = a.id AND al.is_primary = 1
               WHERE p.credit_id IN (SELECT value FROM json_each(?1))
               ORDER BY p.credit_id, p.position"#,
            list
        )
        .fetch_all(self.reader())
        .await?;
        let mut out: HashMap<i64, Vec<CreditPartRow>> = HashMap::new();
        for r in rows {
            out.entry(r.credit).or_default().push(CreditPartRow {
                artist: Id::from_raw(r.artist),
                artist_uid: uid_of("artist", r.uid)?,
                name: r.name,
                credited_as: r.credited_as,
                join: r.join,
            });
        }
        Ok(out)
    }

    /// One page of release groups, by title (offset paging; hidden ones as `hidden` says).
    pub async fn release_groups_page(&self, limit: u32, offset: u32, hidden: HiddenRows) -> Result<Vec<GroupRow>> {
        let (limit, offset, all) = (i64::from(limit), i64::from(offset), hidden.include());
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT g.id FROM release_group g
               JOIN release r ON r.id = COALESCE(g.default_release_id, (SELECT MIN(x.id) FROM release x WHERE x.release_group_id = g.id))
               JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
               WHERE EXISTS (SELECT 1 FROM release v WHERE v.release_group_id = g.id AND v.owned = 1 AND (v.hidden = 0 OR (?3 AND NOT EXISTS (SELECT 1 FROM release o WHERE o.release_group_id = g.id AND o.hidden = 0))))
               ORDER BY ifnull(ra.sorts_as, ra.text) COLLATE NOCASE, g.uuid LIMIT ?1 OFFSET ?2",
        )
        .bind(limit)
        .bind(offset)
        .bind(all)
        .fetch_all(self.reader())
        .await?;
        self.group_rows(&ids, hidden).await
    }

    /// The ids of one kind of catalogue entity above `after`, by id: the walk behind the bulk
    /// snapshot routes (docs/design/MIRROR.md §Bootstrap). Only rows a reader with `Exclude` can
    /// see; the caller builds each answer with the detail route's own function, which may still
    /// find a row gone (then it is skipped).
    pub async fn catalog_ids_after(
        &self,
        kind: CatalogKind,
        after: i64,
        limit: u32,
        hidden: HiddenRows,
    ) -> Result<crate::Keyset<i64>> {
        let (limit, all) = (i64::from(limit), hidden.include());
        let ids = match kind {
            CatalogKind::ReleaseGroup => {
                sqlx::query_scalar!(
                    r#"SELECT g.id AS "id!: i64" FROM release_group g
                       WHERE g.id > ?1 AND (?3 OR EXISTS (SELECT 1 FROM release v WHERE v.release_group_id = g.id AND v.hidden = 0))
                       ORDER BY g.id LIMIT ?2"#,
                    after,
                    limit,
                    all
                )
                .fetch_all(self.reader())
                .await?
            }
            CatalogKind::Release => {
                sqlx::query_scalar!(
                    r#"SELECT id AS "id!: i64" FROM release WHERE id > ?1 AND (?3 OR hidden = 0) ORDER BY id LIMIT ?2"#,
                    after,
                    limit,
                    all
                )
                .fetch_all(self.reader())
                .await?
            }
            CatalogKind::Recording => {
                sqlx::query_scalar!(
                    r#"SELECT id AS "id!: i64" FROM recording WHERE id > ?1 AND (?3 OR hidden = 0) ORDER BY id LIMIT ?2"#,
                    after,
                    limit,
                    all
                )
                .fetch_all(self.reader())
                .await?
            }
            CatalogKind::Artist => {
                sqlx::query_scalar!(
                    r#"SELECT id AS "id!: i64" FROM artist WHERE id > ?1 AND (?3 OR hidden = 0) ORDER BY id LIMIT ?2"#,
                    after,
                    limit,
                    all
                )
                .fetch_all(self.reader())
                .await?
            }
        };
        let next = crate::Keyset::<()>::next_of(&ids, limit);
        Ok(crate::Keyset { items: ids, next })
    }

    /// How many ids [`Self::catalog_ids_after`] walks for `kind` in all (the same filters): a
    /// snapshot's progress total.
    pub async fn catalog_count(&self, kind: CatalogKind, hidden: HiddenRows) -> Result<u32> {
        let all = hidden.include();
        let n = match kind {
            CatalogKind::ReleaseGroup => {
                sqlx::query_scalar!(
                    r#"SELECT COUNT(*) AS "n!: i64" FROM release_group g
                       WHERE ?1 OR EXISTS (SELECT 1 FROM release v WHERE v.release_group_id = g.id AND v.hidden = 0)"#,
                    all
                )
                .fetch_one(self.reader())
                .await?
            }
            CatalogKind::Release => {
                sqlx::query_scalar!(r#"SELECT COUNT(*) AS "n!: i64" FROM release WHERE ?1 OR hidden = 0"#, all)
                    .fetch_one(self.reader())
                    .await?
            }
            CatalogKind::Recording => {
                sqlx::query_scalar!(r#"SELECT COUNT(*) AS "n!: i64" FROM recording WHERE ?1 OR hidden = 0"#, all)
                    .fetch_one(self.reader())
                    .await?
            }
            CatalogKind::Artist => {
                sqlx::query_scalar!(r#"SELECT COUNT(*) AS "n!: i64" FROM artist WHERE ?1 OR hidden = 0"#, all)
                    .fetch_one(self.reader())
                    .await?
            }
        };
        Ok(u32_of(n))
    }

    /// Release groups with an id above `after`, by id (keyset paging for full copies).
    pub async fn release_groups_after(
        &self,
        after: i64,
        limit: u32,
        hidden: HiddenRows,
    ) -> Result<crate::Keyset<GroupRow>> {
        let (limit, all) = (i64::from(limit), hidden.include());
        let ids = sqlx::query_scalar!(
            r#"SELECT g.id AS "id!: i64" FROM release_group g
               WHERE g.id > ?1 AND EXISTS (SELECT 1 FROM release v WHERE v.release_group_id = g.id AND v.owned = 1 AND (v.hidden = 0 OR (?3 AND NOT EXISTS (SELECT 1 FROM release o WHERE o.release_group_id = g.id AND o.hidden = 0))))
               ORDER BY g.id LIMIT ?2"#,
            after,
            limit,
            all
        )
        .fetch_all(self.reader())
        .await?;
        let next = crate::Keyset::<()>::next_of(&ids, limit);
        Ok(crate::Keyset { items: self.group_rows(&ids, hidden).await?, next })
    }

    pub async fn release_group(&self, id: Id<ReleaseGroup>, hidden: HiddenRows) -> Result<Option<GroupRow>> {
        Ok(self.group_rows(&[id.raw()], hidden).await?.into_iter().next())
    }

    /// Release groups by id, in the order given; absent (or hidden, unless included) ones are
    /// skipped.
    pub async fn release_groups(&self, ids: &[Id<ReleaseGroup>], hidden: HiddenRows) -> Result<Vec<GroupRow>> {
        self.group_rows(&raw_ids(ids), hidden).await
    }

    /// The full rows of these groups, in the order given; hidden groups only with `Include`.
    async fn group_rows(&self, ids: &[i64], hidden: HiddenRows) -> Result<Vec<GroupRow>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let (list, all) = (id_list(ids)?, hidden.include());
        let rows = sqlx::query!(
            r#"SELECT g.id AS "id!: i64", g.uuid AS "uid!: String", g.mbid, g.credit_id AS "credit!: i64",
                      g.primary_type, g.secondary_types AS "secondary!: String",
                      g.default_release_id AS "default_id?: i64", dr.uuid AS "default_uid?: String",
                      g.default_pinned AS "pinned!: i64", g.created_at AS "added!: i64",
                      (SELECT ra.text FROM release r JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
                       WHERE r.release_group_id = g.id ORDER BY (r.id = g.default_release_id) DESC, r.id LIMIT 1) AS "title!: String",
                      ifnull(CAST(substr(g.first_date, 1, 4) AS INTEGER), (SELECT MIN(r.date_year) FROM release r WHERE r.release_group_id = g.id)) AS "first_year?: i64",
                      (SELECT COUNT(*) FROM release r WHERE r.release_group_id = g.id AND (?2 OR r.hidden = 0)) AS "editions!: i64",
                      NOT EXISTS (SELECT 1 FROM release r WHERE r.release_group_id = g.id AND r.hidden = 0) AS "hidden!: bool",
                      EXISTS (SELECT 1 FROM release r WHERE r.release_group_id = g.id AND r.owned = 1
                                AND (r.hidden = 0 OR NOT EXISTS (SELECT 1 FROM release o WHERE o.release_group_id = g.id AND o.hidden = 0))) AS "owned!: bool"
               FROM release_group g LEFT JOIN release dr ON dr.id = g.default_release_id
               WHERE g.id IN (SELECT value FROM json_each(?1))"#,
            list,
            all
        )
        .fetch_all(self.reader())
        .await?;
        let rows: Vec<_> = rows.into_iter().filter(|r| hidden.shows(r.hidden)).collect();
        let credits = self.credits(&rows.iter().map(|r| r.credit).collect::<Vec<_>>()).await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let row = GroupRow {
                id: Id::from_raw(r.id),
                uid: uid_of("release_group", r.uid)?,
                title: r.title,
                credit: credits.get(&r.credit).cloned().unwrap_or_default(),
                primary_type: opt_wire("release_group", "primary_type", r.primary_type, PrimaryType::parse)?,
                secondary_types: secondary_types(&r.secondary)?,
                first_year: r.first_year.and_then(|y| i32::try_from(y).ok()),
                editions: u32_of(r.editions),
                default_release: r.default_id.map(Id::from_raw),
                default_release_uid: r.default_uid.map(|u| uid_of("release", u)).transpose()?,
                pinned: r.pinned == 1,
                mbid: r.mbid,
                hidden: r.hidden,
                owned: r.owned,
                added: chorus_domain::time::UnixMs(r.added),
            };
            out.push((r.id, row));
        }
        Ok(crate::browse::in_order(ids, out))
    }

    /// Every edition of a group, oldest first, **hidden ones included** (the default-edition
    /// rule ranks them all; callers filter what they show).
    pub async fn group_editions(&self, id: Id<ReleaseGroup>) -> Result<Vec<EditionRow>> {
        Ok(self.groups_editions(&[id]).await?.remove(&id).unwrap_or_default())
    }

    /// [`Self::group_editions`] for many groups, in a fixed number of queries.
    pub async fn groups_editions(
        &self,
        groups: &[Id<ReleaseGroup>],
    ) -> Result<HashMap<Id<ReleaseGroup>, Vec<EditionRow>>> {
        if groups.is_empty() {
            return Ok(HashMap::new());
        }
        let list = id_list(&raw_ids(groups))?;
        let ids = sqlx::query_scalar!(
            r#"SELECT id AS "id!: i64" FROM release WHERE release_group_id IN (SELECT value FROM json_each(?1)) ORDER BY id"#,
            list
        )
        .fetch_all(self.reader())
        .await?;
        let mut out: HashMap<Id<ReleaseGroup>, Vec<EditionRow>> = HashMap::new();
        for e in self.edition_rows(&ids).await? {
            out.entry(e.group).or_default().push(e);
        }
        Ok(out)
    }

    /// One edition, hidden or not (the caller applies its [`HiddenRows`]).
    pub async fn edition(&self, id: Id<Release>) -> Result<Option<EditionRow>> {
        Ok(self.editions(&[id]).await?.into_iter().next())
    }

    /// Editions by id, in the order given, hidden or not; ids with no row are skipped.
    pub async fn editions(&self, ids: &[Id<Release>]) -> Result<Vec<EditionRow>> {
        self.edition_rows(&raw_ids(ids)).await
    }

    async fn edition_rows(&self, ids: &[i64]) -> Result<Vec<EditionRow>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let list = id_list(ids)?;
        // The rank columns are the settle step's (`library.rs::settle_groups`), column for column.
        let rows = sqlx::query!(
            r#"SELECT r.id AS "id!: i64", r.uuid AS "uid!: String", r.release_group_id AS "group!: i64", g.uuid AS "group_uid!: String",
                      ra.text AS "title!: String", r.credit_id AS "credit!: i64",
                      r.date_year, r.date_month, r.date_day, r.status, r.country, r.barcode, r.packaging, r.disambiguation, r.mbid,
                      r.hidden AS "hidden!: bool", r.owned AS "owned!: bool",
                      EXISTS (SELECT 1 FROM track t JOIN copy c ON c.track_id = t.id
                              WHERE t.release_id = r.id AND c.kind = 'local' AND c.status = 'present' AND c.lossless = 1) AS "lossless!: bool",
                      (SELECT COUNT(*) FROM track t JOIN copy c ON c.track_id = t.id
                       WHERE t.release_id = r.id AND c.status = 'present') AS "present!: i64",
                      (SELECT COUNT(*) FROM track t WHERE t.release_id = r.id) AS "tracks!: i64"
               FROM release r
               JOIN release_group g ON g.id = r.release_group_id
               JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
               WHERE r.id IN (SELECT value FROM json_each(?1))"#,
            list
        )
        .fetch_all(self.reader())
        .await?;
        let media = sqlx::query!(
            r#"SELECT release_id AS "release!: i64", format FROM medium
               WHERE release_id IN (SELECT value FROM json_each(?1)) ORDER BY release_id, position"#,
            list
        )
        .fetch_all(self.reader())
        .await?;
        let mut formats: HashMap<i64, (u32, Vec<MediumFormat>)> = HashMap::new();
        for m in media {
            let entry = formats.entry(m.release).or_default();
            entry.0 += 1;
            if let Some(f) = opt_wire("medium", "format", m.format, MediumFormat::parse)?
                && !entry.1.contains(&f)
            {
                entry.1.push(f);
            }
        }
        let credits = self.credits(&rows.iter().map(|r| r.credit).collect::<Vec<_>>()).await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let id = Id::from_raw(r.id);
            let (media, formats) = formats.remove(&r.id).unwrap_or_default();
            let row = EditionRow {
                id,
                uid: uid_of("release", r.uid)?,
                group: Id::from_raw(r.group),
                group_uid: uid_of("release_group", r.group_uid)?,
                title: r.title,
                credit: credits.get(&r.credit).cloned().unwrap_or_default(),
                date: date_of(r.date_year, r.date_month, r.date_day),
                status: opt_wire("release", "status", r.status, ReleaseStatus::parse)?,
                country: r.country,
                barcode: r.barcode,
                packaging: r.packaging,
                disambiguation: r.disambiguation,
                mbid: r.mbid,
                media,
                formats,
                rank: EditionRank {
                    key: id,
                    hidden: r.hidden,
                    owned: r.owned,
                    owned_lossless: r.lossless,
                    present_copies: u32_of(r.present),
                    tracks: u32_of(r.tracks),
                },
            };
            out.push((r.id, row));
        }
        Ok(crate::browse::in_order(ids, out))
    }

    /// An edition's media with their tracks, in disc and track order; tracks of hidden
    /// recordings only with `Include`. A stream that is several songs of the edition in one is left out.
    pub async fn edition_media(&self, id: Id<Release>, hidden: HiddenRows) -> Result<Vec<MediumRow>> {
        Ok(self.editions_media(&[id], hidden).await?.remove(&id).unwrap_or_default())
    }

    /// [`Self::edition_media`] for many editions, in a fixed number of queries. An edition with
    /// no track the read shows is absent.
    pub async fn editions_media(
        &self,
        ids: &[Id<Release>],
        hidden: HiddenRows,
    ) -> Result<HashMap<Id<Release>, Vec<MediumRow>>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let (list, all) = (id_list(&raw_ids(ids))?, hidden.include());
        let rows = sqlx::query!(
            r#"SELECT t.release_id AS "release!: i64", t.id AS "id!: i64", t.uuid AS "uid!: String", rec.uuid AS "rec_uid!: String",
                      m.position AS "disc!: i64", m.format, m.title AS mtitle,
                      t.position, t.number, t.title AS "title!: String", t.credit_id AS "credit!: i64",
                      COALESCE(t.duration_ms, rec.duration_ms) AS "duration?: i64", rec.hidden AS "hidden!: bool",
                      EXISTS (SELECT 1 FROM track_copy c WHERE c.track_id = t.id AND c.playable = 1) AS "playable!: bool",
                      EXISTS (SELECT 1 FROM track_copy c WHERE c.track_id = t.id AND c.playable = 1 AND c.kind = 'local') AS "file_here!: bool",
                      (SELECT c.provider FROM track_copy c WHERE c.track_id = t.id AND c.playable = 1 AND c.kind = 'remote'
                       ORDER BY c.pick_rank DESC, c.id LIMIT 1) AS "streams?: String"
               FROM track t
               JOIN medium m ON m.id = t.medium_id
               JOIN recording rec ON rec.id = t.recording_id
               WHERE t.release_id IN (SELECT value FROM json_each(?1)) AND (?2 OR rec.hidden = 0)
                 AND NOT EXISTS (SELECT 1 FROM recording_relation x JOIN track o ON o.recording_id = x.to_recording AND o.release_id = t.release_id
                                 WHERE x.from_recording = t.recording_id AND x.kind = 'medley_of')
               ORDER BY t.release_id, m.position, t.position IS NULL, t.position, rtrim(t.number, '0123456789'),
                        length(t.number), t.number, t.title, t.id"#,
            list,
            all
        )
        .fetch_all(self.reader())
        .await?;
        let credits = self.credits(&rows.iter().map(|r| r.credit).collect::<Vec<_>>()).await?;
        let mut out: HashMap<Id<Release>, Vec<MediumRow>> = HashMap::new();
        for r in rows {
            let media = out.entry(Id::from_raw(r.release)).or_default();
            let disc = u32_of(r.disc);
            if media.last().is_none_or(|m| m.position != disc) {
                media.push(MediumRow {
                    position: disc,
                    format: opt_wire("medium", "format", r.format, MediumFormat::parse)?,
                    title: r.mtitle,
                    tracks: Vec::new(),
                });
            }
            let streams = opt_wire("copy", "provider", r.streams, ProviderId::parse)?;
            let track = EditionTrackRow {
                id: Id::from_raw(r.id),
                uid: uid_of("track", r.uid)?,
                recording_uid: uid_of("recording", r.rec_uid)?,
                position: r.position.map(u32_of),
                number: r.number,
                title: r.title,
                credit: credits.get(&r.credit).cloned().unwrap_or_default(),
                duration_ms: r.duration.map(u64_of),
                hidden: r.hidden,
                playable: r.playable,
                streamed: streams.filter(|_| !r.file_here),
                also_streams: streams.filter(|_| r.file_here),
            };
            if let Some(m) = media.last_mut() {
                m.tracks.push(track);
            }
        }
        Ok(out)
    }

    /// A recording with its appearances (editions the read shows) and roles.
    pub async fn recording_detail(&self, id: Id<Recording>, hidden: HiddenRows) -> Result<Option<RecordingDetail>> {
        Ok(self.recording_details(&[id], hidden).await?.into_iter().next())
    }

    /// [`Self::recording_detail`] for many recordings, in the order given and in a fixed number
    /// of queries; absent (or hidden, unless included) ones are skipped.
    pub async fn recording_details(&self, ids: &[Id<Recording>], hidden: HiddenRows) -> Result<Vec<RecordingDetail>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let (list, all) = (id_list(&raw_ids(ids))?, hidden.include());
        let heads = sqlx::query!(
            r#"SELECT rec.id AS "id!: i64", rec.uuid AS "uid!: String", al.text AS "title!: String", rec.credit_id AS "credit!: i64",
                      rec.duration_ms, rec.isrc, rec.mbid, rec.version, rec.hidden AS "hidden!: bool", rec.owned AS "owned!: bool"
               FROM recording rec JOIN recording_alias al ON al.recording_id = rec.id AND al.is_primary = 1
               WHERE rec.id IN (SELECT value FROM json_each(?1))"#,
            list
        )
        .fetch_all(self.reader())
        .await?;
        let heads: Vec<_> = heads.into_iter().filter(|r| hidden.shows(r.hidden)).collect();
        if heads.is_empty() {
            return Ok(Vec::new());
        }
        let shown = id_list(&heads.iter().map(|r| r.id).collect::<Vec<_>>())?;
        let mut appearances: HashMap<i64, Vec<AppearanceRow>> = HashMap::new();
        for a in sqlx::query!(
            r#"SELECT t.recording_id AS "rec!: i64", t.uuid AS "track!: String", rel.uuid AS "release!: String",
                      ra.text AS "release_title!: String", g.uuid AS "group_uid!: String", m.position AS "disc!: i64",
                      t.position, t.number, t.title AS "title!: String"
               FROM track t
               JOIN release rel ON rel.id = t.release_id
               JOIN release_group g ON g.id = rel.release_group_id
               JOIN release_alias ra ON ra.release_id = rel.id AND ra.is_primary = 1
               JOIN medium m ON m.id = t.medium_id
               WHERE t.recording_id IN (SELECT value FROM json_each(?1)) AND (?2 OR rel.hidden = 0)
               ORDER BY t.recording_id, lower(ra.text) = lower(t.title), rel.date_year IS NULL, rel.date_year, rel.id, t.id"#,
            shown,
            all
        )
        .fetch_all(self.reader())
        .await?
        {
            appearances.entry(a.rec).or_default().push(AppearanceRow {
                track_uid: uid_of("track", a.track)?,
                release_uid: uid_of("release", a.release)?,
                release_title: a.release_title,
                group_uid: uid_of("release_group", a.group_uid)?,
                disc: u32_of(a.disc),
                position: a.position.map(u32_of),
                number: a.number,
                title: a.title,
            });
        }
        let mut roles = self.roles_of(&shown, all).await?;
        let mut versions = self.versions_here(&shown, all).await?;
        let mut related = self.related_here(&shown, all).await?;
        let credits = self.credits(&heads.iter().map(|r| r.credit).collect::<Vec<_>>()).await?;
        let mut out = HashMap::with_capacity(heads.len());
        for r in heads {
            let (versions, related) = crate::versions::said_once(
                versions.remove(&r.id).unwrap_or_default(),
                related.remove(&r.id).unwrap_or_default(),
            );
            let detail = RecordingDetail {
                id: Id::from_raw(r.id),
                uid: uid_of("recording", r.uid)?,
                title: r.title,
                credit: credits.get(&r.credit).cloned().unwrap_or_default(),
                duration_ms: r.duration_ms.map(u64_of),
                isrc: r.isrc,
                mbid: r.mbid,
                version: opt_wire("recording", "version", r.version, RecordingVersion::parse)?,
                hidden: r.hidden,
                owned: r.owned,
                appearances: appearances.remove(&r.id).unwrap_or_default(),
                roles: roles.remove(&r.id).unwrap_or_default(),
                versions,
                related,
            };
            out.insert(detail.id, detail);
        }
        Ok(take_in_order(ids, out))
    }

    /// Who did what on these recordings (a JSON list of row ids), by row id.
    async fn roles_of(&self, shown: &str, all: bool) -> Result<HashMap<i64, Vec<RoleRow>>> {
        let mut roles: HashMap<i64, Vec<RoleRow>> = HashMap::new();
        for x in sqlx::query!(
            r#"SELECT cr.recording_id AS "rec!: i64", a.uuid AS "uid!: String", al.text AS "name!: String",
                      cr.role AS "role!: String", cr.credited_as, cr.source AS "source!: String"
               FROM credit_role cr
               JOIN artist a ON a.id = cr.artist_id
               JOIN artist_alias al ON al.artist_id = a.id AND al.is_primary = 1
               WHERE cr.recording_id IN (SELECT value FROM json_each(?1)) AND (?2 OR a.hidden = 0)
               ORDER BY cr.recording_id, cr.role, al.sort_key, cr.id"#,
            shown,
            all
        )
        .fetch_all(self.reader())
        .await?
        {
            let role = RoleRow {
                artist_uid: uid_of("artist", x.uid)?,
                name: x.name,
                role: wire("credit_role", "role", x.role, CreditRole::parse)?,
                credited_as: x.credited_as,
                source: wire("credit_role", "source", x.source, FactSource::parse)?,
            };
            // Every file of a song names its composer: once is enough.
            let known = roles.entry(x.rec).or_default();
            if !known.contains(&role) {
                known.push(role);
            }
        }
        Ok(roles)
    }

    /// The recordings among `ids` the read shows (hidden ones only with `Include`), with their
    /// public ids: the cheap existence check of a copy list.
    pub async fn recordings_shown(
        &self,
        ids: &[Id<Recording>],
        hidden: HiddenRows,
    ) -> Result<HashMap<Id<Recording>, Uid<Recording>>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let (list, all) = (id_list(&raw_ids(ids))?, hidden.include());
        sqlx::query!(
            r#"SELECT id AS "id!: i64", uuid AS "uid!: String" FROM recording
               WHERE id IN (SELECT value FROM json_each(?1)) AND (?2 OR hidden = 0)"#,
            list,
            all
        )
        .fetch_all(self.reader())
        .await?
        .into_iter()
        .map(|r| Ok((Id::from_raw(r.id), uid_of("recording", r.uid)?)))
        .collect()
    }

    /// A recording's copies, best first (present, lossless, higher bitrate); with `Exclude`
    /// only present ones.
    pub async fn recording_copies(
        &self,
        id: Id<Recording>,
        hidden: HiddenRows,
        reader: Option<UserId>,
    ) -> Result<Vec<CopyRow>> {
        Ok(self.recordings_copies(&[id], hidden, reader).await?.remove(&id).unwrap_or_default())
    }

    /// [`Self::recording_copies`] for many recordings, in a fixed number of queries. A recording
    /// with no copy is absent.
    pub async fn recordings_copies(
        &self,
        ids: &[Id<Recording>],
        hidden: HiddenRows,
        reader: Option<UserId>,
    ) -> Result<HashMap<Id<Recording>, Vec<CopyRow>>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let (list, all) = (id_list(&raw_ids(ids))?, hidden.include());
        let rows = sqlx::query!(
            r#"SELECT c.recording_id AS "rec!: i64", c.id AS "id!: i64", c.uuid AS "uid!: String", c.kind AS "kind!: String",
                      c.media AS "media!: String", c.codec AS "codec!: String", c.codec_known AS "codec_known!: bool", c.lossless AS "lossless!: bool", c.bitrate_kbps,
                      c.sample_rate, c.bit_depth, c.channels, c.duration_ms, c.provenance AS "provenance!: String", c.service,
                      c.status AS "status!: String", c.segment_start_ms, c.segment_end_ms, f.path AS "path?: String", c.provider, c.playable AS "playable!: bool",
                      t.uuid AS "track_uid?: String", rel.uuid AS "release_uid?: String", c.added_at AS "added!: i64"
               FROM copy c
               LEFT JOIN file f ON f.id = c.file_id
               LEFT JOIN track t ON t.id = c.track_id
               LEFT JOIN release rel ON rel.id = t.release_id
               WHERE c.recording_id IN (SELECT value FROM json_each(?1)) AND (?2 OR c.status = 'present')
               ORDER BY c.recording_id, c.status = 'present' DESC, c.pick_rank DESC, c.id"#,
            list,
            all
        )
        .fetch_all(self.reader())
        .await?;
        let defaults = self.default_copies(ids, reader).await?;
        let pins = match reader {
            Some(u) => self.copy_pins_of(u, ids).await?,
            None => HashMap::new(),
        };
        let mut out: HashMap<Id<Recording>, Vec<CopyRow>> = HashMap::new();
        for r in rows {
            let rec = Id::from_raw(r.rec);
            let pins = pins.get(&rec).map_or(&[][..], Vec::as_slice);
            let kind = wire("copy", "kind", r.kind, CopyKind::parse)?;
            let status = wire("copy", "status", r.status, CopyStatus::parse)?;
            let segment = r.segment_start_ms.map(|s| (u64_of(s), r.segment_end_ms.map(u64_of)));
            let found_on = match (r.track_uid, r.release_uid) {
                (Some(t), Some(rel)) => Some((uid_of("track", t)?, uid_of("release", rel)?)),
                _ => None,
            };
            out.entry(rec).or_default().push(CopyRow {
                id: Id::from_raw(r.id),
                uid: uid_of("copy", r.uid)?,
                kind,
                media: wire("copy", "media", r.media, CopyMedia::parse)?,
                codec: wire("copy", "codec", r.codec, Codec::parse)?,
                codec_known: r.codec_known,
                lossless: r.lossless,
                bitrate_kbps: r.bitrate_kbps.map(u32_of),
                sample_rate: r.sample_rate.map(u32_of),
                bit_depth: r.bit_depth.map(u32_of),
                channels: r.channels.map(u32_of),
                duration_ms: r.duration_ms.map(u64_of),
                provenance: wire("copy", "provenance", r.provenance, Provenance::parse)?,
                service: opt_wire("copy", "service", r.service, Service::parse)?,
                status,
                segment,
                streamable: r.playable,
                path: r.path,
                provider: r.provider,
                found_on,
                added_at: r.added,
                choice: CopyChoice {
                    plays: defaults.get(&rec) == Some(&r.id),
                    pinned: pins.iter().any(|(e, c)| e.is_none() && c.raw() == r.id),
                    pinned_on: pins.iter().filter(|(_, c)| c.raw() == r.id).filter_map(|(e, _)| *e).collect(),
                },
            });
        }
        Ok(out)
    }

    /// The copy the plain stream plays for each recording: its playable track's served copy
    /// (the same two rules playlists and `/stream/{track}` use).
    async fn default_copies(
        &self,
        ids: &[Id<Recording>],
        reader: Option<UserId>,
    ) -> Result<HashMap<Id<Recording>, i64>> {
        let tracks = self.playable_tracks(ids).await?;
        let raw: Vec<i64> = tracks.values().map(|t| t.id.raw()).collect();
        let mut conn = self.reader().acquire().await?;
        let served = served_copies(&mut conn, &raw, reader, Network::Any).await?;
        Ok(tracks.into_iter().filter_map(|(rec, t)| served.get(&t.id.raw()).map(|c| (rec, *c))).collect())
    }

    /// What a chosen copy plays from: its whole file or its stream, else `None` (a missing file;
    /// segments and discs aren't served yet).
    pub async fn copy_source(&self, id: Id<entity::Copy>) -> Result<Option<PlaySource>> {
        let raw = id.raw();
        let Some(r) = sqlx::query!(
            r#"SELECT d.path AS "dir?: String", f.path AS "path?: String", c.codec AS "codec!: String", f.size AS "size?: i64", f.mtime_ms AS "mtime?: i64", c.bitrate_kbps,
                      c.provider, c.provider_ref
               FROM copy c LEFT JOIN file f ON f.id = c.file_id LEFT JOIN library_dir d ON d.id = f.dir_id
               WHERE c.id = ? AND c.playable = 1"#,
            raw
        )
        .fetch_optional(self.reader())
        .await?
        else {
            return Ok(None);
        };
        let (codec, bitrate_kbps) = (wire("copy", "codec", r.codec, Codec::parse)?, r.bitrate_kbps.map(u32_of));
        let (Some(dir), Some(path)) = (r.dir, r.path) else {
            let stream = crate::browse::stream_of(r.provider, r.provider_ref)?;
            return Ok(Some(PlaySource::Stream(PlayableStream { stream, codec, bitrate_kbps })));
        };
        Ok(Some(PlaySource::File(PlayableFile {
            at: crate::library_dir::stored_at(&dir, &path)?,
            codec,
            size: u64_of(r.size.unwrap_or(0)),
            mtime_ms: r.mtime.unwrap_or(0),
            bitrate_kbps,
        })))
    }

    /// An artist's profile: names, relations (to artists the read shows), and albums.
    pub async fn artist_profile(&self, id: Id<Artist>, hidden: HiddenRows) -> Result<Option<ArtistProfileRow>> {
        Ok(self.artist_profiles(&[id], hidden).await?.into_iter().next())
    }

    /// [`Self::artist_profile`] for many artists, in the order given and in a fixed number of
    /// queries; absent (or hidden, unless included) ones are skipped.
    pub async fn artist_profiles(&self, ids: &[Id<Artist>], hidden: HiddenRows) -> Result<Vec<ArtistProfileRow>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let (list, all) = (id_list(&raw_ids(ids))?, hidden.include());
        let heads = sqlx::query!(
            r#"SELECT a.id AS "id!: i64", a.uuid AS "uid!: String", al.text AS "name!: String", a.sort_name, a.kind,
                      a.disambiguation, a.mbid, a.hidden AS "hidden!: bool", a.owned AS "owned!: bool"
               FROM artist a JOIN artist_alias al ON al.artist_id = a.id AND al.is_primary = 1
               WHERE a.id IN (SELECT value FROM json_each(?1))"#,
            list
        )
        .fetch_all(self.reader())
        .await?;
        let heads: Vec<_> = heads.into_iter().filter(|a| hidden.shows(a.hidden)).collect();
        if heads.is_empty() {
            return Ok(Vec::new());
        }
        let shown = id_list(&heads.iter().map(|a| a.id).collect::<Vec<_>>())?;
        let mut aliases = self.aliases_of(&shown).await?;
        // A relation between two artists of the page is listed under each, as each one reads it.
        let mut relations: HashMap<i64, Vec<RelationRow>> = HashMap::new();
        for x in sqlx::query!(
            r#"SELECT me.id AS "me!: i64", r.kind AS "kind!: String", (r.from_artist = me.id) AS "outgoing!: bool",
                      o.uuid AS "uid!: String", oal.text AS "name!: String", r.begin_date, r.end_date, r.source AS "source!: String"
               FROM artist me
               JOIN artist_relation r ON r.from_artist = me.id OR r.to_artist = me.id
               JOIN artist o ON o.id = CASE WHEN r.from_artist = me.id THEN r.to_artist ELSE r.from_artist END
               JOIN artist_alias oal ON oal.artist_id = o.id AND oal.is_primary = 1
               WHERE me.id IN (SELECT value FROM json_each(?1)) AND (?2 OR o.hidden = 0)
               ORDER BY me.id, r.kind, oal.sort_key, r.id"#,
            shown,
            all
        )
        .fetch_all(self.reader())
        .await?
        {
            relations.entry(x.me).or_default().push(RelationRow {
                kind: wire("artist_relation", "kind", x.kind, ArtistRelationKind::parse)?,
                outgoing: x.outgoing,
                other_uid: uid_of("artist", x.uid)?,
                other_name: x.name,
                begin: x.begin_date,
                end: x.end_date,
                source: wire("artist_relation", "source", x.source, FactSource::parse)?,
            });
        }
        // Each artist's albums, oldest first; the group rows are built once for the whole page.
        let credited = sqlx::query!(
            r#"SELECT p.artist_id AS "artist!: i64", r.release_group_id AS "group!: i64"
               FROM artist_credit_part p JOIN release r ON r.credit_id = p.credit_id
               WHERE p.artist_id IN (SELECT value FROM json_each(?1))
               GROUP BY p.artist_id, r.release_group_id
               ORDER BY p.artist_id, MIN(r.date_year) IS NULL, MIN(r.date_year), r.release_group_id"#,
            shown
        )
        .fetch_all(self.reader())
        .await?;
        let mut group_ids: Vec<i64> = credited.iter().map(|c| c.group).collect();
        group_ids.sort_unstable();
        group_ids.dedup();
        let groups: HashMap<i64, GroupRow> =
            self.group_rows(&group_ids, hidden).await?.into_iter().map(|g| (g.id.raw(), g)).collect();
        let mut albums: HashMap<i64, Vec<GroupRow>> = HashMap::new();
        for c in credited {
            if let Some(g) = groups.get(&c.group) {
                albums.entry(c.artist).or_default().push(g.clone());
            }
        }
        let mut genres = self.genres_shown(&heads.iter().map(|a| Id::from_raw(a.id)).collect::<Vec<_>>()).await?;
        let mut out = HashMap::with_capacity(heads.len());
        for a in heads {
            let row = ArtistProfileRow {
                id: Id::from_raw(a.id),
                uid: uid_of("artist", a.uid)?,
                name: a.name,
                sort_name: a.sort_name,
                kind: opt_wire("artist", "kind", a.kind, ArtistKind::parse)?,
                disambiguation: a.disambiguation,
                mbid: a.mbid,
                hidden: a.hidden,
                owned: a.owned,
                genres: genres.remove(&Id::from_raw(a.id)).unwrap_or_default(),
                aliases: aliases.remove(&a.id).unwrap_or_default(),
                relations: relations.remove(&a.id).unwrap_or_default(),
                groups: albums.remove(&a.id).unwrap_or_default(),
            };
            out.insert(row.id, row);
        }
        Ok(take_in_order(ids, out))
    }

    /// The aliases of the artists in `list` (a JSON id list), primary first, by artist id.
    async fn aliases_of(&self, list: &str) -> Result<HashMap<i64, Vec<AliasRow>>> {
        let mut aliases: HashMap<i64, Vec<AliasRow>> = HashMap::new();
        for x in sqlx::query!(
            r#"SELECT artist_id AS "artist!: i64", text AS "text!: String", kind AS "kind!: String",
                      source AS "source!: String", is_primary AS "primary!: bool"
               FROM artist_alias WHERE artist_id IN (SELECT value FROM json_each(?1))
               ORDER BY artist_id, is_primary DESC, sort_key, text"#,
            list
        )
        .fetch_all(self.reader())
        .await?
        {
            aliases.entry(x.artist).or_default().push(AliasRow {
                text: x.text,
                kind: wire("artist_alias", "kind", x.kind, AliasKind::parse)?,
                source: wire("artist_alias", "source", x.source, AliasSource::parse)?,
                primary: x.primary,
            });
        }
        Ok(aliases)
    }
}

/// The raw ids of typed ids, for an `IN (SELECT value FROM json_each(?))` list.
fn raw_ids<T>(ids: &[Id<T>]) -> Vec<i64> {
    ids.iter().map(|i| i.raw()).collect()
}

/// Rows keyed by id, in the order of `ids`; ids with no row are skipped.
fn take_in_order<K: Eq + std::hash::Hash, T>(ids: &[K], mut rows: HashMap<K, T>) -> Vec<T> {
    ids.iter().filter_map(|id| rows.remove(id)).collect()
}

#[cfg(test)]
mod tests {
    use chorus_domain::catalog::{DefaultReason, explain_default};
    use chorus_domain::id::Mbid;

    use super::*;
    use crate::testutil::{file, store};

    async fn one_id(store: &Store, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql).fetch_one(store.reader()).await.unwrap()
    }

    /// The Burial case of `library.rs`: a 3-track Opus deluxe edition and a 1-track FLAC
    /// original in one group. The settled default and the domain's recomputed reason agree.
    async fn two_editions(store: &Store) -> Id<ReleaseGroup> {
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let group = Mbid::parse("6f0d7d8f-1111-4222-8333-944455566677").unwrap();
        for n in 1..=3 {
            let mut f = file(&format!("Sync/YT/Burial/Untrue Deluxe/{n}.opus"), &format!("Song {n}"), n, Codec::Opus);
            f.tags.album = "Untrue (Deluxe)".into();
            f.tags.edition.group_mbid = Some(group);
            tx.upsert_local_file(&f, scan).await.unwrap();
        }
        let mut f = file("ORIGINALS/Burial/Untrue/1.flac", "Song 1", 1, Codec::Flac);
        f.tags.edition.group_mbid = Some(group);
        tx.upsert_local_file(&f, scan).await.unwrap();
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();
        Id::from_raw(one_id(store, "SELECT id FROM release_group").await)
    }

    #[tokio::test]
    async fn a_group_lists_its_editions_and_the_reason_for_its_default() {
        let (store, _dir) = store().await;
        let g = two_editions(&store).await;
        let group = store.release_group(g, HiddenRows::Exclude).await.unwrap().unwrap();
        assert_eq!((group.title.as_str(), group.editions, group.pinned), ("Untrue", 2, false));
        assert_eq!(group.credit.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Burial"]);
        let editions = store.group_editions(g).await.unwrap();
        let ranks: Vec<_> = editions.iter().map(|e| e.rank).collect();
        let why = explain_default(group.default_release, group.pinned, &ranks).unwrap();
        assert_eq!((why.reason, Some(why.pick)), (DefaultReason::OwnedLossless, group.default_release));
        let deluxe = editions.iter().find(|e| e.title == "Untrue (Deluxe)").unwrap();
        assert_eq!((deluxe.rank.tracks, deluxe.rank.present_copies, deluxe.rank.owned_lossless), (3, 3, false));
        assert_eq!(store.release_groups_page(10, 0, HiddenRows::Exclude).await.unwrap().len(), 1);
        let keyset = store.release_groups_after(0, 10, HiddenRows::Exclude).await.unwrap();
        assert_eq!((keyset.items.len(), keyset.next), (1, None));

        let media = store.edition_media(deluxe.id, HiddenRows::Exclude).await.unwrap();
        assert_eq!(media.len(), 1);
        let titles: Vec<_> = media[0].tracks.iter().map(|t| (t.title.as_str(), t.playable)).collect();
        assert_eq!(titles, [("Song 1", true), ("Song 2", true), ("Song 3", true)]);
    }

    /// A song whose file is gone keeps its page and its place on the album, out of the lists; one a
    /// person hid reads as absent unless asked for.
    #[tokio::test]
    async fn a_gone_file_is_not_owned_and_only_a_person_hides() {
        let (store, _dir) = store().await;
        two_editions(&store).await;
        // Song 3's only copy disappears.
        sqlx::query(
            "UPDATE copy SET status = 'missing' WHERE file_id = (SELECT id FROM file WHERE path LIKE '%/3.opus')",
        )
        .execute(&store.writer)
        .await
        .unwrap();
        let mut tx = store.write().await.unwrap();
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();
        let rec: Id<Recording> = Id::from_raw(
            one_id(
                &store,
                "SELECT recording_id FROM copy WHERE file_id = (SELECT id FROM file WHERE path LIKE '%/3.opus')",
            )
            .await,
        );
        let deluxe: Id<Release> =
            Id::from_raw(one_id(&store, "SELECT release_id FROM release_alias WHERE text = 'Untrue (Deluxe)'").await);
        let songs = async |h| {
            let media = store.edition_media(deluxe, h).await.unwrap();
            media.iter().flat_map(|m| &m.tracks).map(|t| t.playable).collect::<Vec<_>>()
        };
        let gone = store.recording_detail(rec, HiddenRows::Exclude).await.unwrap().unwrap();
        assert!(!gone.hidden && !gone.owned);
        assert_eq!(songs(HiddenRows::Exclude).await, [true, true, false]);
        assert_eq!(store.recording_copies(rec, HiddenRows::Exclude, None).await.unwrap(), Vec::new());
        let copies = store.recording_copies(rec, HiddenRows::Include, None).await.unwrap();
        assert_eq!((copies.len(), copies[0].status, copies[0].streamable), (1, CopyStatus::Missing, false));

        let mut tx = store.write().await.unwrap();
        tx.edit(&crate::Edit::HideRecording(rec, true), &crate::Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.recording_detail(rec, HiddenRows::Exclude).await.unwrap(), None);
        assert!(store.recording_detail(rec, HiddenRows::Include).await.unwrap().unwrap().hidden);
        assert_eq!(songs(HiddenRows::Exclude).await.len(), 2);
        assert_eq!(songs(HiddenRows::Include).await.len(), 3);
    }

    /// The deluxe Song 1 gets a second copy, a FLAC (without a bitrate tag) next to the Opus.
    /// Both are listed, the lossless first; it is the one the plain stream plays, and each can
    /// be streamed.
    #[tokio::test]
    async fn a_recording_lists_its_copies_and_appearances() {
        let (store, _dir) = store().await;
        let group = two_editions(&store).await;
        let mut f = file("Sync/YT/Burial/Untrue Deluxe/1.flac", "Song 1", 1, Codec::Flac);
        f.tags.album = "Untrue (Deluxe)".into();
        // No bitrate tag: it must still beat the 160 kbps Opus (owner: lossless first).
        f.bitrate_kbps = None;
        f.tags.edition.group_mbid = store
            .release_group(group, HiddenRows::Exclude)
            .await
            .unwrap()
            .unwrap()
            .mbid
            .map(|m| Mbid::parse(&m).unwrap());
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let rec = tx.upsert_local_file(&f, scan).await.unwrap();
        tx.commit().await.unwrap();
        let detail = store.recording_detail(rec, HiddenRows::Exclude).await.unwrap().unwrap();
        assert_eq!(detail.title, "Song 1");
        assert_eq!(
            detail.appearances.len(),
            1,
            "the original's Song 1 is another recording until identification merges them"
        );
        assert_eq!(detail.roles, Vec::new(), "its tags name no composer");
        let copies = store.recording_copies(rec, HiddenRows::Exclude, None).await.unwrap();
        assert_eq!(copies.iter().map(|c| c.codec).collect::<Vec<_>>(), [Codec::Flac, Codec::Opus]);
        assert_eq!(copies.iter().filter(|c| c.choice.plays).count(), 1);
        assert!(copies[0].choice.plays, "the lossless copy is the default pick, bitrate tag or not");
        assert!(copies.iter().all(|c| c.streamable && c.found_on.is_some()));
        let flac = store.copy_source(copies[0].id).await.unwrap().unwrap();
        assert_eq!(flac.codec(), Codec::Flac);
    }

    #[tokio::test]
    async fn an_artist_profile_has_names_relations_and_albums() {
        let (store, _dir) = store().await;
        two_editions(&store).await;
        // A second artist and a relation, by hand (nothing writes relations yet).
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let mut f = file("Sync/Kode9/x/1.opus", "Other", 1, Codec::Opus);
        f.tags.artists = vec![crate::TagArtist { name: "Kode9".into(), join: String::new(), mbid: None }];
        f.tags.album_artists = f.tags.artists.clone();
        f.tags.album = "Other".into();
        tx.upsert_local_file(&f, scan).await.unwrap();
        tx.commit().await.unwrap();
        let burial = one_id(&store, "SELECT artist_id FROM artist_alias WHERE text = 'Burial'").await;
        let kode9 = one_id(&store, "SELECT artist_id FROM artist_alias WHERE text = 'Kode9'").await;
        sqlx::query(
            "INSERT INTO artist_relation (from_artist, to_artist, kind, source) VALUES (?, ?, 'collaboration', 'user')",
        )
        .bind(burial)
        .bind(kode9)
        .execute(&store.writer)
        .await
        .unwrap();
        let p = store.artist_profile(Id::from_raw(kode9), HiddenRows::Exclude).await.unwrap().unwrap();
        assert_eq!(p.name, "Kode9");
        assert_eq!(p.aliases.iter().filter(|a| a.primary).count(), 1);
        let rel = &p.relations[0];
        assert_eq!(
            (rel.kind, rel.outgoing, rel.other_name.as_str()),
            (ArtistRelationKind::Collaboration, false, "Burial")
        );
        assert_eq!(p.groups.iter().map(|g| g.title.as_str()).collect::<Vec<_>>(), ["Other"]);
        let b = store.artist_profile(Id::from_raw(burial), HiddenRows::Exclude).await.unwrap().unwrap();
        assert_eq!((b.relations[0].outgoing, b.groups.len()), (true, 1));
    }

    /// The CHECK lists of the tables these reads parse agree with the domain enums.
    #[tokio::test]
    async fn the_schema_accepts_every_catalog_enum_value() {
        let (store, _dir) = store().await;
        two_editions(&store).await;
        let w = &store.writer;
        for k in ArtistKind::ALL {
            sqlx::query("UPDATE artist SET kind = ?").bind(k.as_str()).execute(w).await.unwrap();
        }
        for m in CopyMedia::ALL {
            sqlx::query("UPDATE copy SET media = ?").bind(m.as_str()).execute(w).await.unwrap();
        }
        for v in RecordingVersion::ALL {
            sqlx::query("UPDATE recording SET version = ?").bind(v.as_str()).execute(w).await.unwrap();
        }
        let artist = one_id(&store, "SELECT id FROM artist").await;
        let rec = one_id(&store, "SELECT id FROM recording LIMIT 1").await;
        sqlx::query("INSERT INTO artist (uuid, created_at) VALUES ('00000000-0000-7000-8000-000000000001', 0)")
            .execute(w)
            .await
            .unwrap();
        let other = one_id(&store, "SELECT MAX(id) FROM artist").await;
        for k in ArtistRelationKind::ALL {
            sqlx::query("INSERT INTO artist_relation (from_artist, to_artist, kind, source) VALUES (?, ?, ?, 'user')")
                .bind(artist)
                .bind(other)
                .bind(k.as_str())
                .execute(w)
                .await
                .unwrap();
        }
        for r in CreditRole::ALL {
            // Twice each, as two files of one song say it.
            for s in [FactSource::ALL, FactSource::ALL].concat() {
                sqlx::query("INSERT INTO credit_role (artist_id, role, source, recording_id) VALUES (?, ?, ?, ?)")
                    .bind(artist)
                    .bind(r.as_str())
                    .bind(s.as_str())
                    .bind(rec)
                    .execute(w)
                    .await
                    .unwrap();
            }
        }
        let roles = store.recording_detail(Id::from_raw(rec), HiddenRows::Include).await.unwrap().unwrap().roles;
        assert_eq!(roles.len(), CreditRole::ALL.len() * FactSource::ALL.len());
    }
}
