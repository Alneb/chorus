//! What the person heard, song by song, kept for a shuffle made without the server (migration 0020) [G-152].

use chorus_wire::plays::SongPlays;

use super::{Mirror, MirrorError, Result};

impl Mirror {
    /// The songs heard and how much, as the server last told; empty before it did.
    pub async fn play_history(&self) -> Result<Vec<SongPlays>> {
        let body: Option<Option<String>> =
            sqlx::query_scalar("SELECT body FROM play_history WHERE id = 1").fetch_optional(&self.pool).await?;
        let Some(body) = body.flatten() else { return Ok(Vec::new()) };
        serde_json::from_str(&body).map_err(|e| MirrorError::Corrupt(format!("play_history: {e}")))
    }

    /// When the server was last asked (Unix ms).
    pub(crate) async fn history_asked(&self) -> Result<Option<i64>> {
        Ok(sqlx::query_scalar("SELECT asked_at FROM play_history WHERE id = 1").fetch_optional(&self.pool).await?)
    }

    /// Keep an answer. `None`: there is none to have.
    pub(crate) async fn put_history(&self, told: Option<&[SongPlays]>, at: i64) -> Result<()> {
        let body = told.map(serde_json::to_string).transpose();
        let body = body.map_err(|e| MirrorError::Corrupt(format!("play_history: {e}")))?;
        sqlx::query("INSERT OR REPLACE INTO play_history (id, asked_at, body) VALUES (1, ?1, ?2)")
            .bind(at)
            .bind(body)
            .execute(&*self.writing().await)
            .await?;
        Ok(())
    }
}
