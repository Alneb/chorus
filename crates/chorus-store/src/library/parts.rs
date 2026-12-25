//! One file that holds several songs, divided by its CUE sheet [G-060]: a copy for each part, and none of the whole.
//! The file stays one row with one set of tags; what the parts' songs are comes from the sheet, so everything else
//! (finding the song by its key, claims, edits) works as for a file of its own.

use std::borrow::Cow;

use chorus_domain::asset::{CopyKind, FileKind, Origin, OriginBy};
use chorus_domain::change::Change;
use chorus_domain::id::{Id, LibraryDirId};
use chorus_domain::path::LibPath;
use chorus_domain::time::{DurationMs, UnixMs};

use super::{FileFingerprint, NewLocalFile, TagFacts, public_id, u64_to_i64};
use crate::claim::{Origin as ClaimOrigin, Placed};
use crate::scan::ScanId;
use crate::{Result, Store, StoreError, WriteTx};

/// A song in a longer file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePart {
    pub start: DurationMs,
    /// `None`: to the file's end.
    pub end: Option<DurationMs>,
    pub duration: Option<DurationMs>,
    pub tags: TagFacts,
}

/// A song of a divided file.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct SongInFile {
    /// The file, by its path in its directory.
    pub path: String,
    /// Where it begins, in milliseconds: which of the file's songs it is.
    pub start: i64,
    /// `None`: to the file's end.
    pub end: Option<i64>,
    pub number: Option<i64>,
    pub title: String,
}

/// A copy the file has already.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
struct Had {
    id: i64,
    start: Option<i64>,
    recording: i64,
    track: Option<i64>,
}

/// Where a file came from and since when it is here: the same for each song in it, and kept when the file is divided or
/// one song again.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub(super) struct CopyOrigin {
    provenance: String,
    service: Option<String>,
    origin_by: String,
    added_at: i64,
}

impl CopyOrigin {
    /// Of a file seen for the first time. By the path's shape, not the root's default: `Originals/Bandcamp` is a
    /// purchase.
    pub(super) fn of_new(f: &NewLocalFile, now: UnixMs) -> Self {
        let found = Origin::infer(&f.path, f.codec);
        Self {
            provenance: found.provenance.as_str().to_owned(),
            service: found.service.map(|s| s.as_str().to_owned()),
            origin_by: OriginBy::Scan.as_str().to_owned(),
            added_at: now.0,
        }
    }
}

/// For each part the copy it goes on in: the one that begins there, else (a beginning was corrected) the one in the
/// same place when there are as many as before.
fn go_on(had: &[Had], parts: &[FilePart]) -> Vec<Option<Had>> {
    let starts: Vec<i64> = parts.iter().map(|p| u64_to_i64(p.start.0)).collect();
    let same_place = |n: usize| {
        let there = had.get(n).filter(|h| had.len() == parts.len() && h.start.is_some())?;
        (!starts.iter().any(|s| there.start == Some(*s))).then_some(there)
    };
    let by_start = |s: &i64| had.iter().find(|h| h.start == Some(*s));
    starts.iter().enumerate().map(|(n, s)| by_start(s).or_else(|| same_place(n)).cloned()).collect()
}

