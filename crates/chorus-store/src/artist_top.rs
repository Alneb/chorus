//! The songs most people play of an artist, as a source told them (`artist_top`), and whom to ask it about.

use chorus_domain::entity::Artist;
use chorus_domain::id::Mbid;
use chorus_domain::time::UnixMs;

use crate::{Result, Store, WriteTx};

/// What was answered about an artist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistTop {
    /// The most played first.
    pub titles: Vec<String>,
    /// `None`: nobody answered yet.
    pub answered_at: Option<UnixMs>,
    /// The source is to be asked.
    pub is_wanted: bool,
}

impl Store {
    pub async fn artist_top(&self, artist: Mbid<Artist>) -> Result<Option<ArtistTop>> {
        let row: Option<(String, Option<i64>, bool)> =
            sqlx::query_as("SELECT titles, answered_at, wanted_at IS NOT NULL FROM artist_top WHERE artist_mbid = ?")
                .bind(artist.to_string())
                .fetch_optional(self.reader())
                .await?;
        Ok(row.map(|(titles, at, is_wanted)| ArtistTop {
            titles: serde_json::from_str(&titles).unwrap_or_default(),
            answered_at: at.map(UnixMs),
            is_wanted,
        }))
    }

    /// The artists to ask about, who waits longest first.
    pub async fn artist_tops_wanted(&self, most: u32) -> Result<Vec<Mbid<Artist>>> {
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT artist_mbid FROM artist_top WHERE wanted_at IS NOT NULL ORDER BY wanted_at LIMIT ?",
        )
        .bind(most)
        .fetch_all(self.reader())
        .await?;
        Ok(ids.iter().filter_map(|id| Mbid::parse(id).ok()).collect())
    }
}

impl WriteTx {
    pub async fn want_artist_top(&mut self, artist: Mbid<Artist>, now: UnixMs) -> Result<()> {
        sqlx::query(
            "INSERT INTO artist_top (artist_mbid, wanted_at) VALUES (?, ?)
             ON CONFLICT (artist_mbid) DO UPDATE SET wanted_at = coalesce(wanted_at, excluded.wanted_at)",
        )
        .bind(artist.to_string())
        .bind(now.0)
        .execute(self.conn())
        .await?;
        Ok(())
    }

    pub async fn put_artist_top(&mut self, artist: Mbid<Artist>, titles: &[String], now: UnixMs) -> Result<()> {
        sqlx::query(
            "INSERT INTO artist_top (artist_mbid, titles, answered_at) VALUES (?, ?, ?)
             ON CONFLICT (artist_mbid) DO UPDATE
             SET titles = excluded.titles, answered_at = excluded.answered_at, wanted_at = NULL",
        )
        .bind(artist.to_string())
        .bind(serde_json::Value::from(titles).to_string())
        .bind(now.0)
        .execute(self.conn())
        .await?;
        Ok(())
    }
}
