//! Scan runs: a generation number per scan, so "files the last finished scan didn't see" is one
//! indexed query, and a record of every scan's counts (the scanner narrates itself; this is the
//! durable part of that narration).

use std::collections::HashMap;

use chorus_domain::change::Change;
use chorus_domain::id::{Id, LibraryDirId};
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

use crate::{FileFingerprint, Result, Store, WriteTx, now};

/// One scan run (and the `seen_scan` generation it stamps on files).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ScanId(i64);

impl ScanId {
    pub const fn raw(self) -> i64 {
        self.0
    }
}

/// What a scan did, for the `scan` row and the log line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScanCounts {
    /// Audio files found on disk.
    pub seen: u64,
    /// Files whose tags were (re)read: new or changed size/mtime.
    pub read: u64,
    /// Of those, files that were not indexed before.
    pub new: u64,
    /// Indexed files no longer on disk (removed from the index).
    pub gone: u64,
    /// Files that could not be read (logged one by one by the scanner).
    pub errors: u64,
}

fn i(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

/// What a scan made of the files it read, kept with it (`scan.found`) [G-003].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScanFound {
    pub recordings_merged: u64,
    pub releases_merged: u64,
    pub groups_merged: u64,
    pub reviews_opened: u64,
    /// Listens linked to a recording after it.
    pub listens_linked: u64,
    /// The library the unlinked listens were last looked for in ([`Store::library_generation`]).
    pub looked_in: Option<i64>,
}

/// The files the index has, by their path in the directory.
pub type IndexedFiles = HashMap<String, FileFingerprint>;

impl Store {
    /// The files of this directory that are there, as they were when they were read; not those to read again.
    pub async fn indexed_files(&self, dir: LibraryDirId) -> Result<IndexedFiles> {
        let rows: Vec<(String, i64, i64)> = sqlx::query_as(
            "SELECT path, size, mtime_ms FROM file WHERE dir_id = ? AND missing_since IS NULL AND NOT reread",
        )
        .bind(dir.raw())
        .fetch_all(self.reader())
        .await?;
        let fp = |size, mtime| FileFingerprint { size: u64::try_from(size).unwrap_or(0), mtime: UnixMs(mtime) };
        Ok(rows.into_iter().map(|(path, size, mtime)| (path, fp(size, mtime))).collect())
    }

    /// The library the unlinked listens were last looked for in, by whichever scan.
    pub async fn listens_looked_in(&self) -> Result<Option<i64>> {
        let last = "SELECT json_extract(found, '$.looked_in') FROM scan
                     WHERE json_extract(found, '$.looked_in') IS NOT NULL ORDER BY id DESC LIMIT 1";
        Ok(sqlx::query_scalar(last).fetch_optional(self.reader()).await?)
    }

