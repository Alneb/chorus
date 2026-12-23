//! The library index: artists, releases, recordings, tracks and local files.
//!
//! Everything here can be rebuilt from the files (a rescan); see the migration's header.
//!
//! **Identity from tags.** The scanner hands over [`NewLocalFile`]: what the file's tags say
//! ([`TagFacts`]) plus its technical facts. Resolution, in order:
//! * artist: by MBID, else by any alias with the same name key (`NameKey::artist`: case, "&"/"and",
//!   punctuation and a leading "The" don't matter), else new;
//! * release: by MBID, else by `tag_key` = normalised (album artist credit, album title), else new.
//!   `tag_key` is evidence, not a UNIQUE identity (REFACTOR-base-schema.md §1); here it
//!   decides which release a file joins; identification then groups and merges with more evidence.
//!   Files whose tags agree on album + album artist but carry *different* release MBIDs (two
//!   editions tagged by different tools) land in one release, which keeps the first MBID. Found on
//!   the owner's library in the first real scan; telling editions apart is MusicBrainz matching's
//!   job (M4), and merging is the safe direction (a split can't be undone without user data loss);
//! * recording: by MBID, else by `tag_key` = release key + normalised (artist credit, title,
//!   disc.track), else new. The track position is part of the key on purpose: albums with several
//!   tracks of the same title ("Untitled", "Interlude") must not merge. The same song in two trees
//!   (an Opus and an Ogg copy of one album) *does* merge, which is exactly one recording with two
//!   assets.
//!
//! Splitting "A feat. B" into two artists from a single tag string is deliberately **not** done
//! here: guessing wrong ("AC/DC", "Simon & Garfunkel") is worse than one combined artist. Files
//! with multi-valued ARTISTS tags give real parts; MusicBrainz matching (M4) fixes the rest.

use std::collections::{BTreeSet, HashMap};

use chorus_domain::asset::{CopyKind, FileKind, Origin, Provenance, Service};
use chorus_domain::audio::Codec;
use chorus_domain::change::{Change, Op};
use chorus_domain::credit::{AliasKind, AliasSource};
use chorus_domain::entity::{Artist, Recording, Release, ReleaseGroup};
use chorus_domain::id::{Id, Isrc, Mbid};
use chorus_domain::key::{KeyKind, NameKey, sort_key};
use chorus_domain::listen::normalise;
use chorus_domain::path::LibPath;
use chorus_domain::release::{MediumFormat, PartialDate, PrimaryType, SecondaryType};
use chorus_domain::time::{DurationMs, UnixMs};
use chorus_domain::title::{Title, album_core};

use crate::MergeKind;
pub use crate::album_from::AlbumFrom;
use crate::claim::Placed;
use crate::scan::ScanId;
use crate::{Result, Store, StoreError, WriteTx};

/// One credited artist as a file's tags name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagArtist {
    pub name: String,
    /// Text after this artist (`" & "`, `" feat. "`, `""` for the last).
    pub join: String,
    pub mbid: Option<Mbid<Artist>>,
}

/// What a file's tags say about the music. The scanner fills the gaps before handing it over
/// (a missing title becomes the file name, a missing album the folder name), so every text here
/// is non-blank; the schema's CHECK constraints back that up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagFacts {
    pub title: String,
    /// Non-empty, in credit order.
    pub artists: Vec<TagArtist>,
    pub album: String,
    /// Non-empty; the scanner uses `artists` when the file has no album artist.
    pub album_artists: Vec<TagArtist>,
    pub disc: Option<u32>,
    pub track: Option<u32>,
    /// What the tags say about the release this file is on.
    pub edition: EditionFacts,
    pub recording_mbid: Option<Mbid<Recording>>,
    pub release_mbid: Option<Mbid<Release>>,
    /// Every ISRC the tags carry (one recording may have several; research/09 A4).
    pub isrcs: Vec<Isrc>,
    /// Who wrote the song; empty when the tags don't say.
    pub composers: Vec<TagArtist>,
    /// The genre field's values, as written (several per file are common).
    pub genres: Vec<String>,
}

/// What a file's tags say about its release and medium (REFACTOR-base-schema.md §5.5). The first
/// file makes the release with them; from then on the release shows what most of its files say
/// (`claim.rs`). A medium keeps its first file's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditionFacts {
    pub date: Option<PartialDate>,
    pub group_mbid: Option<Mbid<ReleaseGroup>>,
    pub primary_type: Option<PrimaryType>,
    pub secondary_types: Vec<SecondaryType>,
    /// ISO 3166-1 alpha-2 (or XW/XE), upper case.
    pub country: Option<String>,
    pub barcode: Option<String>,
    pub media: Option<MediumFormat>,
    /// The disc's own title (DISCSUBTITLE).
    pub disc_title: Option<String>,
    /// The track's printed number when it is more than a number ("A1").
    pub number: Option<String>,
    /// Where the album title came from: the tags, or the scanner's guess (the folder name).
    pub album_from: AlbumFrom,
}

impl EditionFacts {
    /// Only a year (tests, synthetic libraries).
    pub fn dated(year: i32) -> Self {
        Self { date: PartialDate::year_only(year), ..Self::default() }
    }
}

/// A file the scanner read, ready to be indexed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewLocalFile {
    pub path: LibPath,
    pub codec: Codec,
    pub size: u64,
    pub mtime: UnixMs,
    pub duration: Option<DurationMs>,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u8>,
    pub has_lrc: bool,
    pub tags: TagFacts,
    /// Every tag as written, when the scanner could read them (`file_tags`).
    pub raw_tags: Option<RawTagsJson>,
}

/// A file's raw tags as structured JSON (REFACTOR-base-schema.md §3.1) and their hash: a new
/// `file_tags` version is stored only when the hash differs from the last one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawTagsJson {
    pub json: String,
    pub hash: [u8; 32],
}

/// What the scanner needs to decide whether a file changed without reading it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileFingerprint {
    pub size: u64,
    pub mtime: UnixMs,
}

/// Library totals (status pages, scan logs, the real-data sanity check): visible entities and
/// present files only.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryCounts {
    pub artists: u64,
    pub releases: u64,
    pub recordings: u64,
    pub files: u64,
    /// Files per codec wire name, e.g. `("opus", 796)`.
    pub by_codec: Vec<(String, u64)>,
}

/// The display string of a tag credit (same rule as `ArtistCredit::display`).
pub(crate) fn credit_display(parts: &[TagArtist]) -> String {
    parts.iter().fold(String::new(), |mut out, p| {
        out.push_str(&p.name);
        out.push_str(&p.join);
        out
    })
}

/// A key component: the normalised text, or the lower-cased raw text when normalising leaves
/// nothing (a title made only of punctuation, like "!!!", must still have an identity).
fn key_part(s: &str) -> String {
    let n = normalise(s);
    if n.is_empty() { s.trim().to_lowercase() } else { n }
}

/// Separator between key parts: a control character no tag text contains.
const SEP: char = '\u{1f}';

/// A stream that names no album is filed as a single called like the song. That name is ours, so it
/// never finds the artist's album of the same name: an upload called "Thick As A Brick" (2:49) stood
/// on the owner's CD (2026-12-16).
pub(crate) fn release_key(t: &TagFacts) -> String {
    let lone = t.edition.album_from == AlbumFrom::Provider && t.edition.primary_type == Some(PrimaryType::Single);
    let end = if lone { format!("{SEP}single") } else { String::new() };
    format!("{}{SEP}{}{end}", key_part(&credit_display(&t.album_artists)), key_part(&t.album))
}

pub(crate) fn recording_key(t: &TagFacts) -> String {
    let pos = match (t.disc, t.track) {
        (_, None) => String::new(),
        (d, Some(n)) => format!("{}.{n}", d.unwrap_or(1)),
    };
    format!("{}{SEP}{}{SEP}{}{SEP}{pos}", release_key(t), key_part(&credit_display(&t.artists)), key_part(&t.title))
}

/// A new public id (REFACTOR-base-schema.md §1): UUIDv7, so ids sort by creation time.
pub(crate) fn public_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// The tags' country when it has a country code's shape.
pub(crate) fn country_code(e: &EditionFacts) -> Option<&str> {
    e.country.as_deref().filter(|c| c.len() == 2 && c.bytes().all(|b| b.is_ascii_uppercase()))
}

/// The canonical content of a credit: who, as what name, joined how. Equal keys are one credit.
fn credit_key(parts: &[TagArtist], artists: &[Id<Artist>]) -> String {
    let parts: Vec<(i64, &str, &str)> =
        parts.iter().zip(artists).map(|(p, a)| (a.raw(), p.name.as_str(), p.join.as_str())).collect();
    credit_key_of(&parts)
}

/// `artist_credit.key`: the parts (artist row, name as credited, join phrase) in order.
pub(crate) fn credit_key_of(parts: &[(i64, &str, &str)]) -> String {
    serde_json::to_string(parts).unwrap_or_default()
}

