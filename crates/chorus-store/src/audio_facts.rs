//! What the audio of a file is, whatever its tags say [G-017]: a checksum of its encoded packets
//! (`file.audio_hash`) and its Chromaprint fingerprint (`copy.fingerprint`), and the files a scan
//! may have found again at another path [G-195] (docs/design/FINGERPRINTS.md).

use chorus_domain::change::{Change, Op};
use chorus_domain::entity::Recording;
use chorus_domain::id::{Id, LibraryDirId};
use chorus_domain::path::{FileLoc, LibPath};
use chorus_domain::time::{DurationMs, UnixMs};

use crate::library::FileFingerprint;
use crate::library_dir::stored_at;
use crate::{PlayedPart, Result, Store, WriteTx};

/// A present audio file whose audio was not read at its current size and mtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnheardFile {
    pub file: i64,
    pub at: FileLoc,
    /// The version of the file the facts will be about.
    pub version: FileFingerprint,
}

/// What was read of a file's audio. `None`: it couldn't be read (kept, so that version of the file
/// isn't tried again).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AudioFacts {
    pub hash: Option<[u8; 32]>,
    /// Raw Chromaprint sub-fingerprints, little-endian.
    pub fingerprint: Option<Vec<u8>>,
    /// A fingerprinter was there to ask.
    pub fingerprinted: bool,
}

/// A song's audio: a file, or its place in one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongSound {
    pub at: FileLoc,
    pub part: Option<PlayedPart>,
    /// Of the song.
    pub duration: Option<DurationMs>,
}

#[derive(sqlx::FromRow)]
struct SoundRow {
    dir: String,
    path: String,
    starts: Option<i64>,
    ends: Option<i64>,
    long: Option<i64>,
}

/// An indexed audio file of a directory that a walk did not find.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VanishedFile {
    pub file: i64,
    pub path: String,
    pub size: u64,
    pub duration_ms: Option<u64>,
    /// Of its latest tags.
    pub tags_hash: Option<Vec<u8>>,
    /// Only when it was read from the file's last known version.
    pub audio_hash: Option<Vec<u8>>,
}

#[derive(sqlx::FromRow)]
struct VanishedRow {
    id: i64,
    path: String,
    size: i64,
    duration: Option<i64>,
    tags_hash: Option<Vec<u8>>,
    audio_hash: Option<Vec<u8>>,
}

