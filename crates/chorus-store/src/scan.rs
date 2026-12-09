//! Scan runs: a generation number per scan, so "files the last finished scan didn't see" is one
//! indexed query, and a record of every scan's counts (the scanner narrates itself; this is the
//! durable part of that narration).

use chorus_domain::change::Change;
use chorus_domain::id::Id;

use crate::{Result, Store, WriteTx, now};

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

impl Store {
    /// Open a scan run.
    pub async fn begin_scan(&self) -> Result<ScanId> {
        let mut tx = self.write().await?;
        let at = tx.now().0;
        let id = sqlx::query_scalar!("INSERT INTO scan (started_at, state) VALUES (?, 'running') RETURNING id", at)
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
    /// Mark unchanged files (the size+mtime fast path) as seen by this scan, without re-reading.
    pub async fn touch_files(&mut self, scan: ScanId, paths: &[String]) -> Result<()> {
        let id = scan.0;
        for p in paths {
            sqlx::query!("UPDATE file SET seen_scan = ? WHERE path = ?", id, p).execute(self.conn()).await?;
        }
        Ok(())
    }

    /// Files this (completed) scan did not see are **missing**: `file.missing_since` is set and
    /// their copies become `missing`. Nothing is deleted (the file may come back, on a drive that
    /// was unplugged). Records `Assets` for the recordings that lost a copy. Call
    /// [`WriteTx::settle_library`] afterwards. Returns the number of files newly missing.
    pub async fn mark_missing(&mut self, scan: ScanId) -> Result<u64> {
        let id = scan.0;
        let recs = sqlx::query_scalar!(
            r#"SELECT DISTINCT c.recording_id AS "rec!: i64" FROM copy c JOIN file f ON f.id = c.file_id
               WHERE f.seen_scan <> ? AND f.missing_since IS NULL"#,
            id
        )
        .fetch_all(self.conn())
        .await?;
        let now = self.now().0;
        let n =
            sqlx::query!("UPDATE file SET missing_since = ? WHERE seen_scan <> ? AND missing_since IS NULL", now, id)
                .execute(self.conn())
                .await?
                .rows_affected();
        sqlx::query!(
            "UPDATE copy SET status = 'missing'
             WHERE status = 'present' AND file_id IN (SELECT id FROM file WHERE missing_since IS NOT NULL)"
        )
        .execute(self.conn())
        .await?;
        for rec in recs {
            self.record(Change::Assets { recording: Id::from_raw(rec) });
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::path::LibPath;
    use chorus_domain::time::UnixMs;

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
            },
        }
    }

    #[tokio::test]
    async fn files_not_seen_by_the_next_scan_are_missing_and_their_recordings_hidden() {
        let (store, _dir) = store().await;
        let first = store.begin_scan().await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.upsert_local_file(&file("Sync/odessa.opus", "Odessa"), first).await.unwrap();
        tx.upsert_local_file(&file("Sync/sun.opus", "Sun"), first).await.unwrap();
        tx.commit().await.unwrap();

        // The second scan only sees one file (unchanged, so it is touched, not re-read).
        let second = store.begin_scan().await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.touch_files(second, &["Sync/odessa.opus".into()]).await.unwrap();
        assert_eq!(tx.mark_missing(second).await.unwrap(), 1);
        assert_eq!(tx.settle_library().await.unwrap(), 1); // its recording, hidden (kept for its history)
        tx.commit().await.unwrap();
        store.finish_scan(second, ScanCounts { seen: 1, gone: 1, ..ScanCounts::default() }, None).await.unwrap();

        let n = store.counts().await.unwrap();
        assert_eq!((n.artists, n.releases, n.recordings, n.files), (1, 1, 1, 1));
    }
}
