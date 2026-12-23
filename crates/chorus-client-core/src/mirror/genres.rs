//! The genres with their songs and albums, kept for browsing without the server (migration 0015) [G-332].

use chorus_wire::genres::{GenreIndex, GenreSongs};
use sqlx::Row;

use super::{Mirror, MirrorError, Result};

impl Mirror {
    /// Every genre by name, as the server last told; `None` before it did.
    pub async fn genres(&self) -> Result<Option<Vec<GenreSongs>>> {
        let body: Option<Option<String>> =
            sqlx::query_scalar("SELECT body FROM genre_index WHERE id = 1").fetch_optional(&self.pool).await?;
        body.flatten()
            .map(|b| serde_json::from_str(&b).map_err(|e| MirrorError::Corrupt(format!("genre_index: {e}"))))
            .transpose()
    }

    /// When the server was last asked (Unix ms), and the version held.
    pub(crate) async fn genres_asked(&self) -> Result<Option<(i64, Option<String>)>> {
        let row =
            sqlx::query("SELECT asked_at, version FROM genre_index WHERE id = 1").fetch_optional(&self.pool).await?;
        row.map(|r| Ok((r.try_get(0)?, r.try_get(1)?))).transpose()
    }

    /// Keep an answer; one without news keeps what is held. `None`: there is none to have.
    pub(crate) async fn put_genres(&self, told: Option<&GenreIndex>, at: i64) -> Result<()> {
        let corrupt = |e: serde_json::Error| MirrorError::Corrupt(format!("genre_index: {e}"));
        let body = told.and_then(|t| t.genres.as_ref()).map(serde_json::to_string).transpose().map_err(corrupt)?;
        sqlx::query(
            "INSERT INTO genre_index (id, version, asked_at, body) VALUES (1, ?1, ?2, ?3)
             ON CONFLICT (id) DO UPDATE SET asked_at = ?2, version = coalesce(?1, version), body = coalesce(?3, body)",
        )
        .bind(told.map(|t| t.version.as_str()))
        .bind(at)
        .bind(body)
        .execute(&*self.writing().await)
        .await?;
        Ok(())
    }
}