    /// Keep what a finished scan found.
    pub async fn keep_scan_found(&self, scan: ScanId, found: ScanFound) -> Result<()> {
        let (id, body) = (scan.0, serde_json::to_string(&found).map_err(|e| sqlx::Error::Encode(Box::new(e)))?);
        let mut tx = self.write().await?;
        sqlx::query!("UPDATE scan SET found = ? WHERE id = ?", body, id).execute(tx.conn()).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Open a scan run of one library directory: it sees, adds and marks missing only that
    /// directory's files.
    pub async fn begin_scan(&self, dir: LibraryDirId) -> Result<ScanId> {
        let mut tx = self.write().await?;
        let (at, d) = (tx.now().0, dir.raw());
        let id = sqlx::query_scalar!(
            r#"INSERT INTO scan (dir_id, started_at, state) VALUES (?, ?, 'running') RETURNING id AS "id!: i64""#,
            d,
            at
        )
        .fetch_one(tx.conn())
        .await?;
        tx.commit().await?;
        Ok(ScanId(id))
    }

    /// Close a scan run. A failed scan never removes files (its "unseen" set is incomplete).
    pub async fn finish_scan(&self, scan: ScanId, counts: ScanCounts, failed: Option<&str>) -> Result<()> {
        let mut tx = self.write().await?;
        let at = now().0;
        let state = if failed.is_some() { "failed" } else { "finished" };
        let (seen, read, new, gone, errors) =
            (i(counts.seen), i(counts.read), i(counts.new), i(counts.gone), i(counts.errors));
        let id = scan.0;
        sqlx::query!(
            "UPDATE scan SET finished_at = ?, state = ?, files_seen = ?, files_read = ?, files_new = ?,
                             files_gone = ?, errors = ?, note = ? WHERE id = ?",
            at,
            state,
            seen,
            read,
            new,
            gone,
            errors,
            failed,
            id
        )
        .execute(tx.conn())
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

impl WriteTx {
    /// The last scan begun of this directory, over or not.
    pub async fn last_scan(&mut self, dir: LibraryDirId) -> Result<Option<ScanId>> {
        let last: Option<i64> = sqlx::query_scalar("SELECT max(id) FROM scan WHERE dir_id = ?")
            .bind(dir.raw())
            .fetch_one(self.conn())
            .await?;
        Ok(last.map(ScanId))
    }

    /// The directory a scan walks.
    pub(crate) async fn scan_dir(&mut self, scan: ScanId) -> Result<i64> {
        let id = scan.0;
        Ok(sqlx::query_scalar!(r#"SELECT dir_id AS "d!: i64" FROM scan WHERE id = ?"#, id)
            .fetch_one(self.conn())
            .await?)
    }

    /// Mark unchanged files (the size+mtime fast path) as seen by this scan, without re-reading.
    /// One that was missing (its disk was away) is back: see [`Self::file_is_back`].
    pub async fn touch_files(&mut self, scan: ScanId, paths: &[String]) -> Result<()> {
        let id = scan.0;
        for p in paths {
            let back = sqlx::query_scalar!(
                r#"UPDATE file SET seen_scan = ?1
                   WHERE dir_id = (SELECT dir_id FROM scan WHERE id = ?1) AND path = ?2
                   RETURNING CASE WHEN missing_since IS NOT NULL THEN id END AS "back?: i64""#,
                id,
                p
            )
            .fetch_optional(self.conn())
            .await?
            .flatten();
            if let Some(file) = back {
                self.file_is_back(file).await?;
            }
        }
        Ok(())
    }

    /// The walk couldn't look into `place` (a folder or a file, as a library path): the files known
    /// there count as seen, and stay as they are. How many.
    pub async fn keep_unread(&mut self, scan: ScanId, place: &str) -> Result<u64> {
        let id = scan.0;
        Ok(sqlx::query!(
            "UPDATE file SET seen_scan = ?1
             WHERE dir_id = (SELECT dir_id FROM scan WHERE id = ?1) AND missing_since IS NULL
               AND (path = ?2 OR substr(path, 1, length(?2) + 1) = ?2 || '/')",
            id,
            place
        )
        .execute(self.conn())
        .await?
        .rows_affected())
    }

    /// A missing file was found again, as it was: it and its copies are present, and its song is
    /// the library's again.
    async fn file_is_back(&mut self, file: i64) -> Result<()> {
        sqlx::query!("UPDATE file SET missing_since = NULL WHERE id = ?", file).execute(self.conn()).await?;
        let copies = sqlx::query!(
            r#"UPDATE copy SET status = 'present' WHERE file_id = ? AND status = 'missing'
               RETURNING recording_id AS "recording!: i64", track_id AS "track?: i64""#,
            file
        )
        .fetch_all(self.conn())
        .await?;
        for c in copies {
            if let Some(track) = c.track {
                self.own(c.recording, track).await?;
                self.record_album_of(track).await?;
            }
            self.record(Change::Assets { recording: Id::from_raw(c.recording) });
        }
        Ok(())
    }

    /// Files this (completed) scan did not see are **missing**: `file.missing_since` is set and
    /// their copies become `missing`. Nothing is deleted (the file may come back, on a drive that
    /// was unplugged). Records `Assets` for the recordings that lost a copy. Call
    /// [`WriteTx::settle_library`] afterwards. Returns the number of files newly missing.
    pub async fn mark_missing(&mut self, scan: ScanId) -> Result<u64> {
        let id = scan.0;
        let lost = sqlx::query!(
            r#"SELECT DISTINCT c.recording_id AS "rec!: i64", c.track_id AS "track?: i64" FROM copy c JOIN file f ON f.id = c.file_id
               WHERE f.dir_id = (SELECT dir_id FROM scan WHERE id = ?1) AND f.seen_scan <> ?1 AND f.missing_since IS NULL"#,
            id
        )
        .fetch_all(self.conn())
        .await?;
        let now = self.now().0;
        let n = sqlx::query!(
            "UPDATE file SET missing_since = ?1
                 WHERE dir_id = (SELECT dir_id FROM scan WHERE id = ?2) AND seen_scan <> ?2 AND missing_since IS NULL",
            now,
            id
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        sqlx::query!(
            "UPDATE copy SET status = 'missing'
             WHERE status = 'present' AND file_id IN (SELECT id FROM file WHERE missing_since IS NOT NULL)"
        )
        .execute(self.conn())
        .await?;
        for copy in lost {
            self.record(Change::Assets { recording: Id::from_raw(copy.rec) });
            if let Some(track) = copy.track {
                self.record_album_of(track).await?;
            }
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::path::LibPath;

    use super::*;
    use crate::library::{EditionFacts, NewLocalFile, TagArtist, TagFacts};
    use crate::testutil::store;

    fn file(path: &str, title: &str) -> NewLocalFile {
        let a = vec![TagArtist { name: "Caribou".into(), join: String::new(), mbid: None }];
        NewLocalFile {
            path: LibPath::existing(path).unwrap(),
            codec: Codec::Opus,
            size: 1,
            mtime: UnixMs(1),
            duration: None,
            bitrate_kbps: None,
            sample_rate: None,
            channels: None,
            has_lrc: false,
            raw_tags: None,
            tags: TagFacts {
                title: title.into(),
                artists: a.clone(),
                album: "Swim".into(),
                album_artists: a,
                disc: None,
                track: None,
                edition: EditionFacts::default(),
                recording_mbid: None,
                release_mbid: None,
                isrcs: Vec::new(),
                people: Vec::new(),
                genres: Vec::new(),
            },
            explicit: false,
        }
    }

    #[tokio::test]
    async fn files_not_seen_by_the_next_scan_are_missing_and_their_recordings_leave_the_lists() {
        let (store, _dir) = store().await;
        let first = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.upsert_local_file(&file("Sync/odessa.opus", "Odessa"), first).await.unwrap();
        tx.upsert_local_file(&file("Sync/sun.opus", "Sun"), first).await.unwrap();
        tx.commit().await.unwrap();

        // The second scan only sees one file (unchanged, so it is touched, not re-read).
        let second = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.touch_files(second, &["Sync/odessa.opus".into()]).await.unwrap();
        assert_eq!(tx.mark_missing(second).await.unwrap(), 1);
        assert_eq!(tx.settle_library().await.unwrap(), 1); // its recording is no longer owned (and kept for its history)
        tx.commit().await.unwrap();
        store.finish_scan(second, ScanCounts { seen: 1, gone: 1, ..ScanCounts::default() }, None).await.unwrap();

        let n = store.counts().await.unwrap();
        assert_eq!((n.artists, n.releases, n.recordings, n.files), (1, 1, 1, 1));
    }

    /// A disk that was away for one scan and is back unchanged: its files are only touched (same
    /// size and mtime), and that must bring them back.
    #[tokio::test]
    async fn an_unchanged_file_that_returns_is_no_longer_missing() {
        let (store, _dir) = store().await;
        let paths = ["Sync/odessa.opus".to_owned(), "Sync/sun.opus".to_owned()];
        let first = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.upsert_local_file(&file(&paths[0], "Odessa"), first).await.unwrap();
        tx.upsert_local_file(&file(&paths[1], "Sun"), first).await.unwrap();
        tx.commit().await.unwrap();

        let away = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.touch_files(away, &paths[..1]).await.unwrap();
        assert_eq!(tx.mark_missing(away).await.unwrap(), 1);
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();

        let back = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.touch_files(back, &paths).await.unwrap();
        assert_eq!(tx.mark_missing(back).await.unwrap(), 0);
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();

        let n = store.counts().await.unwrap();
        assert_eq!((n.recordings, n.files), (2, 2), "the song is in the library again");
        let present: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM copy WHERE status = 'present'")
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert_eq!(present, 2, "and plays from its file");
    }

    /// A scan sees, and marks missing, only its own
    /// directory. The same relative path in two directories is two files (of one album here:
    /// their tags agree, as two folders of one directory would).
    #[tokio::test]
    async fn a_scan_of_one_directory_leaves_the_others_alone() {
        let (store, _dir) = store().await;
        let other = store.seed_library_dir("/mnt/other-library").await.unwrap();
        assert_ne!(other, crate::testutil::DIR);
        for dir in [crate::testutil::DIR, other] {
            let scan = store.begin_scan(dir).await.unwrap();
            let mut tx = store.write().await.unwrap();
            tx.upsert_local_file(&file("Sync/Swim/odessa.opus", "Odessa"), scan).await.unwrap();
            tx.commit().await.unwrap();
            store.finish_scan(scan, ScanCounts { seen: 1, ..ScanCounts::default() }, None).await.unwrap();
        }
        let n = store.counts().await.unwrap();
        assert_eq!((n.files, n.releases, n.recordings), (2, 1, 1), "one file per directory, one album with two copies");
        assert_eq!(store.fingerprints(other).await.unwrap().len(), 1);

        // The other directory is scanned again and finds nothing: only its file goes missing.
        let scan = store.begin_scan(other).await.unwrap();
        let mut tx = store.write().await.unwrap();
        assert_eq!(tx.mark_missing(scan).await.unwrap(), 1);
        tx.commit().await.unwrap();
        let n = store.counts().await.unwrap();
        assert_eq!(n.files, 1, "the first directory's file is still present");
        assert_eq!(store.fingerprints(crate::testutil::DIR).await.unwrap().len(), 1);
    }
}