impl WriteTx {
    /// Index a scanned file as the songs its CUE sheet divides it into, in the order they are in. As
    /// [`WriteTx::upsert_local_file`] for each of them; a whole-file copy it had goes. What `f.tags` say isn't used.
    pub async fn upsert_file_parts(&mut self, f: &NewLocalFile, parts: &[FilePart], scan: ScanId) -> Result<()> {
        let nobody = |p: &FilePart| p.tags.artists.is_empty() || p.tags.album_artists.is_empty();
        if parts.is_empty() || parts.iter().any(nobody) {
            return Err(StoreError::Uncredited(format!("{:?}", f.path)));
        }
        let dir = self.scan_dir(scan).await?;
        let file = self.index_audio(dir, f, scan).await?;
        // Words in its tags are of all its songs: each gets its own ([`WriteTx::add_part_lyrics`]).
        self.clear_file_lyrics(file).await?;

        let had: Vec<Had> = sqlx::query_as(
            "SELECT id, segment_start_ms AS start, recording_id AS recording, track_id AS track FROM copy
             WHERE file_id = ? ORDER BY segment_start_ms",
        )
        .bind(file)
        .fetch_all(self.conn())
        .await?;
        let origin = self.origin_of(file).await?.unwrap_or_else(|| CopyOrigin::of_new(f, self.now()));
        let copies = go_on(&had, parts);
        let gone: Vec<&Had> = had.iter().filter(|h| !copies.iter().flatten().any(|c| c.id == h.id)).collect();
        self.drop_copies(&gone).await?;

        let mut claims = Vec::new();
        for (part, copy) in parts.iter().zip(copies) {
            let song = NewLocalFile {
                tags: part.tags.clone(),
                duration: part.duration,
                has_lrc: false,
                // A mark on the whole file says nothing of one of its songs.
                explicit: false,
                raw_tags: None,
                ..f.clone()
            };
            let song: Cow<'_, NewLocalFile> = self.read_credits(&song).await?;
            let placed = self.place_by_tags(dir, &song, copy.as_ref().map(|c| c.id)).await?;
            match &copy {
                Some(c) => self.put_part(&song, part, c, &placed).await?,
                None => self.add_copy(&song, file, &placed, &origin, Some(part)).await?,
            }
            self.own(placed.recording, placed.track).await?;
            self.set_people(placed.recording, &song.tags.people).await?;
            claims.extend(self.claims_of(&song, &placed).await?);
            self.record(Change::Assets { recording: Id::from_raw(placed.recording) });
            if let Some(before) = copy.filter(|c| c.recording != placed.recording) {
                self.record(Change::Assets { recording: Id::from_raw(before.recording) });
            }
        }
        // Together: what a file says replaces all it said before.
        self.put_claims(ClaimOrigin::File(file), &claims).await
    }

    /// The parts of a file that is one song again. Returns what its whole copy goes on with.
    pub(super) async fn leave_parts(&mut self, file: i64) -> Result<Option<CopyOrigin>> {
        let parts: Vec<Had> = sqlx::query_as(
            "SELECT id, segment_start_ms AS start, recording_id AS recording, track_id AS track FROM copy
             WHERE file_id = ? AND segment_start_ms IS NOT NULL",
        )
        .bind(file)
        .fetch_all(self.conn())
        .await?;
        if parts.is_empty() {
            return Ok(None);
        }
        let origin = self.origin_of(file).await?;
        self.drop_copies(&parts.iter().collect::<Vec<_>>()).await?;
        Ok(origin)
    }

    async fn origin_of(&mut self, file: i64) -> Result<Option<CopyOrigin>> {
        Ok(sqlx::query_as(
            "SELECT provenance, service, origin_by, added_at FROM copy WHERE file_id = ? ORDER BY added_at, id LIMIT 1",
        )
        .bind(file)
        .fetch_optional(self.conn())
        .await?)
    }

    /// These copies are no more: their songs stay, with their plays, loves and places in playlists, as after a retag.
    async fn drop_copies(&mut self, copies: &[&Had]) -> Result<()> {
        for c in copies {
            if let Some(track) = c.track {
                self.record_album_of(track).await?;
            }
            sqlx::query("DELETE FROM copy WHERE id = ?").bind(c.id).execute(self.conn()).await?;
            self.record(Change::Assets { recording: Id::from_raw(c.recording) });
        }
        Ok(())
    }

