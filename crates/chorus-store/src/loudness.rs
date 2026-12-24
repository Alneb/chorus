//! How loud each copy is (`copy.loudness`, G-010, and streams that were played G-361): measured once by the server's sweep, the
//! album's level written into each of its songs' rows when the last of them is measured. JSON
//! `null` is a copy that can't be measured (silence, a broken file): asked once, not every pass.

use chorus_domain::change::Change;
use chorus_domain::entity::Copy;
use chorus_domain::id::Id;
use chorus_domain::loudness::{Level, Loudness, album_level};
use chorus_domain::path::FileLoc;
use chorus_domain::stream::StreamRef;

use crate::{PlayedPart, Result, Store, StoreError, WriteTx};

/// A copy to measure, and its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unmeasured {
    pub copy: Id<Copy>,
    /// Its album's row: with `copy`, its place in the queue.
    release: i64,
    pub at: FileLoc,
    /// Where the song is in the file, if others are in it too.
    pub part: Option<PlayedPart>,
}

#[derive(sqlx::FromRow)]
struct UnmeasuredRow {
    id: i64,
    release: i64,
    dir: String,
    path: String,
    starts: Option<i64>,
    ends: Option<i64>,
}

/// A song's copy, as its album's level is worked out from it.
#[derive(sqlx::FromRow)]
struct OfAlbum {
    id: i64,
    recording: i64,
    track: i64,
    duration_ms: Option<i64>,
    loudness: Option<String>,
}

/// `copy.loudness` as read back; `None`: not measured, or not measurable.
pub(crate) fn loudness_of(json: Option<String>) -> Result<Option<Loudness>> {
    json.map_or(Ok(None), |j| {
        serde_json::from_str(&j).map_err(|_| StoreError::Corrupt { table: "copy", column: "loudness", value: j })
    })
}

fn json(l: Option<Loudness>) -> Result<String> {
    Ok(serde_json::to_string(&l).map_err(|e| sqlx::Error::Encode(Box::new(e)))?)
}

impl Store {
    /// Songs in local files not measured yet, an album's together: the ones queued behind `after`.
    pub async fn unmeasured_copies(&self, after: Option<&Unmeasured>, limit: u32) -> Result<Vec<Unmeasured>> {
        let (release, copy) = after.map_or((0, 0), |u| (u.release, u.copy.raw()));
        let rows: Vec<UnmeasuredRow> = sqlx::query_as(
            "SELECT c.id, t.release_id AS release, d.path AS dir, f.path, c.segment_start_ms AS starts,
                    c.segment_end_ms AS ends
               FROM copy c JOIN track t ON t.id = c.track_id JOIN file f ON f.id = c.file_id
               JOIN library_dir d ON d.id = f.dir_id
              WHERE c.loudness IS NULL AND c.kind = 'local' AND c.status = 'present'
                AND (t.release_id > ?1 OR (t.release_id = ?1 AND c.id > ?2))
              ORDER BY t.release_id, c.id LIMIT ?3",
        )
        .bind(release)
        .bind(copy)
        .bind(i64::from(limit))
        .fetch_all(self.reader())
        .await?;
        let found = rows.into_iter().filter_map(|r| {
            let at = FileLoc::read(&r.dir, &r.path).ok()?;
            let part = PlayedPart::read(r.starts, r.ends);
            Some(Unmeasured { copy: Id::from_raw(r.id), release: r.release, at, part })
        });
        Ok(found.collect())
    }

    /// Whole streams not measured yet, those behind `after`: which of them are at hand the store can't tell.
    pub async fn unmeasured_streams(&self, after: i64, limit: u32) -> Result<Vec<(Id<Copy>, StreamRef)>> {
        let limit = i64::from(limit);
        let rows = sqlx::query!(
            r#"SELECT id AS "id!: i64", provider, provider_ref FROM copy
               WHERE id > ? AND loudness IS NULL AND kind = 'remote' AND status = 'present' AND segment_start_ms IS NULL
                 AND provider IS NOT NULL AND provider_ref IS NOT NULL
               ORDER BY id LIMIT ?"#,
            after,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| Ok((Id::from_raw(r.id), crate::browse::stream_of(r.provider, r.provider_ref)?)))
            .collect()
    }
}

