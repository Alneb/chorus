//! What a user's listens add up to over a time [G-086]: totals, how many on each day or in each
//! month, and at which hours. Every listen counts, linked to a song or not.

use chorus_domain::id::UserId;
use chorus_domain::listen::LONGEST_SONG;
use chorus_domain::time::UnixMs;

use crate::browse::u32_of as count;
use crate::{Result, Store};

const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 24 * HOUR_MS;
/// A longer time is told by month.
const MOST_DAYS: i64 = 92;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatsQuery {
    /// From the start of the user's day this falls in; `None`: from the first listen.
    pub since: Option<UnixMs>,
    /// No listen after this one counts, and its day is the last told.
    pub until: UnixMs,
    /// The user's clock, as minutes ahead of UTC.
    pub utc_offset_minutes: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatsStep {
    Day,
    Month,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatsPoint {
    /// Its first day, `YYYY-MM-DD` on the user's clock.
    pub start: String,
    pub listens: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListenStats {
    pub listens: u32,
    /// Different songs: by recording, or by text where there is none.
    pub songs: u32,
    /// Different artist texts.
    pub artists: u32,
    /// The lengths of the songs together, where known.
    pub heard_ms: i64,
    pub step: StatsStep,
    /// Every step of the time, the silent ones too.
    pub over_time: Vec<StatsPoint>,
    /// Listens by the hour of the user's day they started in.
    pub by_hour: [u32; 24],
    /// Plays skipped before they counted [G-056].
    pub skipped: u32,
}

impl Store {
    /// How many listens the user has.
    pub async fn listen_count(&self, user: UserId) -> Result<u32> {
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM listen WHERE user_id = ?")
            .bind(user.raw())
            .fetch_one(self.reader())
            .await?;
        Ok(count(n))
    }

    pub async fn listen_stats(&self, user: UserId, q: StatsQuery) -> Result<ListenStats> {
        let (u, ahead) = (user.raw(), i64::from(q.utc_offset_minutes) * 60_000);
        let day = |at: i64| (at + ahead).div_euclid(DAY_MS) * DAY_MS - ahead;
        let since = q.since.map_or(i64::MIN, |s| day(s.0));
        // Kept before lengths were checked: one absurd length was more than the sum can hold.
        let longest = i64::try_from(LONGEST_SONG.0).unwrap_or(i64::MAX);
        let t = sqlx::query!(
            r#"SELECT count(*) AS "listens!: i64", count(DISTINCT COALESCE(k.recording_id, l.messy_key)) AS "songs!: i64",
                      count(DISTINCT lower(l.artist)) AS "artists!: i64",
                      COALESCE(sum(min(COALESCE(l.duration_ms, r.duration_ms), ?)), 0) AS "heard!: i64", min(l.listened_at) AS "first?: i64"
               FROM listen l LEFT JOIN listen_link k ON k.user_id = l.user_id AND k.messy_key = l.messy_key
               LEFT JOIN recording r ON r.id = k.recording_id
               WHERE l.user_id = ? AND l.listened_at >= ? AND l.listened_at <= ?"#,
            longest,
            u,
            since,
            q.until.0
        )
        .fetch_one(self.reader())
        .await?;

        let from = q.since.map(|_| since).or(t.first);
        let months = from.is_some_and(|f| q.until.0 - f > MOST_DAYS * DAY_MS);
        let over_time = match from {
            Some(from) => self.over_time(user, from, q.until.0, ahead, months).await?,
            None => Vec::new(),
        };
        let mut by_hour = [0; 24];
        let hours = sqlx::query!(
            r#"SELECT (listened_at + ?1) / 3600000 % 24 AS "hour!: i64", count(*) AS "listens!: i64"
               FROM listen WHERE user_id = ?2 AND listened_at >= ?3 AND listened_at <= ?4 GROUP BY 1"#,
            ahead,
            u,
            since,
            q.until.0
        )
        .fetch_all(self.reader())
        .await?;
        for h in hours {
            if let Some(slot) = usize::try_from(h.hour).ok().and_then(|i| by_hour.get_mut(i)) {
                *slot = count(h.listens);
            }
        }
        let skipped = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!: i64" FROM play
               WHERE user_id = ? AND started_at >= ? AND started_at <= ? AND ended = 'skipped' AND listens_emitted = 0"#,
            u,
            since,
            q.until.0
        )
        .fetch_one(self.reader())
        .await?;
        Ok(ListenStats {
            listens: count(t.listens),
            songs: count(t.songs),
            artists: count(t.artists),
            heard_ms: t.heard,
            step: if months { StatsStep::Month } else { StatsStep::Day },
            over_time,
            by_hour,
            skipped: count(skipped),
        })
    }

    async fn over_time(&self, user: UserId, from: i64, to: i64, ahead: i64, months: bool) -> Result<Vec<StatsPoint>> {
        let user = user.raw();
        let (format, step) = if months { ("%Y-%m-01", "+1 month") } else { ("%Y-%m-%d", "+1 day") };
        let rows = sqlx::query!(
            r#"WITH RECURSIVE step(start) AS (
                   SELECT strftime(?1, (?2 + ?4) / 1000, 'unixepoch')
                   UNION ALL SELECT date(start, ?5) FROM step WHERE start < strftime(?1, (?3 + ?4) / 1000, 'unixepoch')),
               heard AS MATERIALIZED (
                   SELECT strftime(?1, (listened_at + ?4) / 1000, 'unixepoch') AS start, count(*) AS listens
                   FROM listen WHERE user_id = ?6 AND listened_at >= ?2 AND listened_at <= ?3 GROUP BY 1)
               SELECT s.start AS "start!: String", COALESCE(h.listens, 0) AS "listens!: i64"
               FROM step s LEFT JOIN heard h ON h.start = s.start ORDER BY s.start"#,
            format,
            from,
            to,
            ahead,
            step,
            user
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(|r| StatsPoint { start: r.start, listens: count(r.listens) }).collect())
    }
}
