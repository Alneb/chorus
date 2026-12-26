//! One's music as a map: the places kept, and how often each artist was played in each year.

use chorus_domain::entity::Artist;
use chorus_domain::id::{Mbid, UserId};
use chorus_domain::time::UnixMs;

use crate::{Result, Store, WriteTx};

/// How often a user played an artist in one year.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistYear {
    pub artist: Mbid<Artist>,
    /// As one of the listens names them.
    pub name: String,
    pub year: i32,
    pub listens: u32,
}

impl WriteTx {
    /// Keep a user's map, as JSON, in place of the one before.
    pub async fn put_taste_map(&mut self, user: UserId, map: &str) -> Result<()> {
        let now = self.now().0;
        sqlx::query(
            "INSERT INTO taste_map (user_id, made_at, map) VALUES (?1, ?2, ?3)
             ON CONFLICT (user_id) DO UPDATE SET made_at = ?2, map = ?3",
        )
        .bind(user.raw())
        .bind(now)
        .bind(map)
        .execute(self.conn())
        .await?;
        Ok(())
    }
}

impl Store {
    /// The user's map, and when it was made.
    pub async fn taste_map(&self, user: UserId) -> Result<Option<(UnixMs, String)>> {
        let row: Option<(i64, String)> = sqlx::query_as("SELECT made_at, map FROM taste_map WHERE user_id = ?")
            .bind(user.raw())
            .fetch_optional(self.reader())
            .await?;
        Ok(row.map(|(at, map)| (UnixMs(at), map)))
    }

    /// How often the user played each artist in each year (UTC), of the listens from `since` on. A listen counts for the first artist it credits, as
    /// in [`Store::artists_heard`]; one that names nobody by id isn't counted.
    pub async fn artist_years(&self, user: UserId, since: UnixMs) -> Result<Vec<ArtistYear>> {
        let rows: Vec<(Option<String>, String, i64, i64)> = sqlx::query_as(
            "WITH heard AS (
                 SELECT messy_key, artist, artist_mbids ->> 0 AS listed,
                        CAST(strftime('%Y', listened_at / 1000, 'unixepoch') AS INTEGER) AS year, count(*) AS n
                 FROM listen WHERE user_id = ?1 AND listened_at >= ?2 GROUP BY messy_key, listed, year)
             SELECT coalesce(
                 (SELECT a.mbid FROM listen_link k JOIN recording c ON c.id = k.recording_id
                    JOIN artist_credit_part p ON p.credit_id = c.credit_id AND p.position = 0
                    JOIN artist a ON a.id = p.artist_id
                   WHERE k.user_id = ?1 AND k.messy_key = h.messy_key), h.listed), max(h.artist), h.year, sum(h.n)
             FROM heard h
             GROUP BY 1, 3 ORDER BY 1, 3",
        )
        .bind(user.raw())
        .bind(since.0)
        .fetch_all(self.reader())
        .await?;
        let year = |(artist, name, year, n): (Option<String>, String, i64, i64)| {
            Some(ArtistYear {
                artist: Mbid::parse(artist?.as_str()).ok()?,
                name,
                year: i32::try_from(year).ok()?,
                listens: u32::try_from(n).unwrap_or(u32::MAX),
            })
        };
        Ok(rows.into_iter().filter_map(year).collect())
    }
}