impl Store {
    /// Files to read the audio of, oldest first: those behind the file row `after` (0: from the
    /// start). `fingerprints`: also ones read before there was a fingerprinter.
    pub async fn unheard_files(&self, fingerprints: bool, after: i64, limit: u32) -> Result<Vec<UnheardFile>> {
        let limit = i64::from(limit);
        let rows = sqlx::query!(
            r#"SELECT f.id AS "id!: i64", d.path AS "dir!: String", f.path AS "path!: String",
                      f.size AS "size!: i64", f.mtime_ms AS "mtime!: i64"
               FROM file f JOIN library_dir d ON d.id = f.dir_id LEFT JOIN audio_check a ON a.file_id = f.id
               WHERE f.kind = 'audio' AND f.missing_since IS NULL AND d.enabled = 1
                 AND (a.file_id IS NULL OR a.size <> f.size OR a.mtime_ms <> f.mtime_ms
                      OR (?1 AND a.fingerprinted = 0))
                 AND f.id > ?2
               ORDER BY f.id LIMIT ?3"#,
            fingerprints,
            after,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let version = FileFingerprint { size: u64::try_from(r.size).unwrap_or(0), mtime: UnixMs(r.mtime) };
                Ok(UnheardFile { file: r.id, at: stored_at(&r.dir, &r.path)?, version })
            })
            .collect()
    }

    /// Where a recording can be heard in the library: its best playable file, or its place in a longer one.
    pub async fn sound_of(&self, recording: Id<Recording>) -> Result<Option<SongSound>> {
        let row: Option<SoundRow> = sqlx::query_as(
            "SELECT d.path AS dir, f.path, c.segment_start_ms AS starts, c.segment_end_ms AS ends, c.duration_ms AS long
               FROM copy c JOIN file f ON f.id = c.file_id JOIN library_dir d ON d.id = f.dir_id
              WHERE c.recording_id = ? AND c.kind = 'local' AND c.playable = 1
              ORDER BY c.segment_start_ms IS NOT NULL, c.pick_rank DESC, c.id LIMIT 1",
        )
        .bind(recording.raw())
        .fetch_optional(self.reader())
        .await?;
        row.map(|r| {
            let duration = r.long.and_then(|d| u64::try_from(d).ok()).map(DurationMs);
            Ok(SongSound { at: stored_at(&r.dir, &r.path)?, part: PlayedPart::read(r.starts, r.ends), duration })
        })
        .transpose()
    }

    /// The indexed audio files of `dir` whose paths are not among `found`.
    pub async fn vanished_files(
        &self,
        dir: LibraryDirId,
        found: &std::collections::HashSet<String>,
    ) -> Result<Vec<VanishedFile>> {
        // A divided file is as long as its last song's end.
        let rows: Vec<VanishedRow> = sqlx::query_as(
            "SELECT f.id, f.path, f.size,
                    (SELECT max(ifnull(c.segment_start_ms, 0) + c.duration_ms) FROM copy c WHERE c.file_id = f.id)
                      AS duration,
                    (SELECT t.tags_hash FROM file_tags t WHERE t.file_id = f.id ORDER BY t.seen_at DESC LIMIT 1)
                      AS tags_hash,
                    (SELECT f.audio_hash FROM audio_check a WHERE a.file_id = f.id AND a.size = f.size
                      AND a.mtime_ms = f.mtime_ms) AS audio_hash
             FROM file f WHERE f.dir_id = ? AND f.kind = 'audio' ORDER BY f.id",
        )
        .bind(dir.raw())
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .filter(|r| !found.contains(&r.path))
            .map(|r| VanishedFile {
                file: r.id,
                path: r.path,
                size: u64::try_from(r.size).unwrap_or(0),
                duration_ms: r.duration.and_then(|d| u64::try_from(d).ok()),
                tags_hash: r.tags_hash,
                audio_hash: r.audio_hash,
            })
            .collect())
    }
}