impl WriteTx {
    /// Keep a copy's level (`None`: it has none), and its album's once every song of it is measured.
    pub async fn set_loudness(&mut self, copy: Id<Copy>, level: Option<Level>) -> Result<()> {
        let (id, body) = (copy.raw(), json(level.map(|track| Loudness { track, album: None }))?);
        let row = sqlx::query!(
            r#"UPDATE copy SET loudness = ? WHERE id = ?
               RETURNING recording_id AS "recording!: i64",
                         (SELECT t.release_id FROM track t WHERE t.id = copy.track_id) AS "release: i64""#,
            body,
            id
        )
        .fetch_optional(self.conn())
        .await?;
        // Gone since it was listed (a scan): nothing to keep.
        let Some(row) = row else { return Ok(()) };
        self.record(Change::Assets { recording: Id::from_raw(row.recording) });
        match row.release {
            Some(release) => self.settle_album_loudness(release).await,
            None => Ok(()),
        }
    }

    async fn settle_album_loudness(&mut self, release: i64) -> Result<()> {
        let rows: Vec<OfAlbum> = sqlx::query_as(
            "SELECT c.id, c.recording_id AS recording, c.track_id AS track, c.duration_ms, c.loudness
               FROM track t JOIN copy c ON c.track_id = t.id
              WHERE t.release_id = ? AND c.kind = 'local' AND c.status = 'present'
              ORDER BY c.track_id, c.pick_rank DESC, c.id",
        )
        .bind(release)
        .fetch_all(self.conn())
        .await?;
        if rows.iter().any(|r| r.loudness.is_none()) {
            return Ok(());
        }
        let mut measured = Vec::with_capacity(rows.len());
        for r in rows {
            if let Some(l) = loudness_of(r.loudness)? {
                let ms = r.duration_ms.and_then(|d| u64::try_from(d).ok()).unwrap_or(0);
                measured.push((r.id, r.recording, r.track, ms, l));
            }
        }
        // One copy per song, the one that plays by default, so a song owned twice counts once.
        let mut songs: Vec<(u64, Level)> = Vec::new();
        let mut last = None;
        for (_, _, track, ms, l) in &measured {
            if last.replace(*track) != Some(*track) {
                songs.push((*ms, l.track));
            }
        }
        let album = album_level(&songs);
        for (id, recording, _, _, l) in measured {
            if l.album == album {
                continue;
            }
            let body = json(Some(Loudness { album, ..l }))?;
            sqlx::query!("UPDATE copy SET loudness = ? WHERE id = ?", body, id).execute(self.conn()).await?;
            self.record(Change::Assets { recording: Id::from_raw(recording) });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use crate::testutil::{add_file, file, store};

    /// A level is kept through a retag; "can't be measured" isn't: the file may have been replaced
    /// by a good one of the same length.
    #[tokio::test]
    async fn an_unmeasurable_file_is_measured_again_once_it_changes() {
        let (store, _dir) = store().await;
        let mut f = file("Sync/t/1.opus", "One", 1, Codec::Opus);
        add_file(&store, &f).await;
        for (level, due) in [("null", 1), (r#"{"track":{"lufs_x100":-980,"peak_x100":40},"album":null}"#, 0)] {
            sqlx::query("UPDATE copy SET loudness = ?").bind(level).execute(&store.writer).await.unwrap();
            assert_eq!(store.unmeasured_copies(None, 9).await.unwrap().len(), 0);
            f.size += 1;
            add_file(&store, &f).await;
            assert_eq!(store.unmeasured_copies(None, 9).await.unwrap().len(), due, "{level}");
        }
    }
}
