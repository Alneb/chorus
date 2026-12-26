//! The offline manager's rows (migration 0008): pins, downloaded files, this device's choices.

use chorus_domain::id::TrackUid;
use chorus_domain::quality::Quality;
use chorus_wire::library::SkipDto;
use chorus_wire::sync::KeptIn;
use sqlx::Row;

use super::{Mirror, MirrorError, Result, uid};
use crate::offline::{OfflineFile, OfflineSettings, Pin, PinKind, Shelved, as_opus};

fn size(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

fn now() -> i64 {
    crate::clock::Clock::wall(&crate::clock::SystemClock::new()).0
}

impl Mirror {
    /// What is pinned, oldest pin first (the order things download in).
    pub async fn pins(&self) -> Result<Vec<Pin>> {
        let rows =
            sqlx::query("SELECT kind, id FROM offline_pin ORDER BY pinned_at, kind, id").fetch_all(&self.pool).await?;
        rows.iter()
            .map(|r| {
                let (kind, id): (String, String) = (r.try_get(0)?, r.try_get(1)?);
                let kind =
                    PinKind::parse(&kind).ok_or_else(|| MirrorError::Corrupt(format!("offline pin kind {kind:?}")))?;
                Ok(match kind {
                    PinKind::Album => Pin::Album(uid(&id)?),
                    PinKind::Artist => Pin::Artist(uid(&id)?),
                    PinKind::Playlist => Pin::Playlist(uid(&id)?),
                    PinKind::Track => Pin::Track(uid(&id)?),
                    PinKind::Loved => Pin::Loved,
                })
            })
            .collect()
    }

    /// What to tell the server is kept here, always in one order.
    pub(crate) async fn kept(&self) -> Result<KeptIn> {
        let files = sqlx::query_scalar::<_, String>("SELECT track FROM offline_file").fetch_all(&self.pool).await?;
        let mut kept = KeptIn { tracks: files.iter().map(|t| uid(t)).collect::<Result<_>>()?, ..KeptIn::default() };
        for pin in self.pins().await? {
            match pin {
                Pin::Album(id) => kept.albums.push(id),
                Pin::Artist(id) => kept.artists.push(id),
                Pin::Track(id) => kept.tracks.push(id),
                Pin::Playlist(_) | Pin::Loved => {}
            }
        }
        kept.tracks.sort_unstable();
        kept.tracks.dedup();
        kept.albums.sort_unstable();
        kept.artists.sort_unstable();
        Ok(kept)
    }

    /// The sum of what the server was last told is kept here, and when (Unix ms).
    pub(crate) async fn kept_told(&self) -> Result<Option<(i64, i64)>> {
        let row = sqlx::query_as::<_, (Option<i64>, Option<i64>)>(
            "SELECT kept_sum, kept_told_at FROM sync_state WHERE id = 1",
        )
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.and_then(|(sum, at)| sum.zip(at)))
    }

    pub(crate) async fn set_kept_told(&self, sum: i64, at: i64) -> Result<()> {
        sqlx::query("UPDATE sync_state SET kept_sum = ?, kept_told_at = ? WHERE id = 1")
            .bind(sum)
            .bind(at)
            .execute(&*self.writing().await)
            .await?;
        Ok(())
    }

    pub async fn set_pin(&self, pin: Pin, on: bool) -> Result<()> {
        let q = if on {
            sqlx::query("INSERT OR IGNORE INTO offline_pin (kind, id, pinned_at) VALUES (?1, ?2, ?3)")
        } else {
            sqlx::query("DELETE FROM offline_pin WHERE kind = ?1 AND id = ?2 AND ?3 IS NOT NULL")
        };
        q.bind(pin.kind().as_str()).bind(pin.id()).bind(now()).execute(&*self.writing().await).await?;
        Ok(())
    }

    pub async fn offline_files(&self) -> Result<Vec<OfflineFile>> {
        let rows = sqlx::query(
            "SELECT track, bytes, quality, pinned, duration_ms, skips, sound, used_at, shelf, told FROM offline_file",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(file_of).collect()
    }

    pub async fn offline_file(&self, track: TrackUid) -> Result<Option<OfflineFile>> {
        sqlx::query(
            "SELECT track, bytes, quality, pinned, duration_ms, skips, sound, used_at, shelf, told FROM offline_file WHERE track = ?",
        )
        .bind(track.to_string())
        .fetch_optional(&self.pool)
        .await?
        .as_ref()
        .map(file_of)
        .transpose()
    }

    /// Record a finished download (replacing an older one of the same track).
    pub async fn put_offline_file(&self, f: &OfflineFile) -> Result<()> {
        let json = |e: serde_json::Error| MirrorError::Corrupt(e.to_string());
        let skips = serde_json::to_string(&f.skips).map_err(json)?;
        let sound = serde_json::to_string(&f.sound).map_err(json)?;
        let (lies_at, told) = f.shelved.as_ref().map(shelf_row).transpose()?.unzip();
        sqlx::query(
            "INSERT OR REPLACE INTO offline_file (track, bytes, quality, pinned, duration_ms, skips, sound, used_at, shelf, told)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(f.track.to_string())
        .bind(size(f.bytes))
        .bind(f.quality.as_str())
        .bind(f.pinned)
        .bind(f.duration_ms.map(size))
        .bind(skips)
        .bind(sound)
        .bind(now())
        .bind(lies_at)
        .bind(told)
        .execute(&*self.writing().await)
        .await?;
        Ok(())
    }

    /// The file lies in the person's folder now, or says something else there.
    pub async fn shelve_offline_file(&self, track: TrackUid, bytes: u64, s: &Shelved) -> Result<()> {
        let (lies_at, told) = shelf_row(s)?;
        sqlx::query("UPDATE offline_file SET bytes = ?, shelf = ?, told = ? WHERE track = ?")
            .bind(size(bytes))
            .bind(lies_at)
            .bind(told)
            .bind(track.to_string())
            .execute(&*self.writing().await)
            .await?;
        Ok(())
    }

    pub async fn set_offline_pinned(&self, track: TrackUid, pinned: bool) -> Result<()> {
        sqlx::query("UPDATE offline_file SET pinned = ? WHERE track = ?")
            .bind(pinned)
            .bind(track.to_string())
            .execute(&*self.writing().await)
            .await?;
        Ok(())
    }

    /// The file is about to play: the smart cache evicts the longest unplayed first.
    pub async fn touch_offline_file(&self, track: TrackUid) -> Result<()> {
        sqlx::query("UPDATE offline_file SET used_at = ? WHERE track = ?")
            .bind(now())
            .bind(track.to_string())
            .execute(&*self.writing().await)
            .await?;
        Ok(())
    }

    pub async fn delete_offline_file(&self, track: TrackUid) -> Result<()> {
        sqlx::query("DELETE FROM offline_file WHERE track = ?")
            .bind(track.to_string())
            .execute(&*self.writing().await)
            .await?;
        Ok(())
    }

    pub async fn offline_settings(&self) -> Result<OfflineSettings> {
        let row = sqlx::query("SELECT quality, smart, smart_bytes FROM offline_setting WHERE id = 1")
            .fetch_optional(&self.pool)
            .await?;
        let Some(r) = row else { return Ok(OfflineSettings::default()) };
        Ok(OfflineSettings {
            quality: as_opus(quality(r.try_get(0)?)?),
            smart: r.try_get(1)?,
            smart_bytes: u64::try_from(r.try_get::<i64, _>(2)?).unwrap_or(0),
        })
    }

    pub async fn set_offline_settings(&self, s: OfflineSettings) -> Result<()> {
        sqlx::query("INSERT OR REPLACE INTO offline_setting (id, quality, smart, smart_bytes) VALUES (1, ?, ?, ?)")
            .bind(as_opus(s.quality).as_str())
            .bind(s.smart)
            .bind(size(s.smart_bytes))
            .execute(&*self.writing().await)
            .await?;
        Ok(())
    }
}

fn quality(s: &str) -> Result<Quality> {
    Quality::parse(s).ok_or_else(|| MirrorError::Corrupt(format!("offline quality {s:?}")))
}

/// The two columns of a file in the person's folder.
fn shelf_row(s: &Shelved) -> Result<(String, String)> {
    let at = s.at.to_str().ok_or_else(|| MirrorError::Corrupt(format!("not a name in Unicode: {}", s.at.display())))?;
    let told = serde_json::to_string(&s.told).map_err(|e| MirrorError::Corrupt(e.to_string()))?;
    Ok((at.to_owned(), told))
}

fn file_of(r: &sqlx::sqlite::SqliteRow) -> Result<OfflineFile> {
    let corrupt = |e: serde_json::Error| MirrorError::Corrupt(format!("offline_file: {e}"));
    let skips: Vec<SkipDto> = serde_json::from_str(r.try_get(5)?).map_err(corrupt)?;
    let sound = serde_json::from_str(r.try_get(6)?).map_err(corrupt)?;
    let shelved = match (r.try_get::<Option<String>, _>(8)?, r.try_get::<Option<&str>, _>(9)?) {
        (Some(at), Some(told)) => Some(Shelved { at: at.into(), told: serde_json::from_str(told).map_err(corrupt)? }),
        _ => None,
    };
    Ok(OfflineFile {
        track: uid(r.try_get(0)?)?,
        bytes: u64::try_from(r.try_get::<i64, _>(1)?).unwrap_or(0),
        quality: quality(r.try_get(2)?)?,
        pinned: r.try_get(3)?,
        duration_ms: r.try_get::<Option<i64>, _>(4)?.and_then(|d| u64::try_from(d).ok()),
        skips,
        sound,
        used_at: r.try_get(7)?,
        shelved,
    })
}