impl WriteTx {
    /// Keep what was read of a file's audio at `version`. Dropped when the file changed meanwhile:
    /// it is due again.
    pub async fn put_audio_facts(&mut self, file: i64, version: FileFingerprint, facts: &AudioFacts) -> Result<()> {
        let (size, mtime, now) = (i64::try_from(version.size).unwrap_or(i64::MAX), version.mtime.0, self.now().0);
        let hash = facts.hash.as_ref().map(|h| &h[..]);
        let same = sqlx::query!(
            "UPDATE file SET audio_hash = ? WHERE id = ? AND size = ? AND mtime_ms = ?",
            hash,
            file,
            size,
            mtime
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        if same == 0 {
            return Ok(());
        }
        if facts.fingerprinted {
            sqlx::query!(
                "UPDATE copy SET fingerprint = ? WHERE file_id = ? AND segment_start_ms IS NULL",
                facts.fingerprint,
                file
            )
            .execute(self.conn())
            .await?;
        }
        sqlx::query!(
            "INSERT INTO audio_check (file_id, size, mtime_ms, fingerprinted, checked_at) VALUES (?, ?, ?, ?, ?)
             ON CONFLICT (file_id) DO UPDATE SET size = excluded.size, mtime_ms = excluded.mtime_ms,
                fingerprinted = excluded.fingerprinted, checked_at = excluded.checked_at",
            file,
            size,
            mtime,
            facts.fingerprinted,
            now
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// A lyrics file is at `to` now: its row and the lyrics read from it stay with the song.
    pub async fn beside_moved(
        &mut self,
        dir: LibraryDirId,
        from: &LibPath,
        into: LibraryDirId,
        to: &LibPath,
    ) -> Result<()> {
        let (from, to_path) = (crate::library::path_str(from)?, crate::library::path_str(to)?);
        let root = self.ensure_root(into.raw(), to).await?.map(|r| r.0);
        sqlx::query(
            "UPDATE OR IGNORE file SET dir_id = ?, path = ?, root_id = ? WHERE dir_id = ? AND path = ? AND kind <> 'audio'",
        )
        .bind(into.raw())
        .bind(to_path)
        .bind(root)
        .bind(dir.raw())
        .bind(from)
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The file is at `to` now (in `dir`, the same one as before or another): its row, its copy and every decision about
    /// them stay. The scan's upsert of `to` then updates them in place.
    pub async fn file_moved(&mut self, dir: LibraryDirId, file: i64, to: &LibPath) -> Result<()> {
        let path = crate::library::path_str(to)?;
        let d = dir.raw();
        let root = self.ensure_root(d, to).await?.map(|r| r.0);
        let left: bool = sqlx::query_scalar(
            "SELECT o.library_id IS NOT n.library_id FROM file f JOIN library_dir o ON o.id = f.dir_id
             JOIN library_dir n ON n.id = ?1 WHERE f.id = ?2",
        )
        .bind(d)
        .bind(file)
        .fetch_optional(self.conn())
        .await?
        .unwrap_or(false);
        sqlx::query!("UPDATE file SET dir_id = ?, path = ?, root_id = ? WHERE id = ?", d, path, root, file)
            .execute(self.conn())
            .await?;
        if left { self.changed_libraries(file).await } else { Ok(()) }
    }

    /// The song of `file` left one library and is another's now: both have it told anew.
    async fn changed_libraries(&mut self, file: i64) -> Result<()> {
        let songs: Vec<(i64, Option<i64>)> =
            sqlx::query_as("SELECT DISTINCT recording_id, track_id FROM copy WHERE file_id = ?")
                .bind(file)
                .fetch_all(self.conn())
                .await?;
        for (song, track) in songs {
            self.record(Change::Recording { id: Id::from_raw(song), op: Op::Upsert });
            self.record(Change::Assets { recording: Id::from_raw(song) });
            if let Some(track) = track {
                self.record_album_of(track).await?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use chorus_domain::audio::Codec;

    use super::*;
    use crate::testutil::{DIR, add_file, file, store};

    #[tokio::test]
    async fn a_files_audio_is_read_once_per_version() {
        let (store, _dir) = store().await;
        let mut f = file("Sync/U/1.opus", "Archangel", 1, Codec::Opus);
        add_file(&store, &f).await;
        let due = store.unheard_files(false, 0, 10).await.unwrap();
        assert_eq!(due.len(), 1);
        let mut tx = store.write().await.unwrap();
        let facts = AudioFacts { hash: Some([7; 32]), fingerprint: None, fingerprinted: false };
        tx.put_audio_facts(due[0].file, due[0].version, &facts).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.unheard_files(false, 0, 10).await.unwrap().len(), 0);
        assert_eq!(store.unheard_files(true, 0, 10).await.unwrap().len(), 1, "a fingerprinter was added");
        let gone = store.vanished_files(DIR, &HashSet::new()).await.unwrap();
        assert_eq!(gone[0].audio_hash.as_deref(), Some(&[7; 32][..]));

        f.size += 1;
        add_file(&store, &f).await;
        assert_eq!(store.unheard_files(false, 0, 10).await.unwrap().len(), 1, "another version of the file");
        assert_eq!(store.vanished_files(DIR, &HashSet::new()).await.unwrap()[0].audio_hash, None, "a stale hash");
        let mut tx = store.write().await.unwrap();
        tx.put_audio_facts(due[0].file, due[0].version, &facts).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.unheard_files(false, 0, 10).await.unwrap().len(), 1, "facts of the old version are dropped");
    }
}