    /// This copy is this part now.
    async fn put_part(&mut self, song: &NewLocalFile, part: &FilePart, copy: &Had, at: &Placed) -> Result<()> {
        for on in copy.track.into_iter().chain([at.track]) {
            self.record_album_of(on).await?;
        }
        sqlx::query(
            "UPDATE copy SET recording_id = ?, track_id = ?, codec = ?, duration_ms = ?, bitrate_kbps = ?,
                             sample_rate = ?, channels = ?, segment_start_ms = ?, segment_end_ms = ?, status = 'present',
                             -- As for a whole file: other audio is measured again, a corrected name isn't.
                             loudness = CASE WHEN codec = ? AND duration_ms IS ? AND segment_start_ms IS ?
                                             AND loudness <> 'null' THEN loudness END
             WHERE id = ?",
        )
        .bind(at.recording)
        .bind(at.track)
        .bind(song.codec.as_str())
        .bind(song.duration.map(|d| u64_to_i64(d.0)))
        .bind(song.bitrate_kbps.map(i64::from))
        .bind(song.sample_rate.map(i64::from))
        .bind(song.channels.map(i64::from))
        .bind(u64_to_i64(part.start.0))
        .bind(part.end.map(|e| u64_to_i64(e.0)))
        .bind(song.codec.as_str())
        .bind(song.duration.map(|d| u64_to_i64(d.0)))
        .bind(u64_to_i64(part.start.0))
        .bind(copy.id)
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// A new copy: the whole file, or a part of it.
    pub(super) async fn add_copy(
        &mut self,
        f: &NewLocalFile,
        file: i64,
        at: &Placed,
        origin: &CopyOrigin,
        part: Option<&FilePart>,
    ) -> Result<()> {
        if part.is_some() {
            self.record_album_of(at.track).await?;
        }
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO copy (uuid, recording_id, track_id, kind, file_id, provenance, service, origin_by, added_at,
                               codec, duration_ms, bitrate_kbps, sample_rate, channels, has_lrc, segment_start_ms,
                               segment_end_ms, explicit)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(public_id())
        .bind(at.recording)
        .bind(at.track)
        .bind(CopyKind::Local.as_str())
        .bind(file)
        .bind(&origin.provenance)
        .bind(&origin.service)
        .bind(&origin.origin_by)
        .bind(origin.added_at)
        .bind(f.codec.as_str())
        .bind(f.duration.map(|d| u64_to_i64(d.0)))
        .bind(f.bitrate_kbps.map(i64::from))
        .bind(f.sample_rate.map(i64::from))
        .bind(f.channels.map(i64::from))
        .bind(f.has_lrc)
        .bind(part.map(|p| u64_to_i64(p.start.0)))
        .bind(part.and_then(|p| p.end).map(|e| u64_to_i64(e.0)))
        .bind(f.explicit)
        .fetch_one(self.conn())
        .await?;
        self.own_id("copy", id).await?;
        Ok(())
    }

    /// Index a CUE sheet itself, so that an unchanged one is known by its size and time.
    pub async fn upsert_sheet(&mut self, scan: ScanId, f: &LibPath, fp: FileFingerprint) -> Result<()> {
        let dir = self.scan_dir(scan).await?;
        let root = self.ensure_root(dir, f).await?.map(|r| r.0);
        self.upsert_file(FileKind::Cue, f, fp, (dir, root), scan).await?;
        Ok(())
    }

    /// After a complete walk: forget the sheets it did not see. Before [`WriteTx::mark_missing`], as for sidecars.
    pub async fn drop_unseen_sheets(&mut self, scan: ScanId) -> Result<u64> {
        let gone = sqlx::query(
            "DELETE FROM file WHERE dir_id = (SELECT dir_id FROM scan WHERE id = ?1) AND kind = 'cue' AND seen_scan <> ?1",
        )
        .bind(scan.raw())
        .execute(self.conn())
        .await?;
        Ok(gone.rows_affected())
    }
}

impl Store {
    /// The files of a directory that are divided into songs, by their paths in it.
    pub async fn divided_files(&self, dir: LibraryDirId) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT f.path FROM copy c JOIN file f ON f.id = c.file_id
             WHERE c.segment_start_ms IS NOT NULL AND f.dir_id = ? ORDER BY f.path",
        )
        .bind(dir.raw())
        .fetch_all(self.reader())
        .await?)
    }

    /// The songs of the divided files of a directory, by what a file beside them may be called after.
    pub async fn songs_in_files(&self, dir: LibraryDirId) -> Result<Vec<SongInFile>> {
        Ok(sqlx::query_as(
            r#"SELECT f.path, c.segment_start_ms AS start, c.segment_end_ms AS "end", t.position AS number, t.title
               FROM copy c JOIN file f ON f.id = c.file_id JOIN track t ON t.id = c.track_id
              WHERE c.segment_start_ms IS NOT NULL AND c.status = 'present' AND f.dir_id = ? ORDER BY f.path, start"#,
        )
        .bind(dir.raw())
        .fetch_all(self.reader())
        .await?)
    }

    /// Whether a file holds several songs: then nothing may be written into it, and it is neither renamed nor deleted,
    /// for one of them.
    pub async fn is_divided(&self, file: i64) -> Result<bool> {
        Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM copy WHERE file_id = ? AND segment_start_ms IS NOT NULL)")
            .bind(file)
            .fetch_one(self.reader())
            .await?)
    }
}

#[cfg(test)]
#[path = "parts_tests.rs"]
mod tests;
