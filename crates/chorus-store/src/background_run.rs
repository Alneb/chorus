//! When each background job last got through (table `background_run`) [G-456].

use chorus_domain::time::UnixMs;

use crate::{Result, Store};

/// A job's last finished round.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundRun {
    pub ended_at: UnixMs,
    /// Why it failed; `None`: it went well.
    pub failure: Option<String>,
    /// The chorus that ran it.
    pub version: String,
}

impl Store {
    pub async fn background_run(&self, name: &str) -> Result<Option<BackgroundRun>> {
        let row = sqlx::query!("SELECT ended_at, failure, version FROM background_run WHERE name = ?", name)
            .fetch_optional(self.reader())
            .await?;
        Ok(row.map(|r| BackgroundRun { ended_at: UnixMs(r.ended_at), failure: r.failure, version: r.version }))
    }

    pub async fn keep_background_run(&self, name: &str, run: &BackgroundRun) -> Result<()> {
        let mut tx = self.write().await?;
        sqlx::query!(
            "INSERT INTO background_run (name, ended_at, failure, version) VALUES (?, ?, ?, ?)
             ON CONFLICT (name) DO UPDATE SET ended_at = excluded.ended_at, failure = excluded.failure,
                 version = excluded.version",
            name,
            run.ended_at.0,
            run.failure,
            run.version
        )
        .execute(tx.conn())
        .await?;
        tx.commit().await?;
        Ok(())
    }
}
