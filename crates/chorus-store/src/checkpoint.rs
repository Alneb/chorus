//! The write-ahead log brought into the database file beside the writer. Left to `SQLite`, whoever's commit makes
//! the log long does it, and everybody who saves something waits: usually 0.4 ms, up to 9.9 s on a busy disk
//! (measured 2026-12-26 on a copy of a real library).

use std::time::Duration;

use sqlx::{ConnectOptions as _, Connection as _, SqliteConnection};
use tokio::time::Instant;

use crate::{Result, Store};

/// Seldom: the first commit after each still waits for the disk once. What a power cut can take back is as old as this.
const EVERY: Duration = Duration::from_secs(60);
/// The query planner's numbers are read again this often. It takes the writer, for seconds on a large library.
const NUMBERS_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// A log of so many pages (100 MB) is brought in by the commit that made it so, whatever it takes: nothing else did.
pub(crate) const AT_MOST: u32 = 25_000;

impl Store {
    /// Keep the log short until the store is closed. For the server; a command is over sooner.
    pub async fn keep_log_short(&self) -> Result<()> {
        let mut beside = self.writing.connect().await?;
        let mut numbers = Instant::now() + NUMBERS_EVERY;
        let mut closing = std::pin::pin!(self.writer.close_event());
        loop {
            tokio::select! {
                () = &mut closing => break,
                () = tokio::time::sleep(EVERY) => {}
            }
            // One that failed is made up for by the next.
            if let Err(e) = shorten(&mut beside).await {
                tracing::info!(error = %e, "the database's log couldn't be brought in; tried again in a minute");
            }
            if Instant::now() >= numbers {
                numbers += NUMBERS_EVERY;
                if let Err(e) = sqlx::query("PRAGMA optimize").execute(&self.writer).await {
                    tracing::info!(error = %e, "the query planner's numbers couldn't be read again");
                }
            }
        }
        // Before the writer: the last one to go leaves no log behind.
        beside.close().await?;
        Ok(())
    }
}

/// Bring in what can be without anybody waiting. Returns the pages in the log and how many of them are in the file.
async fn shorten(conn: &mut SqliteConnection) -> Result<(i64, i64)> {
    let (_busy, log, done): (i64, i64, i64) = sqlx::query_as("PRAGMA wal_checkpoint(PASSIVE)").fetch_one(conn).await?;
    Ok((log, done))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::store;

    #[tokio::test]
    async fn the_log_is_brought_in_while_somebody_writes() {
        let (store, _dir) = store().await;
        let mut beside = store.writing.connect().await.unwrap();
        let (log, done) = shorten(&mut beside).await.unwrap();
        assert!(log > 0, "the migrations are in it");
        assert_eq!(log, done);
        let tx = store.write().await.unwrap();
        // It neither waits for the open transaction nor fails on it.
        shorten(&mut beside).await.unwrap();
        tx.commit().await.unwrap();
    }
}