fn u64_to_i64(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

pub(crate) fn path_str(p: &LibPath) -> Result<&str> {
    p.as_path().to_str().ok_or_else(|| StoreError::Corrupt {
        table: "file",
        column: "path",
        value: p.as_path().to_string_lossy().into_owned(),
    })
}

impl WriteTx {
    /// Index one scanned file: resolve (or create) its artists, release, recording and track,
    /// then insert or update its `file` row and its whole-file `copy`. Records `Assets` for the
    /// recording (and for the previous recording, when re-tagging moved the file to another one).
    pub async fn upsert_local_file(&mut self, f: &NewLocalFile, scan: ScanId) -> Result<Id<Recording>> {
        if f.tags.artists.is_empty() || f.tags.album_artists.is_empty() {
            return Err(StoreError::Uncredited(format!("{:?}", f.path)));
        }
        // The owner's credit rules read the tags' credits first (MANUAL-EDITS.md).
        let read = self.read_credits(f).await?;
        let f: &NewLocalFile = &read;
        // A file belongs to the directory its scan walks (REFACTOR-library-dirs.md, trap 1).
        let dir = self.scan_dir(scan).await?;
        let Placed { release: rel, recording: rec, track } = match self.written_here(dir, f).await? {
            Some(placed) => placed,
            None => self.place_by_tags(dir, f).await?,
        };
        let recording = Id::from_raw(rec);

        let path = path_str(&f.path)?;
        let previous = sqlx::query_scalar!(
            r#"SELECT c.recording_id AS "rec!: i64" FROM copy c JOIN file f ON f.id = c.file_id
               WHERE f.dir_id = ? AND f.path = ? AND c.segment_start_ms IS NULL"#,
            dir,
            path
        )
        .fetch_optional(self.conn())
        .await?;
        let root = self.ensure_root(dir, &f.path).await?;
        let file = self.upsert_file(f, dir, root.map(|r| r.0), scan).await?;
        if let Some(raw) = &f.raw_tags {
            self.record_tags(file, raw).await?;
        }
        // By the path's shape, not the root's default: `Originals/Bandcamp` is a purchase. A copy
        // already there keeps its origin here; `settle_origins` reads its (new) path at the scan's end.
        let origin = Origin::infer(&f.path, f.codec);
        self.upsert_whole_file_copy(f, file, rec, track, origin).await?;
        self.own(rec, track).await?;
        self.set_composers(rec, &f.tags.composers).await?;
        self.put_file_claims(f, file, &Placed { release: rel, recording: rec, track }).await?;

        self.record(Change::Assets { recording });
        if let Some(prev) = previous.filter(|p| *p != rec) {
            self.record(Change::Assets { recording: Id::from_raw(prev) });
        }
        Ok(recording)
    }

    /// Where the file's tags (and what was done by hand since) put it, each part created if new.
    async fn place_by_tags(&mut self, dir: i64, f: &NewLocalFile) -> Result<Placed> {
        let path = path_str(&f.path)?;
        let release = self.resolve_release(&f.tags, Some((dir, path)), release_key(&f.tags)).await?;
        // The credit as printed on this track; a new recording takes it as its own.
        let artists = self.resolve_artists(&f.tags.artists, AliasSource::FileTag).await?;
        let credit = self.credit_for(&f.tags.artists, &artists).await?;
        let tagged = self.resolve_recording(&f.tags, credit, f.duration).await?;
        // A copy split off by hand stays on its own recording while its tags still say the old one.
        let recording = self.split_copy(dir, path, tagged).await?.unwrap_or(tagged);
        let track = match self.moved_track(dir, path, recording.raw()).await? {
            Some(track) => track,
            None => self.place_track(&f.tags, f.duration, release, recording, credit).await?,
        };
        let rel = release.raw();
        let on_it = sqlx::query_scalar!(
            r#"SELECT COUNT(*) AS "n!: i64" FROM track WHERE id = ? AND release_id = ?"#,
            track,
            rel
        )
        .fetch_one(self.conn())
        .await?;
        Ok(Placed { release: (on_it > 0).then_some(rel), recording: recording.raw(), track })
    }

    /// The recording this file's copy was split onto by hand (`Separate::Recording`), while the
    /// file's tags still resolve to the recording it was split from.
    async fn split_copy(&mut self, dir: i64, path: &str, tagged: Id<Recording>) -> Result<Option<Id<Recording>>> {
        let from = tagged.raw();
        let id = sqlx::query_scalar!(
            r#"SELECT r.id AS "id!: i64" FROM copy c
               JOIN file f ON f.id = c.file_id
               JOIN user_override o ON o.entity = 'copy' AND o.id = c.id AND o.field = 'recording'
               JOIN recording r ON r.id = json_extract(o.value, '$.recording')
               WHERE f.dir_id = ? AND f.path = ? AND c.segment_start_ms IS NULL
                 AND json_extract(o.value, '$.from') = ?"#,
            dir,
            path,
            from
        )
        .fetch_optional(self.conn())
        .await?;
        Ok(id.map(Id::from_raw))
    }

    /// The track this file's copy was moved to by hand (`Edit::MoveTrack`), while the file is
    /// still the same recording: the move is locked, so the tags don't put it back.
    async fn moved_track(&mut self, dir: i64, path: &str, recording: i64) -> Result<Option<i64>> {
        Ok(sqlx::query_scalar!(
            r#"SELECT c.track_id AS "id!: i64" FROM copy c
               JOIN file f ON f.id = c.file_id
               JOIN track t ON t.id = c.track_id
               JOIN user_override o ON o.entity = 'track' AND o.id = c.track_id AND o.field = 'release'
               WHERE f.dir_id = ? AND f.path = ? AND c.segment_start_ms IS NULL AND t.recording_id = ?"#,
            dir,
            path,
            recording
        )
        .fetch_optional(self.conn())
        .await?)
    }

    /// The track where the tags place it: on its disc of `release`, created if new.
    pub(crate) async fn place_track(
        &mut self,
        tags: &TagFacts,
        duration: Option<DurationMs>,
        release: Id<Release>,
        recording: Id<Recording>,
        credit: i64,
    ) -> Result<i64> {
        let medium = self.ensure_medium(release, tags).await?;
        let position = tags.track.map(i64::from);
        let number = tags.edition.number.clone().or_else(|| tags.track.map(|n| n.to_string()));
        let duration = duration.map(|d| u64_to_i64(d.0));
        let (rel, rec) = (release.raw(), recording.raw());
        let uuid = public_id();
        let added = sqlx::query!(
            "INSERT INTO track (uuid, release_id, medium_id, recording_id, position, number, title, credit_id, duration_ms)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (release_id, recording_id) DO UPDATE SET number = excluded.number, position = excluded.position, medium_id = excluded.medium_id
                WHERE track.position IS NULL AND track.number IS NULL AND excluded.number IS NOT NULL",
            uuid,
            rel,
            medium,
            rec,
            position,
            number,
            tags.title,
            credit,
            duration,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        if added > 0 {
            // The release's track list changed: clients showing it must refetch it (SYNC.md).
            self.record(Change::Release { id: release, op: Op::Upsert });
        }
        let new: Option<i64> =
            sqlx::query_scalar("SELECT id FROM track WHERE uuid = ?").bind(&uuid).fetch_optional(self.conn()).await?;
        if let Some(id) = new {
            return self.own_id("track", id).await;
        }
        Ok(sqlx::query_scalar!(
            r#"SELECT id AS "id!: i64" FROM track WHERE release_id = ? AND recording_id = ?"#,
            rel,
            rec
        )
        .fetch_one(self.conn())
        .await?)
    }

    /// The library root a path lives under (created on first sight) and its default provenance.
    pub(crate) async fn ensure_root(&mut self, lib: i64, path: &LibPath) -> Result<Option<(i64, Provenance)>> {
        let Some(dir) = path.root_dir() else { return Ok(None) };
        let found = sqlx::query!(
            r#"SELECT id AS "id!: i64", default_provenance AS "prov!: String" FROM library_root WHERE dir_id = ? AND path = ?"#,
            lib,
            dir
        )
        .fetch_optional(self.conn())
        .await?;
        if let Some(r) = found {
            let prov = Provenance::parse(&r.prov).ok_or(StoreError::Corrupt {
                table: "library_root",
                column: "default_provenance",
                value: r.prov,
            })?;
            return Ok(Some((r.id, prov)));
        }
        let prov = Provenance::default_for(dir);
        let p = prov.as_str();
        let id = sqlx::query_scalar!(
            r#"INSERT INTO library_root (dir_id, path, label, default_provenance) VALUES (?, ?, ?, ?) RETURNING id AS "id!: i64""#,
            lib,
            dir,
            dir,
            p
        )
        .fetch_one(self.conn())
        .await?;
        Ok(Some((id, prov)))
    }

    /// Insert or update the `file` row of a scanned audio file; marks it seen by this scan.
    async fn upsert_file(&mut self, f: &NewLocalFile, dir: i64, root: Option<i64>, scan: ScanId) -> Result<i64> {
        let path = path_str(&f.path)?;
        let kind = FileKind::Audio.as_str();
        let size = u64_to_i64(f.size);
        let (now, seen) = (self.now().0, scan.raw());
        let id = sqlx::query_scalar!(
            r#"INSERT INTO file (dir_id, root_id, path, kind, size, mtime_ms, seen_scan, scanned_at)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?)
               ON CONFLICT (dir_id, path) DO UPDATE SET
                  root_id = excluded.root_id, kind = excluded.kind, size = excluded.size,
                  mtime_ms = excluded.mtime_ms, seen_scan = excluded.seen_scan,
                  missing_since = NULL, scanned_at = excluded.scanned_at
               RETURNING id AS "id!: i64""#,
            dir,
            root,
            path,
            kind,
            size,
            f.mtime.0,
            seen,
            now
        )
        .fetch_one(self.conn())
        .await?;
        Ok(id)
    }

    /// Keep this version of a file's raw tags unless it equals the latest one: every version
    /// ever seen stays (the owner's choice), whoever changed the file.
    async fn record_tags(&mut self, file: i64, raw: &RawTagsJson) -> Result<()> {
        let hash = raw.hash.as_slice();
        let latest = sqlx::query_scalar!(
            r#"SELECT tags_hash AS "h!: Vec<u8>" FROM file_tags WHERE file_id = ? ORDER BY seen_at DESC LIMIT 1"#,
            file
        )
        .fetch_optional(self.conn())
        .await?;
        if latest.as_deref() == Some(hash) {
            return Ok(());
        }
        let now = self.now().0;
        sqlx::query!(
            "INSERT INTO file_tags (file_id, seen_at, tags_hash, tags) VALUES (?, ?, ?, ?)
             ON CONFLICT (file_id, seen_at) DO UPDATE SET tags_hash = excluded.tags_hash, tags = excluded.tags",
            file,
            now,
            hash,
            raw.json
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The copy that is a whole library file (not a segment of it): updated in place on a
    /// rescan, so its uuid survives a retag.
    async fn upsert_whole_file_copy(
        &mut self,
        f: &NewLocalFile,
        file: i64,
        recording: i64,
        track: i64,
        origin: Origin,
    ) -> Result<()> {
        let codec = f.codec.as_str();
        let duration = f.duration.map(|d| u64_to_i64(d.0));
        let bitrate = f.bitrate_kbps.map(i64::from);
        let rate = f.sample_rate.map(i64::from);
        let channels = f.channels.map(i64::from);
        // The album it was on has a song less, also when another file keeps the song there.
        let left: Option<i64> = sqlx::query_scalar(
            "SELECT t.release_id FROM copy c JOIN track t ON t.id = c.track_id
             WHERE c.file_id = ? AND c.segment_start_ms IS NULL AND c.track_id <> ?",
        )
        .bind(file)
        .bind(track)
        .fetch_optional(self.conn())
        .await?;
        if let Some(release) = left {
            self.record(Change::Release { id: Id::from_raw(release), op: Op::Upsert });
        }
        let updated = sqlx::query!(
            "UPDATE copy SET recording_id = ?, track_id = ?, codec = ?, duration_ms = ?, bitrate_kbps = ?,
                             sample_rate = ?, channels = ?, has_lrc = ?, status = 'present',
                             -- Other audio, so measure it again (as one that couldn't be read); a retag keeps the level.
                             loudness = CASE WHEN codec = ? AND duration_ms IS ? AND loudness <> 'null' THEN loudness END
             WHERE file_id = ? AND segment_start_ms IS NULL",
            recording,
            track,
            codec,
            duration,
            bitrate,
            rate,
            channels,
            f.has_lrc,
            codec,
            duration,
            file
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        if updated > 0 {
            return Ok(());
        }
        let (uuid, kind, now) = (public_id(), CopyKind::Local.as_str(), self.now().0);
        let (prov, service) = (origin.provenance.as_str(), origin.service.map(Service::as_str));
        sqlx::query!(
            "INSERT INTO copy (uuid, recording_id, track_id, kind, file_id, provenance, service, codec, duration_ms,
                               bitrate_kbps, sample_rate, channels, has_lrc, added_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            uuid,
            recording,
            track,
            kind,
            file,
            prov,
            service,
            codec,
            duration,
            bitrate,
            rate,
            channels,
            f.has_lrc,
            now
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Resolve every part of a tag credit to an artist, creating artists that don't exist yet.
    pub(crate) async fn resolve_artists(
        &mut self,
        parts: &[TagArtist],
        source: AliasSource,
    ) -> Result<Vec<Id<Artist>>> {
        let mut ids = Vec::with_capacity(parts.len());
        for p in parts {
            ids.push(self.resolve_artist(p, source).await?);
        }
        Ok(ids)
    }

    async fn resolve_artist(&mut self, a: &TagArtist, source: AliasSource) -> Result<Id<Artist>> {
        let mbid = a.mbid.map(|m| m.to_string());
        if let Some(m) = &mbid
            && let Some(id) = sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM artist WHERE mbid = ?"#, m)
                .fetch_optional(self.conn())
                .await?
        {
            self.insert_artist_alias(id, &a.name, source, false).await?;
            return Ok(Id::from_raw(id));
        }
        // An MBID kept by a merge (`merge.rs::keep_artist_mbid`): the artist it went into.
        if let Some(m) = &mbid
            && let Some(id) = sqlx::query_scalar!(
                r#"SELECT artist_id AS "id!: i64" FROM external_id
                   WHERE namespace = 'mb' AND value = ? AND artist_id IS NOT NULL ORDER BY id LIMIT 1"#,
                m
            )
            .fetch_optional(self.conn())
            .await?
        {
            self.insert_artist_alias(id, &a.name, source, false).await?;
            return Ok(Id::from_raw(id));
        }
        // Same name key, and no conflicting MBID: the same artist. (Two different artists sharing
        // a name are told apart by MusicBrainz later; tags alone can't.)
        let key = NameKey::artist(&a.name);
        let key = key.as_str();
        let by_name = sqlx::query_scalar!(
            r#"SELECT a.id AS "id!: i64" FROM artist a JOIN artist_alias al ON al.artist_id = a.id
               WHERE al.key = ? AND (a.mbid IS NULL OR ? IS NULL OR a.mbid = ?)
               ORDER BY a.id LIMIT 1"#,
            key,
            mbid,
            mbid
        )
        .fetch_optional(self.conn())
        .await?;
        if let Some(id) = by_name {
            if mbid.is_some() {
                sqlx::query!("UPDATE artist SET mbid = ? WHERE id = ? AND mbid IS NULL", mbid, id)
                    .execute(self.conn())
                    .await?;
                self.record(Change::Artist { id: Id::from_raw(id), op: Op::Upsert });
            }
            self.insert_artist_alias(id, &a.name, source, false).await?;
            return Ok(Id::from_raw(id));
        }
        let now = self.now().0;
        let uuid = public_id();
        let id = sqlx::query_scalar!(
            "INSERT INTO artist (uuid, mbid, created_at) VALUES (?, ?, ?) RETURNING id",
            uuid,
            mbid,
            now
        )
        .fetch_one(self.conn())
        .await?;
        let id = self.own_id("artist", id).await?;
        self.insert_artist_alias(id, &a.name, source, true).await?;
        self.record(Change::Artist { id: Id::from_raw(id), op: Op::Upsert });
        Ok(Id::from_raw(id))
    }

    /// The release these facts name, created if new. `place`: where the file lies, so one folder is
    /// one album ([`Self::release_in_folder`]); a stream lies nowhere. `key`: [`release_key`], but for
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
    async fn ensure_medium(&mut self, release: Id<Release>, t: &TagFacts) -> Result<i64> {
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

    pub(crate) async fn resolve_recording(
        &mut self,
        t: &TagFacts,
        credit: i64,
        duration: Option<DurationMs>,
    ) -> Result<Id<Recording>> {
        let mbid = t.recording_mbid.map(|m| m.to_string());
        let key = recording_key(t);
        let isrcs = serde_json::to_string(&t.isrcs.iter().map(Isrc::as_str).collect::<Vec<_>>()).unwrap_or_default();
        // MBID, then ISRC (one-way: the same ISRC is the same recording, unless MusicBrainz says
        // otherwise), then the tag key, including keys of recordings merged into another.
        let found = sqlx::query_scalar!(
            r#"SELECT id AS "id!: i64" FROM (
                 SELECT id, 0 AS rank FROM recording WHERE mbid = ?
                 UNION ALL
                 SELECT r.id, 1 FROM external_id e JOIN recording r ON r.id = e.recording_id
                  WHERE e.namespace = 'isrc' AND e.value IN (SELECT value FROM json_each(?))
                    AND (r.mbid IS NULL OR ? IS NULL OR r.mbid = ?)
                 UNION ALL
                 SELECT id, 2 FROM recording WHERE tag_key = ? AND (mbid IS NULL OR ? IS NULL OR mbid = ?)
                 UNION ALL
                 SELECT k.recording_id, 3 FROM recording_key k JOIN recording r ON r.id = k.recording_id
                  WHERE k.key = ? AND (r.mbid IS NULL OR ? IS NULL OR r.mbid = ?))
               ORDER BY rank, id LIMIT 1"#,
            mbid,
            isrcs,
            mbid,
            mbid,
            key,
            mbid,
            mbid,
            key,
            mbid,
            mbid
        )
        .fetch_optional(self.conn())
        .await?;
        let id = if let Some(id) = found {
            id
        } else {
            let now = self.now().0;
            let isrc = t.isrcs.first().map(Isrc::as_str);
            let dur = duration.map(|d| u64_to_i64(d.0));
            let version = Title::parse(&t.title).version().as_str();
            let uuid = public_id();
            let id = sqlx::query_scalar!(
                r#"INSERT INTO recording (uuid, mbid, credit_id, isrc, duration_ms, version, tag_key, created_at)
                   VALUES (?, ?, ?, ?, ?, ?, ?, ?) RETURNING id AS "id!: i64""#,
                uuid,
                mbid,
                credit,
                isrc,
                dur,
                version,
                key,
                now
            )
            .fetch_one(self.conn())
            .await?;
            let id = self.own_id("recording", id).await?;
            let source = t.edition.album_from.name_source().as_str();
            let title_key = chorus_domain::matching::title_key(&t.title);
            sqlx::query!(
                "INSERT OR IGNORE INTO recording_alias (recording_id, text, source, is_primary, title_key)
                 VALUES (?, ?, ?, 1, ?)",
                id,
                t.title,
                source,
                title_key
            )
            .execute(self.conn())
            .await?;
            self.record(Change::Recording { id: Id::from_raw(id), op: Op::Upsert });
            id
        };
        self.add_recording_ids(id, mbid.as_deref(), &t.isrcs).await?;
        Ok(Id::from_raw(id))
    }

    /// The file's identifiers become evidence on its recording (`external_id`, REFACTOR §5.6).
    async fn add_recording_ids(&mut self, id: i64, mbid: Option<&str>, isrcs: &[Isrc]) -> Result<()> {
        let src = "file_tag";
        for isrc in isrcs {
            let v = isrc.as_str();
            sqlx::query!(
                "INSERT OR IGNORE INTO external_id (namespace, value, source, recording_id) VALUES ('isrc', ?, ?, ?)",
                v,
                src,
                id
            )
            .execute(self.conn())
            .await?;
        }
        if let Some(m) = mbid {
            sqlx::query!(
                "INSERT OR IGNORE INTO external_id (namespace, value, source, recording_id) VALUES ('mb', ?, ?, ?)",
                m,
                src,
                id
            )
            .execute(self.conn())
            .await?;
        }
        Ok(())
    }

    /// The one place an artist alias is written: its name key and sort key are computed here. A new
    /// artist's first name is primary; another spelling of a known one is not (`Aliases::add`'s
    /// precedence rule decides promotions when a better source arrives, in M4).
    pub(crate) async fn insert_artist_alias(
        &mut self,
        id: i64,
        text: &str,
        source: AliasSource,
        primary: bool,
    ) -> Result<()> {
        let src = source.as_str();
        let key = NameKey::artist(text);
        let key = key.as_str();
        let sort = sort_key(text, KeyKind::Artist);
        let kind = AliasKind::Name.as_str();
        sqlx::query!(
            "INSERT OR IGNORE INTO artist_alias (artist_id, text, key, sort_key, kind, source, is_primary)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
            id,
            text,
            key,
            sort,
            kind,
            src,
            primary
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The shared credit row for these parts, created on first use (one row per distinct credit).
    pub(crate) async fn credit_for(&mut self, parts: &[TagArtist], artists: &[Id<Artist>]) -> Result<i64> {
        let key = credit_key(parts, artists);
        if let Some(id) = sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM artist_credit WHERE key = ?"#, key)
            .fetch_optional(self.conn())
            .await?
        {
            return Ok(id);
        }
        let uuid = public_id();
        let id = sqlx::query_scalar!("INSERT INTO artist_credit (uuid, key) VALUES (?, ?) RETURNING id", uuid, key)
            .fetch_one(self.conn())
            .await?;
        for (pos, (p, a)) in parts.iter().zip(artists).enumerate() {
            let pos = i64::try_from(pos).unwrap_or(i64::MAX);
            let artist = a.raw();
            sqlx::query!(
                "INSERT INTO artist_credit_part (credit_id, position, artist_id, credited_as, join_phrase) VALUES (?, ?, ?, ?, ?)",
                id,
                pos,
                artist,
                p.name,
                p.join
            )
            .execute(self.conn())
            .await?;
        }
        Ok(id)
    }

    /// After a scan (or any change to copies, or a song hidden): bring the library's shape in
    /// line with its copies.
    ///
    /// 1. Tracks without any copy (a retag moved the file elsewhere) are deleted.
    /// 2. `owned` says what the library's lists name: a recording with a file here, a release with
    ///    such a track, an artist credited on such a release. What lost its last file stays, with
    ///    its listens, likes and page (DISCOVERY.md §Reachable, owned, hidden).
    /// 3. `hidden` is a person's choice about a song. A release whose every song is hidden is hidden,
    ///    and an artist whose every release is.
    /// 4. Rows that are both empty and unreferenced (no track, no copy, no listen link, no like;
    ///    for recordings also no play, playlist entry, rating, exclusion, copy preference or
    ///    curator override; no credit for artists) are deleted: leftovers of old tags, not music
    ///    anyone touched. Deleting one a user touched would unlink or drop their data.
    ///
    /// Returns the number of rows deleted, newly hidden or no longer owned.
    pub async fn settle_library(&mut self) -> Result<u64> {
        let touched = sqlx::query_scalar!(
            r#"DELETE FROM track WHERE NOT EXISTS (SELECT 1 FROM copy c WHERE c.track_id = track.id)
               RETURNING release_id AS "release!: i64""#
        )
        .fetch_all(self.conn())
        .await?;
        let mut n = touched.len() as u64;

        let recordings = sqlx::query_scalar!(
            r#"DELETE FROM recording
               WHERE NOT EXISTS (SELECT 1 FROM track t WHERE t.recording_id = recording.id)
                 AND NOT EXISTS (SELECT 1 FROM copy c WHERE c.recording_id = recording.id)
                 AND NOT EXISTS (SELECT 1 FROM listen_link l WHERE l.recording_id = recording.id)
                 AND NOT EXISTS (SELECT 1 FROM liked k WHERE k.recording_id = recording.id)
                 AND NOT EXISTS (SELECT 1 FROM play p WHERE p.recording_id = recording.id)
                 AND NOT EXISTS (SELECT 1 FROM playlist_entry e WHERE e.recording_id = recording.id)
                 AND NOT EXISTS (SELECT 1 FROM rating r WHERE r.recording_id = recording.id)
                 AND NOT EXISTS (SELECT 1 FROM exclusion x WHERE x.recording_id = recording.id)
                 AND NOT EXISTS (SELECT 1 FROM copy_preference q WHERE q.recording_id = recording.id)
                 AND NOT EXISTS (SELECT 1 FROM guest_song g WHERE g.recording_id = recording.id)
                 AND NOT EXISTS (SELECT 1 FROM user_override o WHERE o.entity = 'recording' AND o.id = recording.id)
               RETURNING id AS "id!: i64""#
        )
        .fetch_all(self.conn())
        .await?;
        let flipped = sqlx::query!(
            r#"UPDATE recording SET owned = 1 - owned
               WHERE owned <> EXISTS (SELECT 1 FROM copy c WHERE c.recording_id = recording.id AND c.kind = 'local' AND c.status = 'present')
               RETURNING id AS "id!: i64", owned AS "owned!: bool""#
        )
        .fetch_all(self.conn())
        .await?;
        for id in &recordings {
            self.record(Change::Recording { id: Id::from_raw(*id), op: Op::Delete });
        }
        for r in &flipped {
            self.record(Change::Recording { id: Id::from_raw(r.id), op: Op::Upsert });
        }
        n += (recordings.len() + flipped.iter().filter(|r| !r.owned).count()) as u64;

        let songs: Vec<i64> = flipped.iter().map(|r| r.id).collect();
        let mut changed: BTreeSet<i64> = touched.into_iter().collect();
        changed.extend(self.releases_of(&songs).await?);
        n += self.settle_releases(changed).await?;
        n += self.settle_groups().await?;
        n += self.settle_artists().await?;
        Ok(n)
    }

    /// Releases without a track go, but for one whose last track was moved out by hand: it stays, hidden,
    /// for the undo to put the track back. The rest are hidden and owned as their tracks say. `changed`:
    /// those whose tracks or songs changed, which clients refetch unless gone for them.
    async fn settle_releases(&mut self, mut changed: BTreeSet<i64>) -> Result<u64> {
        let releases = sqlx::query_scalar!(
            r#"DELETE FROM release WHERE NOT EXISTS (SELECT 1 FROM track t WHERE t.release_id = release.id)
                 AND NOT EXISTS (SELECT 1 FROM event e WHERE e.kind = 'set_override' AND e.undone_by IS NULL
                                   AND json_extract(e.payload, '$.releases[0]') = release.id)
               RETURNING id AS "id!: i64""#
        )
        .fetch_all(self.conn())
        .await?;
        let rel_hidden = sqlx::query!(
            r#"UPDATE release SET hidden = 1 - hidden
               WHERE hidden = EXISTS (SELECT 1 FROM track t JOIN recording r ON r.id = t.recording_id
                                      WHERE t.release_id = release.id AND r.hidden = 0)
               RETURNING id AS "id!: i64", hidden AS "hidden!: bool""#
        )
        .fetch_all(self.conn())
        .await?;
        // A hidden song alone doesn't keep its album in the lists.
        let rel_owned = sqlx::query!(
            r#"UPDATE release SET owned = 1 - owned
               WHERE owned <> EXISTS (SELECT 1 FROM track t JOIN copy c ON c.track_id = t.id JOIN recording r ON r.id = t.recording_id
                                      WHERE t.release_id = release.id AND c.kind = 'local' AND c.status = 'present'
                                        AND (r.hidden = 0 OR release.hidden = 1))
               RETURNING id AS "id!: i64", owned AS "owned!: bool""#
        )
        .fetch_all(self.conn())
        .await?;
        let newly: Vec<i64> = rel_hidden.iter().filter(|r| r.hidden).map(|r| r.id).collect();
        for id in releases.iter().chain(&newly) {
            self.record(Change::Release { id: Id::from_raw(*id), op: Op::Delete });
        }
        let gone: BTreeSet<i64> = releases.iter().chain(&newly).copied().collect();
        changed.extend(rel_hidden.iter().map(|r| r.id));
        changed.extend(rel_owned.iter().map(|r| r.id));
        for id in changed.into_iter().filter(|id| !gone.contains(id)) {
            self.record(Change::Release { id: Id::from_raw(id), op: Op::Upsert });
        }
        Ok((releases.len() + newly.len() + rel_owned.iter().filter(|r| !r.owned).count()) as u64)
    }

    /// Media left without tracks and groups left without releases go; every unpinned group with
    /// a choice gets its default edition: not hidden, then owned, owned lossless, then most present copies, then
    /// most tracks (REFACTOR-base-schema.md §5.5). Groups with one release skip the ranking.
    /// A default that changes is a sync change of the group's editions (mirrors hold the page).
    async fn settle_groups(&mut self) -> Result<u64> {
        let media =
            sqlx::query!("DELETE FROM medium WHERE NOT EXISTS (SELECT 1 FROM track t WHERE t.medium_id = medium.id)")
                .execute(self.conn())
                .await?
                .rows_affected();
        // What people marked such an album with goes with it, and their devices hear so.
        let empty: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM release_group WHERE NOT EXISTS (SELECT 1 FROM release r WHERE r.release_group_id = release_group.id)",
        )
        .fetch_all(self.conn())
        .await?;
        for group in empty {
            self.record_marks(MergeKind::ReleaseGroup, group).await?;
        }
        let groups = sqlx::query!(
            "DELETE FROM release_group WHERE NOT EXISTS (SELECT 1 FROM release r WHERE r.release_group_id = release_group.id)"
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        // Merging an edition into another album's left the album it came from showing that one (until 0.0.15).
        sqlx::query(
            "UPDATE release_group SET default_release_id = NULL, default_pinned = 0
             WHERE (SELECT r.release_group_id FROM release r WHERE r.id = default_release_id) <> id",
        )
        .execute(self.conn())
        .await?;
        let before: std::collections::HashMap<i64, Option<i64>> =
            sqlx::query!(r#"SELECT id AS "id!: i64", default_release_id AS "pick?: i64" FROM release_group"#)
                .fetch_all(self.conn())
                .await?
                .into_iter()
                .map(|r| (r.id, r.pick))
                .collect();
        sqlx::query!(
            "UPDATE release_group SET default_release_id = (
                 SELECT r.id FROM release r WHERE r.release_group_id = release_group.id
                 ORDER BY r.hidden, r.owned DESC,
                          EXISTS (SELECT 1 FROM track t JOIN copy c ON c.track_id = t.id
                                  WHERE t.release_id = r.id AND c.kind = 'local' AND c.status = 'present' AND c.lossless = 1) DESC,
                          (SELECT COUNT(*) FROM track t JOIN copy c ON c.track_id = t.id
                           WHERE t.release_id = r.id AND c.status = 'present') DESC,
                          (SELECT COUNT(*) FROM track t WHERE t.release_id = r.id) DESC,
                          r.id
                 LIMIT 1)
             WHERE default_pinned = 0
               AND (default_release_id IS NULL
                    OR (SELECT COUNT(*) FROM release r WHERE r.release_group_id = release_group.id) > 1)"
        )
        .execute(self.conn())
        .await?;
        // A new default changes the album page: clients see an album through its editions.
        let after = sqlx::query!(
            r#"SELECT g.id AS "group!: i64", g.default_release_id AS "pick?: i64", r.id AS "release!: i64"
               FROM release_group g JOIN release r ON r.release_group_id = g.id"#
        )
        .fetch_all(self.conn())
        .await?;
        for row in after.into_iter().filter(|r| before.get(&r.group).is_none_or(|b| *b != r.pick)) {
            self.record(Change::Release { id: Id::from_raw(row.release), op: Op::Upsert });
        }
        Ok(media + groups)
    }

    /// `settle_library`'s last step: unused credits and unreferenced artists deleted, the rest
    /// hidden or shown.
    async fn settle_artists(&mut self) -> Result<u64> {
        // Credits nothing uses any more go first, so their artists count as uncredited.
        sqlx::query!(
            "DELETE FROM artist_credit WHERE NOT EXISTS (SELECT 1 FROM release r WHERE r.credit_id = artist_credit.id)
                                         AND NOT EXISTS (SELECT 1 FROM recording r WHERE r.credit_id = artist_credit.id)
                                         AND NOT EXISTS (SELECT 1 FROM track t WHERE t.credit_id = artist_credit.id)
                                         AND NOT EXISTS (SELECT 1 FROM release_group g WHERE g.credit_id = artist_credit.id)"
        )
        .execute(self.conn())
        .await?;
        // Uncredited artists go, unless a user starred, rated, excluded or set a copy rule for them: those stay,
        // hidden (REFACTOR-base-schema.md §2.6), so the user's marks survive a retag.
        let artists = sqlx::query_scalar!(
            r#"DELETE FROM artist WHERE NOT EXISTS (SELECT 1 FROM artist_credit_part p WHERE p.artist_id = artist.id)
                                    AND NOT EXISTS (SELECT 1 FROM credit_role c WHERE c.artist_id = artist.id)
                                    AND NOT EXISTS (SELECT 1 FROM star s WHERE s.artist_id = artist.id)
                                    AND NOT EXISTS (SELECT 1 FROM rating r WHERE r.artist_id = artist.id)
                                    AND NOT EXISTS (SELECT 1 FROM exclusion x WHERE x.artist_id = artist.id)
                                    AND NOT EXISTS (SELECT 1 FROM copy_rule q WHERE q.artist_id = artist.id)
               RETURNING id AS "id!: i64""#
        )
        .fetch_all(self.conn())
        .await?;
        let hidden = sqlx::query!(
            r#"UPDATE artist SET hidden = 1 - hidden
               WHERE hidden <> ifnull((SELECT min(r.hidden) FROM artist_credit_part p JOIN release r ON r.credit_id = p.credit_id
                                       WHERE p.artist_id = artist.id), 0)
               RETURNING id AS "id!: i64", hidden AS "hidden!: bool""#
        )
        .fetch_all(self.conn())
        .await?;
        let owned = sqlx::query!(
            r#"UPDATE artist SET owned = 1 - owned
               WHERE owned <> EXISTS (SELECT 1 FROM artist_credit_part p JOIN release r ON r.credit_id = p.credit_id
                                      WHERE p.artist_id = artist.id AND r.owned = 1 AND (r.hidden = 0 OR artist.hidden = 1))
               RETURNING id AS "id!: i64", owned AS "owned!: bool""#
        )
        .fetch_all(self.conn())
        .await?;
        let newly: BTreeSet<i64> = hidden.iter().filter(|a| a.hidden).map(|a| a.id).collect();
        for id in artists.iter().chain(&newly) {
            self.record(Change::Artist { id: Id::from_raw(*id), op: Op::Delete });
        }
        let changed = hidden.iter().map(|a| a.id).chain(owned.iter().map(|a| a.id));
        for id in changed.filter(|id| !newly.contains(id)) {
            self.record(Change::Artist { id: Id::from_raw(id), op: Op::Upsert });
        }
        Ok((artists.len() + newly.len() + owned.iter().filter(|a| !a.owned).count()) as u64)
    }

    /// A file of this track is here: it, its album and the album's artists are the library's.
    /// [`Self::settle_library`] takes it back.
    pub(crate) async fn own(&mut self, recording: i64, track: i64) -> Result<()> {
        let songs = sqlx::query_scalar!(
            r#"UPDATE recording SET owned = 1 WHERE id = ? AND owned = 0 RETURNING id AS "id!: i64""#,
            recording
        )
        .fetch_all(self.conn())
        .await?;
        let releases = sqlx::query_scalar!(
            r#"UPDATE release SET owned = 1 WHERE owned = 0 AND id = (SELECT release_id FROM track WHERE id = ?)
               RETURNING id AS "id!: i64""#,
            track
        )
        .fetch_all(self.conn())
        .await?;
        let artists = sqlx::query_scalar!(
            r#"UPDATE artist SET owned = 1 WHERE owned = 0 AND id IN (
                 SELECT p.artist_id FROM track t JOIN release r ON r.id = t.release_id
                 JOIN artist_credit_part p ON p.credit_id = r.credit_id WHERE t.id = ?)
               RETURNING id AS "id!: i64""#,
            track
        )
        .fetch_all(self.conn())
        .await?;
        for id in songs {
            self.record(Change::Recording { id: Id::from_raw(id), op: Op::Upsert });
        }
        for id in releases {
            self.record(Change::Release { id: Id::from_raw(id), op: Op::Upsert });
        }
        for id in artists {
            self.record(Change::Artist { id: Id::from_raw(id), op: Op::Upsert });
        }
        Ok(())
    }

    /// The releases these recordings appear on.
    pub(crate) async fn releases_of(&mut self, recordings: &[i64]) -> Result<Vec<i64>> {
        if recordings.is_empty() {
            return Ok(Vec::new());
        }
        let list = crate::browse::id_list(recordings)?;
        Ok(sqlx::query_scalar!(
            r#"SELECT DISTINCT release_id AS "id!: i64" FROM track WHERE recording_id IN (SELECT value FROM json_each(?))"#,
            list
        )
        .fetch_all(self.conn())
        .await?)
    }
}

impl Store {
    /// Every indexed file of a directory: its size and mtime, keyed by its path in that
    /// directory (the scanner's fast path). At 100k files this is ~10 MB, read once per scan.
    pub async fn fingerprints(&self, dir: chorus_domain::id::LibraryDirId) -> Result<HashMap<String, FileFingerprint>> {
        let d = dir.raw();
        let rows = sqlx::query!(r#"SELECT path, size, mtime_ms FROM file WHERE dir_id = ?"#, d)
            .fetch_all(self.reader())
            .await?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let fp = FileFingerprint { size: u64::try_from(r.size).unwrap_or(0), mtime: UnixMs(r.mtime_ms) };
                (r.path, fp)
            })
            .collect())
    }

    /// Library totals.
    pub async fn counts(&self) -> Result<LibraryCounts> {
        let r = sqlx::query!(
            r#"SELECT (SELECT COUNT(*) FROM artist WHERE hidden = 0 AND owned = 1) AS "artists!: i64",
                      (SELECT COUNT(*) FROM release WHERE hidden = 0 AND owned = 1) AS "releases!: i64",
                      (SELECT COUNT(*) FROM recording WHERE hidden = 0 AND owned = 1) AS "recordings!: i64",
                      (SELECT COUNT(*) FROM file WHERE kind = 'audio' AND missing_since IS NULL) AS "files!: i64""#
        )
        .fetch_one(self.reader())
        .await?;
        let by_codec = sqlx::query!(
            r#"SELECT codec, COUNT(*) AS "n!: i64" FROM copy WHERE kind = 'local' AND status = 'present' GROUP BY codec ORDER BY COUNT(*) DESC, codec"#
        )
        .fetch_all(self.reader())
        .await?;
        let mut out = Vec::with_capacity(by_codec.len());
        for row in by_codec {
            // Validate on the way out: a codec the domain doesn't know is corruption.
            if Codec::parse(&row.codec).is_none() {
                return Err(StoreError::Corrupt { table: "copy", column: "codec", value: row.codec });
            }
            out.push((row.codec, u64::try_from(row.n).unwrap_or(0)));
        }
        let c = |v: i64| u64::try_from(v).unwrap_or(0);
        Ok(LibraryCounts {
            artists: c(r.artists),
            releases: c(r.releases),
            recordings: c(r.recordings),
            files: c(r.files),
            by_codec: out,
        })
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::testutil::{artist, file, store};

    /// Browse lists rely on every release having a first credit, so a file without one is
    /// refused loudly, never stored half-credited.
    #[tokio::test]
    async fn files_crediting_no_artist_are_refused() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let mut f = file("Sync/x/y/01.opus", "Song", 1, Codec::Opus);
        f.tags.album_artists.clear();
        assert!(matches!(tx.upsert_local_file(&f, scan).await, Err(StoreError::Uncredited(_))));
    }

    fn by(path: &str, album: &str, who: &str) -> NewLocalFile {
        let mut f = file(path, "Song", 1, Codec::Opus);
        f.tags.album = album.into();
        f.tags.artists = vec![artist(who)];
        f.tags.album_artists = vec![artist(who)];
        f
    }

    /// The owner's library spells King Gizzard four ways; one name key makes them one artist.
    #[tokio::test]
    async fn spellings_with_one_name_key_are_one_artist() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        for (i, name) in [
            "King Gizzard & The Lizard Wizard",
            "King Gizzard And The Lizard Wizard",
            "King Gizzard and the Lizard Wizard",
            "KING GIZZARD & THE LIZARD WIZARD",
        ]
        .iter()
        .enumerate()
        {
            tx.upsert_local_file(&by(&format!("Sync/k/{i}.opus"), &format!("Album {i}"), name), scan).await.unwrap();
        }
        tx.commit().await.unwrap();
        assert_eq!(store.counts().await.unwrap().artists, 1);
        // Every spelling is kept as an alias, so search still finds each one as written.
        let n = sqlx::query_scalar!(r#"SELECT COUNT(*) AS "n!: i64" FROM artist_alias"#)
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert_eq!(n, 4);
    }

    /// Every version of a file's raw tags is kept, but a rescan with the same tags adds nothing.
    #[tokio::test]
    async fn raw_tag_versions_are_kept_once_each() {
        let (store, _dir) = store().await;
        let mut f = file("Sync/t/1.opus", "One", 1, Codec::Opus);
        let raw = |j: &str| RawTagsJson { json: j.into(), hash: fake_hash(j) };
        for j in [r#"{"v":1}"#, r#"{"v":1}"#, r#"{"v":2}"#] {
            f.raw_tags = Some(raw(j));
            crate::testutil::add_file(&store, &f).await;
            // Distinct `seen_at` per version (the store's clock is the wall clock).
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
        let versions = sqlx::query_scalar!(r#"SELECT tags AS "t!: String" FROM file_tags ORDER BY seen_at"#)
            .fetch_all(store.reader())
            .await
            .unwrap();
        assert_eq!(versions, [r#"{"v":1}"#, r#"{"v":2}"#]);
    }

    /// A stand-in content hash for tests (the store only compares hashes).
    fn fake_hash(s: &str) -> [u8; 32] {
        let mut h = [0u8; 32];
        for (i, b) in s.bytes().enumerate() {
            h[i % 32] ^= b;
        }
        h
    }

    /// The artist list sorts by the sort key: no case, no accents, no leading "The".
    #[tokio::test]
    async fn the_artist_list_ignores_articles_case_and_accents() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        for (i, name) in
            ["Cocteau Twins", "The Beatles", "Ólafur Arnalds", "aphex twin", "Nick Drake"].iter().enumerate()
        {
            tx.upsert_local_file(&by(&format!("Sync/s/{i}.opus"), &format!("A{i}"), name), scan).await.unwrap();
        }
        tx.commit().await.unwrap();
        let names: Vec<String> = store.artists().await.unwrap().into_iter().map(|a| a.name).collect();
        assert_eq!(names, ["aphex twin", "The Beatles", "Cocteau Twins", "Nick Drake", "Ólafur Arnalds"]);
    }

    /// Every new entity gets a distinct public id.
    #[tokio::test]
    async fn new_entities_get_public_uuids() {
        let (store, _dir) = store().await;
        crate::testutil::add_file(&store, &file("Sync/u/1.opus", "One", 1, Codec::Opus)).await;
        crate::testutil::add_file(&store, &file("Sync/u/2.opus", "Two", 2, Codec::Opus)).await;
        let uuids = sqlx::query_scalar!(
            r#"SELECT uuid AS "u!: String" FROM artist UNION ALL SELECT uuid FROM release
               UNION ALL SELECT uuid FROM recording UNION ALL SELECT uuid FROM track"#
        )
        .fetch_all(store.reader())
        .await
        .unwrap();
        assert_eq!(uuids.len(), 1 + 1 + 2 + 2);
        let distinct: std::collections::HashSet<_> = uuids.iter().collect();
        assert_eq!(distinct.len(), uuids.len());
        assert!(uuids.iter().all(|u| uuid::Uuid::parse_str(u).is_ok_and(|u| u.get_version_num() == 7)));
    }

    #[tokio::test]
    async fn two_copies_of_one_album_share_recordings() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let a = tx
            .upsert_local_file(&file("Sync/YT/Burial/Untrue/02.opus", "Archangel", 2, Codec::Opus), scan)
            .await
            .unwrap();
        let b = tx
            .upsert_local_file(&file("Sync/Spotify/Burial/Untrue/02.ogg", "Archangel", 2, Codec::Vorbis), scan)
            .await
            .unwrap();
        // Same title on another track number: a different recording ("Untitled" ×3 must not merge).
        let c = tx
            .upsert_local_file(&file("Sync/YT/Burial/Untrue/03.opus", "Archangel", 3, Codec::Opus), scan)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(a, b);
        assert_ne!(a, c);
        let n = store.counts().await.unwrap();
        assert_eq!((n.artists, n.releases, n.recordings, n.files), (1, 1, 2, 3));
        assert_eq!(n.by_codec, vec![("opus".into(), 2), ("vorbis".into(), 1)]);
    }

    /// The homeserver folders of session 006: one album whose files disagree on a leading "[1985] "
    /// or "Album Artist - " is one release titled by the clean form; two volumes in one folder
    /// stay apart.
    #[tokio::test]
    async fn one_folder_one_album_despite_a_prefix() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let mut put = async |path: &str, album: &str, who: &str, n: u32| {
            let mut f = by(path, album, who);
            f.tags.title = format!("Song {n}");
            f.tags.track = Some(n);
            tx.upsert_local_file(&f, scan).await.unwrap();
        };
        let bob = "Originals/Downloads/Bob James - Live At Montreux";
        put(&format!("{bob}/1.opus"), "Bob James - Live At Montreux", "Bob James", 1).await;
        put(&format!("{bob}/2.opus"), "Live at Montreux", "Bob James", 2).await;
        put(&format!("{bob}/3.opus"), "Bob James - Live At Montreux", "Bob James", 3).await;
        let jl = "SORT/Downloads/Jordan Lake Sessions 2";
        put(&format!("{jl}/1.opus"), "The Jordan Lake Sessions: Volumes 1 and 2", "Chris Thile", 1).await;
        put(&format!("{jl}/2.opus"), "The Jordan Lake Sessions: Volumes 3 and 4", "Chris Thile", 2).await;
        put("A/Pepe Romero/[1985] Sones/1.opus", "[1985] Sones", "Pepe Romero", 1).await;
        put("A/Pepe Romero/[1985] Sones/2.opus", "Sones", "Pepe Romero", 2).await;
        tx.commit().await.unwrap();

        let titles: Vec<String> =
            sqlx::query_scalar("SELECT text FROM release_alias WHERE is_primary = 1 ORDER BY release_id")
                .fetch_all(store.reader())
                .await
                .unwrap();
        assert_eq!(
            titles,
            [
                "Live at Montreux",
                "The Jordan Lake Sessions: Volumes 1 and 2",
                "The Jordan Lake Sessions: Volumes 3 and 4",
                "Sones",
            ]
        );
        let bob_aliases: i64 = sqlx::query_scalar("SELECT count(*) FROM release_alias WHERE release_id = 1")
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert_eq!(bob_aliases, 2, "the prefixed title stays searchable");
    }

    #[tokio::test]
    async fn rescanning_a_file_updates_in_place_and_logs_both_recordings() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let first = tx.upsert_local_file(&file("Sync/x.opus", "Old title", 1, Codec::Opus), scan).await.unwrap();
        tx.commit().await.unwrap();
        let mut tx = store.write().await.unwrap();
        let second = tx.upsert_local_file(&file("Sync/x.opus", "New title", 1, Codec::Opus), scan).await.unwrap();
        // New recording + its track in the release + Assets for it + Assets for the old one.
        assert_eq!(tx.pending_changes(), 4);
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();
        assert_ne!(first, second);
        let n = store.counts().await.unwrap();
        assert_eq!((n.recordings, n.files), (1, 1));
    }

    /// The release's changes, after `since`, that a client syncing as `user` sees.
    async fn release_changes(store: &Store, user: Id<chorus_domain::entity::User>, since: i64) -> Vec<Change> {
        let all = store.changes_since(user, since, 1000).await.unwrap();
        all.into_iter().map(|c| c.change).filter(|c| matches!(c, Change::Release { .. })).collect()
    }

    /// A client showing an album must learn that a track joined or left it, also when the
    /// release itself already existed and survives (found by client-core's sync, M3).
    #[tokio::test]
    async fn a_surviving_release_whose_track_list_changes_is_logged() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        let first = file("Sync/a/01.opus", "One", 1, Codec::Opus);
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.upsert_local_file(&first, scan).await.unwrap();
        tx.commit().await.unwrap();
        let release: i64 = sqlx::query_scalar("SELECT id FROM release").fetch_one(store.reader()).await.unwrap();
        let release = Id::from_raw(release);
        let upsert = Change::Release { id: release, op: Op::Upsert };

        // A second track joins the existing release.
        let before = *store.subscribe().borrow();
        let mut tx = store.write().await.unwrap();
        tx.upsert_local_file(&file("Sync/a/02.opus", "Two", 2, Codec::Opus), scan).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(release_changes(&store, user, before).await, vec![upsert]);

        // Rescanning an unchanged file logs nothing for the release.
        let before = *store.subscribe().borrow();
        let mut tx = store.write().await.unwrap();
        tx.upsert_local_file(&first, scan).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(release_changes(&store, user, before).await, vec![]);

        // A second file of a song is tagged as another album's: the song stays, by its first file.
        let twin = |album: &str, mtime| {
            let mut twin = file("Sync/a/02 (2).opus", "Two", 2, Codec::Opus);
            twin.tags.album = album.to_owned();
            twin.mtime = UnixMs(mtime);
            twin
        };
        let mut tx = store.write().await.unwrap();
        tx.upsert_local_file(&twin(&first.tags.album, 1), scan).await.unwrap();
        tx.commit().await.unwrap();
        let before = *store.subscribe().borrow();
        let mut tx = store.write().await.unwrap();
        tx.upsert_local_file(&twin("Elsewhere", 2), scan).await.unwrap();
        tx.commit().await.unwrap();
        assert!(release_changes(&store, user, before).await.contains(&upsert), "one file less");
        let mut tx = store.write().await.unwrap();
        sqlx::query("DELETE FROM file WHERE path LIKE '%(2).opus'").execute(tx.conn()).await.unwrap();
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();

        // The second file disappears: its track is pruned, the release survives and is logged.
        let before = *store.subscribe().borrow();
        let rescan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.upsert_local_file(&first, rescan).await.unwrap();
        tx.mark_missing(rescan).await.unwrap();
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(release_changes(&store, user, before).await, vec![upsert]);

        // The last file goes: only the delete.
        let before = *store.subscribe().borrow();
        let empty = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.mark_missing(empty).await.unwrap();
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(release_changes(&store, user, before).await, vec![Change::Release { id: release, op: Op::Upsert }]);
    }

    /// A file that vanishes and comes back (an unplugged drive) keeps its recording: same id, out
    /// of the lists while gone, listed again after, never hidden and with nothing deleted between.
    #[tokio::test]
    async fn a_vanished_file_leaves_the_lists_until_it_returns() {
        let (store, _dir) = store().await;
        let f = file("Sync/a/01.opus", "One", 1, Codec::Opus);
        let (rec, _) = crate::testutil::add_file(&store, &f).await;
        let scan_settle = |seen: bool| {
            let (store, f) = (&store, &f);
            async move {
                let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
                let mut tx = store.write().await.unwrap();
                if seen {
                    tx.upsert_local_file(f, scan).await.unwrap();
                }
                tx.mark_missing(scan).await.unwrap();
                tx.settle_library().await.unwrap();
                tx.commit().await.unwrap();
            }
        };
        scan_settle(false).await;
        let n = store.counts().await.unwrap();
        assert_eq!((n.artists, n.releases, n.recordings, n.files), (0, 0, 0, 0));
        assert_eq!(store.albums_after(0, 10).await.unwrap().items.len(), 0);
        let raw = rec.raw();
        let flags: (i64, i64) = sqlx::query_as("SELECT hidden, owned FROM recording WHERE id = ?")
            .bind(raw)
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert_eq!(flags, (0, 0));

        scan_settle(true).await;
        let n = store.counts().await.unwrap();
        assert_eq!((n.artists, n.releases, n.recordings, n.files), (1, 1, 1, 1));
        let (again, _) = crate::testutil::add_file(&store, &f).await;
        assert_eq!(again, rec);
    }

    #[tokio::test]
    async fn artist_names_match_case_insensitively() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.upsert_local_file(&file("Sync/a.opus", "A", 1, Codec::Opus), scan).await.unwrap();
        let mut other = file("Sync/b.opus", "B", 1, Codec::Opus);
        other.tags.album = "Kindred".into();
        other.tags.artists = vec![artist("BURIAL")];
        other.tags.album_artists = vec![artist("BURIAL")];
        tx.upsert_local_file(&other, scan).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.counts().await.unwrap().artists, 1);
    }

    #[tokio::test]
    async fn same_album_with_different_release_mbids_is_one_release() {
        // Regression from the owner's library (first real scan, 2026-12-08): two files of one
        // album tagged with different release MBIDs crashed on a duplicate credit row.
        let (store, _dir) = store().await;
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let mut a = file("Sync/a.opus", "A", 1, Codec::Opus);
        a.tags.release_mbid = Some(Mbid::parse("f5093c06-23e3-404f-aeaa-40f72885ee3a").unwrap());
        let mut b = file("Sync/b.opus", "B", 2, Codec::Opus);
        b.tags.release_mbid = Some(Mbid::parse("0a8e97fd-457c-30bc-938a-2fba79cb04e7").unwrap());
        tx.upsert_local_file(&a, scan).await.unwrap();
        tx.upsert_local_file(&b, scan).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.counts().await.unwrap().releases, 1);
    }

    /// Slice 5: the edition's facts land on the release and its group, discs become media, and a
    /// track keeps the title and credit printed on it.
    #[tokio::test]
    async fn a_release_keeps_its_edition_media_and_printed_tracks() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let edition = EditionFacts {
            date: PartialDate::parse("1973-05-25"),
            primary_type: Some(PrimaryType::Album),
            secondary_types: vec![SecondaryType::Live],
            country: Some("GB".into()),
            barcode: Some("5012345678900".into()),
            media: Some(MediumFormat::Vinyl),
            disc_title: Some("Side one".into()),
            ..EditionFacts::default()
        };
        for (disc, n, title) in [(1, 1, "Tubular Bells – Part One"), (2, 1, "Tubular Bells – Part Two")] {
            let mut f = file(&format!("ORIGINALS/Oldfield/TB/{disc}-{n}.flac"), title, n, Codec::Flac);
            f.tags.disc = Some(disc);
            f.tags.edition = edition.clone();
            tx.upsert_local_file(&f, scan).await.unwrap();
        }
        tx.settle_library().await.unwrap();
        let g = sqlx::query!(
            r#"SELECT g.primary_type, g.secondary_types AS "sec!: String", g.default_release_id, r.id AS "rel!: i64",
                      r.date_year, r.date_month, r.date_day, r.country, r.barcode
               FROM release_group g JOIN release r ON r.release_group_id = g.id"#
        )
        .fetch_one(tx.conn())
        .await
        .unwrap();
        assert_eq!((g.primary_type.as_deref(), g.sec.as_str()), (Some("album"), r#"["live"]"#));
        assert_eq!(g.default_release_id, Some(g.rel), "the only edition is the default");
        assert_eq!((g.date_year, g.date_month, g.date_day), (Some(1973), Some(5), Some(25)));
        assert_eq!((g.country.as_deref(), g.barcode.as_deref()), (Some("GB"), Some("5012345678900")));
        let media = sqlx::query!(r#"SELECT position AS "p!: i64", format, title FROM medium ORDER BY position"#)
            .fetch_all(tx.conn())
            .await
            .unwrap();
        assert_eq!(media.len(), 2);
        assert_eq!(
            (media[1].p, media[1].format.as_deref(), media[1].title.as_deref()),
            (2, Some("vinyl"), Some("Side one"))
        );
        tx.commit().await.unwrap();
        let tracks = store.album_tracks(Id::from_raw(g.rel)).await.unwrap();
        let shown: Vec<_> = tracks.iter().map(|t| (t.disc, t.number, t.title.as_str())).collect();
        assert_eq!(
            shown,
            vec![(Some(1), Some(1), "Tubular Bells – Part One"), (Some(2), Some(1), "Tubular Bells – Part Two")]
        );
    }

    /// Editions that share a release group MBID are one album; the owned lossless one is shown by
    /// default even when another edition has more tracks, and a pin overrides the rule.
    #[tokio::test]
    async fn the_default_edition_prefers_owned_lossless_unless_pinned() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let group = Mbid::parse("6f0d7d8f-1111-4222-8333-944455566677").unwrap();
        let edition = |album: &str| {
            let mut f = by("x", album, "Burial");
            f.tags.edition.group_mbid = Some(group);
            f
        };
        for n in 1..=3 {
            let mut f = edition("Untrue (Deluxe)");
            f.path = LibPath::existing(format!("Sync/YT/Burial/Untrue Deluxe/{n}.opus")).unwrap();
            f.tags.title = format!("Song {n}");
            f.tags.track = Some(n);
            tx.upsert_local_file(&f, scan).await.unwrap();
        }
        let mut f = edition("Untrue");
        f.path = LibPath::existing("ORIGINALS/Burial/Untrue/1.flac").unwrap();
        f.codec = Codec::Flac;
        tx.upsert_local_file(&f, scan).await.unwrap();
        tx.settle_library().await.unwrap();
        let rows = sqlx::query!(
            r#"SELECT (SELECT COUNT(*) FROM release_group) AS "groups!: i64",
                      (SELECT ra.text FROM release_group g JOIN release_alias ra ON ra.release_id = g.default_release_id AND ra.is_primary = 1) AS "default!: String""#
        )
        .fetch_one(tx.conn())
        .await
        .unwrap();
        assert_eq!((rows.groups, rows.default.as_str()), (1, "Untrue"));

        sqlx::query!(
            "UPDATE release_group SET default_pinned = 1,
                    default_release_id = (SELECT release_id FROM release_alias WHERE text = 'Untrue (Deluxe)')"
        )
        .execute(tx.conn())
        .await
        .unwrap();
        tx.settle_library().await.unwrap();
        let pinned = sqlx::query_scalar!(
            r#"SELECT ra.text AS "t!: String" FROM release_group g JOIN release_alias ra ON ra.release_id = g.default_release_id"#
        )
        .fetch_one(tx.conn())
        .await
        .unwrap();
        assert_eq!(pinned, "Untrue (Deluxe)");
        tx.commit().await.unwrap();
    }

    /// An artist nothing credits any more goes, unless a user marked it: then it stays
    /// with the mark, not owned (the schema's rule; before, the star was deleted with it).
    #[tokio::test]
    async fn settle_keeps_an_uncredited_artist_a_user_starred() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("u").unwrap(), false).await.unwrap();
        let mut ids = Vec::new();
        for n in 1..=2 {
            let uuid = format!("01a25d4f-0000-7000-8000-00000000000{n}");
            let id: i64 = sqlx::query_scalar("INSERT INTO artist (uuid, created_at) VALUES (?, 1) RETURNING id")
                .bind(uuid)
                .fetch_one(tx.conn())
                .await
                .unwrap();
            ids.push(id);
        }
        tx.star_artist(user, Id::from_raw(ids[0]), true).await.unwrap();
        tx.settle_library().await.unwrap();
        let left: Vec<(i64, i64)> =
            sqlx::query_as("SELECT id, owned FROM artist ORDER BY id").fetch_all(tx.conn()).await.unwrap();
        assert_eq!(left, [(ids[0], 0)], "the starred one stays, not owned; the other goes");
        let stars: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM star").fetch_one(tx.conn()).await.unwrap();
        assert_eq!(stars, 1);
    }

    /// A recording left without a file stays (not owned) while a user's data names it: deleting it
    /// would drop their rating, or unlink a playlist entry (which the schema refuses: the 500 the
    /// mirror parity test found, session 008).
    #[tokio::test]
    async fn settle_keeps_an_empty_recording_a_user_touched() {
        let (store, _dir) = store().await;
        let mut recs = Vec::new();
        for n in 1..=3 {
            recs.push(
                crate::testutil::add_file(
                    &store,
                    &file(&format!("Sync/A/B/0{n}.opus"), &format!("S{n}"), n, Codec::Opus),
                )
                .await
                .0,
            );
        }
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("u").unwrap(), false).await.unwrap();
        let raw = |i: usize| recs[i].raw();
        tx.set_rating(user, chorus_domain::rating::Target::Recording(recs[0]), chorus_domain::rating::Stars::new(4))
            .await
            .unwrap();
        sqlx::query("INSERT INTO user_override (entity, id, field, value) VALUES ('recording', ?, 'hidden', 'true')")
            .bind(raw(1))
            .execute(tx.conn())
            .await
            .unwrap();
        sqlx::query("DELETE FROM copy").execute(tx.conn()).await.unwrap();
        tx.settle_library().await.unwrap();
        let left: Vec<(i64, i64)> =
            sqlx::query_as("SELECT id, owned FROM recording ORDER BY id").fetch_all(tx.conn()).await.unwrap();
        assert_eq!(left, [(raw(0), 0), (raw(1), 0)], "the rated and the overridden stay, not owned; the third goes");
        tx.commit().await.unwrap();
    }

    #[tokio::test]
    async fn the_schema_accepts_every_domain_enum_value() {
        // The CHECK constraints list wire names by hand; this keeps them in step with the enums.
        let (store, _dir) = store().await;
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        for (i, codec) in Codec::ALL.iter().enumerate() {
            let f = file(&format!("Sync/{i}.x"), &format!("T{i}"), 1, *codec);
            tx.upsert_local_file(&f, scan).await.unwrap();
        }
        for src in AliasSource::ALL {
            let s = src.as_str();
            sqlx::query!(
                "INSERT INTO artist_alias (artist_id, text, key, sort_key, source, is_primary) VALUES (1, ?, ?, ?, ?, 0)",
                s,
                s,
                s,
                s
            )
                .execute(tx.conn())
                .await
                .unwrap();
        }
        for (i, kind) in AliasKind::ALL.iter().enumerate() {
            let (text, kind) = (format!("kind {i}"), kind.as_str());
            sqlx::query!(
                "INSERT INTO artist_alias (artist_id, text, key, sort_key, kind, source, is_primary)
                 VALUES (1, ?, ?, ?, ?, 'user', 0)",
                text,
                text,
                text,
                kind
            )
            .execute(tx.conn())
            .await
            .unwrap();
        }
        for tree in chorus_domain::path::Tree::ALL {
            let p = format!("{}/t.flac", tree.dir());
            tx.upsert_local_file(&file(&p, "Tree test", 9, Codec::Flac), scan).await.unwrap();
        }
        // Copy and file enums: rewrite the existing rows through every value.
        for p in Provenance::ALL {
            let v = p.as_str();
            sqlx::query!("UPDATE copy SET provenance = ?", v).execute(tx.conn()).await.unwrap();
            sqlx::query!("UPDATE library_root SET default_provenance = ?", v).execute(tx.conn()).await.unwrap();
        }
        for sv in Service::ALL {
            let v = sv.as_str();
            sqlx::query!("UPDATE copy SET service = ?", v).execute(tx.conn()).await.unwrap();
            sqlx::query!(
                "INSERT INTO download (recording_id, state, next_at, asked_at, service)
                 VALUES ((SELECT min(id) FROM recording), 'waiting', 0, 0, ?)
                 ON CONFLICT (recording_id) DO UPDATE SET service = excluded.service",
                v
            )
            .execute(tx.conn())
            .await
            .unwrap();
        }
        for st in chorus_domain::asset::CopyStatus::ALL {
            let v = st.as_str();
            sqlx::query!("UPDATE copy SET status = ?", v).execute(tx.conn()).await.unwrap();
        }
        for k in FileKind::ALL {
            let v = k.as_str();
            sqlx::query!("UPDATE file SET kind = ?", v).execute(tx.conn()).await.unwrap();
        }
        for k in CopyKind::ALL {
            // `remote` needs a provider and `cd` the `cd` one; the others keep their file.
            let v = k.as_str();
            sqlx::query!("UPDATE copy SET kind = ?, provider = 'cd', provider_ref = 'x'", v)
                .execute(tx.conn())
                .await
                .unwrap();
        }
        for p in chorus_domain::asset::StreamProvider::ALL {
            let v = p.as_str();
            sqlx::query!("UPDATE copy SET kind = 'remote', provider = ?, provider_ref = 'x'", v)
                .execute(tx.conn())
                .await
                .unwrap();
        }
        for t in PrimaryType::ALL {
            let v = t.as_str();
            sqlx::query!("UPDATE release_group SET primary_type = ?", v).execute(tx.conn()).await.unwrap();
        }
        for st in chorus_domain::release::ReleaseStatus::ALL {
            let v = st.as_str();
            sqlx::query!("UPDATE release SET status = ?", v).execute(tx.conn()).await.unwrap();
        }
        for f in MediumFormat::ALL {
            let v = f.as_str();
            sqlx::query!("UPDATE medium SET format = ?", v).execute(tx.conn()).await.unwrap();
        }
        // The generated `lossless` column agrees with the domain's classification.
        let rows = sqlx::query!(r#"SELECT codec AS "codec!: String", lossless AS "lossless!: i64" FROM copy"#)
            .fetch_all(tx.conn())
            .await
            .unwrap();
        assert!(rows.len() >= Codec::ALL.len());
        for r in rows {
            let lossless = Codec::parse(&r.codec).unwrap().class() == chorus_domain::audio::AudioClass::Lossless;
            assert_eq!(r.lossless == 1, lossless, "{}", r.codec);
        }
        tx.commit().await.unwrap();
    }
}
