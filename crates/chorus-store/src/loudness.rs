//! How loud each owned copy is (`copy.loudness`, G-010): measured once by the server's sweep, the
//! album's level written into each of its songs' rows when the last of them is measured. JSON
//! `null` is a copy that can't be measured (silence, a broken file): asked once, not every pass.

use chorus_domain::change::Change;
use chorus_domain::entity::Copy;
use chorus_domain::id::Id;
use chorus_domain::loudness::{Level, Loudness, album_level};
use chorus_domain::path::{LibPath, LibRoot};

use crate::{Result, Store, StoreError, WriteTx};

/// A copy to measure, and its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unmeasured {
    pub copy: Id<Copy>,
    pub dir: LibRoot,
    pub path: LibPath,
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
    /// Whole local files not measured yet, an album's together.
    pub async fn unmeasured_copies(&self, limit: u32) -> Result<Vec<Unmeasured>> {
        let limit = i64::from(limit);
        let rows = sqlx::query!(
            r#"SELECT c.id AS "id!: i64", d.path AS "dir!: String", f.path AS "path!: String"
               FROM copy c JOIN track t ON t.id = c.track_id JOIN file f ON f.id = c.file_id
               JOIN library_dir d ON d.id = f.dir_id
               WHERE c.loudness IS NULL AND c.kind = 'local' AND c.status = 'present' AND c.segment_start_ms IS NULL
               ORDER BY t.release_id, c.id LIMIT ?"#,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .filter_map(|r| Some((r.id, r.dir, LibPath::existing(r.path).ok()?)))
            .map(|(id, dir, path)| Ok(Unmeasured { copy: Id::from_raw(id), dir: crate::browse::lib_dir(dir)?, path }))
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
        let rows = sqlx::query!(
            r#"SELECT c.id AS "id!: i64", c.recording_id AS "recording!: i64", c.track_id AS "track!: i64",
                      c.duration_ms, c.loudness
               FROM track t JOIN copy c ON c.track_id = t.id
               WHERE t.release_id = ? AND c.kind = 'local' AND c.status = 'present' AND c.segment_start_ms IS NULL
               ORDER BY c.track_id, c.pick_rank DESC, c.id"#,
            release
        )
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
