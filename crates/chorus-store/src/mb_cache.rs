//! `mb_lookup`: one row per text MusicBrainz was asked about, so it is never asked twice (a miss is asked again after
//! a doubling wait, a day to 32 days). The model is docs/design/SCROBBLES.md §Matching.

use chorus_domain::listen::MessyKey;
use chorus_domain::matching::MbRecording;
use chorus_domain::time::UnixMs;

use crate::scrobble::corrupt;
use crate::{Result, Store, WriteTx};

/// A miss is asked about again after a day, doubling per miss…
const MB_RETRY_FIRST_MS: i64 = 24 * 3_600_000;
/// …up to 32 days (ListenBrainz's mapper backoff).
const MB_RETRY_MAX_MS: i64 = 32 * 24 * 3_600_000;

/// What MusicBrainz said about a text, as cached.
#[derive(Debug, Clone, PartialEq)]
pub enum MbCached {
    Matched { hit: MbRecording, score: f64, why: String },
    NoMatch { misses: u32, check_again_at: UnixMs },
}

/// A row of `mb_lookup`, column by column.
pub(crate) fn mb_cached(
    outcome: Option<&str>,
    hit: Option<String>,
    score: Option<f64>,
    why: Option<String>,
    misses: Option<i64>,
    again: Option<i64>,
) -> Result<Option<MbCached>> {
    Ok(match outcome {
        None => None,
        Some("matched") => {
            let hit = hit.ok_or_else(|| corrupt("mb_lookup", "hit", "NULL"))?;
            let hit: MbRecording = serde_json::from_str(&hit).map_err(|_| corrupt("mb_lookup", "hit", hit))?;
            Some(MbCached::Matched { hit, score: score.unwrap_or(0.0), why: why.unwrap_or_default() })
        }
        Some("no_match") => Some(MbCached::NoMatch {
            misses: u32::try_from(misses.unwrap_or(0)).unwrap_or(0),
            check_again_at: UnixMs(again.unwrap_or(0)),
        }),
        Some(o) => return Err(corrupt("mb_lookup", "outcome", o)),
    })
}

impl Store {
    /// MusicBrainz's cached answer about this text.
    pub async fn mb_cached(&self, key: &MessyKey) -> Result<Option<MbCached>> {
        let k = key.as_str();
        let r = sqlx::query!(
            r#"SELECT outcome, hit, score, why, misses, check_again_at FROM mb_lookup WHERE messy_key = ?"#,
            k
        )
        .fetch_optional(self.reader())
        .await?;
        match r {
            Some(r) => mb_cached(Some(&r.outcome), r.hit, r.score, r.why, Some(r.misses), r.check_again_at),
            None => Ok(None),
        }
    }
}

impl WriteTx {
    /// Cache MusicBrainz's accepted recording for this text, and send the loves that waited for it.
    pub async fn put_mb_match(&mut self, key: &MessyKey, hit: &MbRecording, score: f64, why: &str) -> Result<()> {
        let (k, m, now) = (key.as_str(), hit.mbid.to_string(), self.now().0);
        let json = serde_json::to_string(hit).map_err(|e| corrupt("mb_lookup", "hit", e.to_string()))?;
        sqlx::query!(
            r#"INSERT INTO mb_lookup (messy_key, outcome, recording_mbid, hit, score, why, misses, looked_up_at, check_again_at)
               VALUES (?1, 'matched', ?2, ?3, ?4, ?5, 0, ?6, NULL)
               ON CONFLICT (messy_key) DO UPDATE SET outcome = 'matched', recording_mbid = ?2, hit = ?3, score = ?4, why = ?5,
                   misses = 0, looked_up_at = ?6, check_again_at = NULL"#,
            k,
            m,
            json,
            score,
            why,
            now
        )
        .execute(self.conn())
        .await?;
        self.tell_lb_about_match(key, hit.mbid).await
    }

    /// Cache that MusicBrainz had nothing good enough for this text; ask again after a day,
    /// doubling per miss up to 32 days. Returns when.
    pub async fn put_mb_miss(&mut self, key: &MessyKey) -> Result<UnixMs> {
        let k = key.as_str();
        let now = self.now().0;
        let misses = sqlx::query_scalar!(
            r#"SELECT misses AS "m!: i64" FROM mb_lookup WHERE messy_key = ? AND outcome = 'no_match'"#,
            k
        )
        .fetch_optional(self.conn())
        .await?
        .unwrap_or(0)
            + 1;
        let shift = u32::try_from((misses - 1).clamp(0, 6)).unwrap_or(6);
        let wait = MB_RETRY_FIRST_MS.saturating_mul(1 << shift).min(MB_RETRY_MAX_MS);
        let again = now.saturating_add(wait);
        sqlx::query!(
            r#"INSERT INTO mb_lookup (messy_key, outcome, recording_mbid, hit, score, why, misses, looked_up_at, check_again_at)
               VALUES (?1, 'no_match', NULL, NULL, NULL, NULL, ?2, ?3, ?4)
               ON CONFLICT (messy_key) DO UPDATE SET outcome = 'no_match', recording_mbid = NULL, hit = NULL, score = NULL,
                   why = NULL, misses = ?2, looked_up_at = ?3, check_again_at = ?4"#,
            k,
            misses,
            now,
            again
        )
        .execute(self.conn())
        .await?;
        Ok(UnixMs(again))
    }
}
