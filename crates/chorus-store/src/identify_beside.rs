//! The library's own check for what is one, as the scan runs it: read and judged beside the writer, which is held only
//! for what comes of it (`identify.rs` has the passes).

use std::pin::Pin;
use std::time::Duration;

use sqlx::sqlite::SqliteConnection;

use crate::identify::{IdentifyReport, groups_judged, recordings_judged};
use crate::identify_artists::artists_judged;
use crate::joint_names::joint_names;
use crate::search::generation;
use crate::{Result, Store, WriteTx};

/// What reads and judges a kind, on the connection it is given.
pub(crate) type Judge<T> = for<'c> fn(&'c mut SqliteConnection) -> Pin<Box<dyn Future<Output = Result<T>> + Send + 'c>>;

/// The seconds waited before each try to judge without the writer; after the last it is held for the judging. Just
/// after a start every job changes the library for a minute or so, and judging it under the writer kept what people
/// save waiting for five seconds.
const PAUSES: [u64; 7] = [0, 0, 1, 3, 8, 20, 40];

impl Store {
    /// What `judge` finds, and the writer to apply it with: the library is as it was judged.
    pub(crate) async fn judged<T>(&self, judge: Judge<T>) -> Result<(WriteTx, T)> {
        for pause in PAUSES {
            tokio::time::sleep(Duration::from_secs(pause)).await;
            let (at, found) = {
                let mut conn = self.reader().acquire().await?;
                (generation(&mut conn).await?, judge(&mut conn).await?)
            };
            let mut tx = self.write().await?;
            if generation(tx.conn()).await? == at {
                return Ok((tx, found));
            }
        }
        let mut tx = self.write().await?;
        let found = judge(tx.conn()).await?;
        Ok((tx, found))
    }

    /// [`WriteTx::identify`], holding the writer only for what comes of it. What was judged is judged
    /// again when the library changed meanwhile, at last under the writer.
    pub async fn identify(&self) -> Result<IdentifyReport> {
        let mut report = IdentifyReport::default();
        let (mut tx, artists) = self.judged(|c| Box::pin(artists_judged(c))).await?;
        tx.apply_artists(artists, &mut report).await?;
        tx.commit().await?;

        // Its reading alone takes seconds on a large library.
        let (mut tx, joint) = self.judged(|c| Box::pin(joint_names(c))).await?;
        report.names_parted = tx.part(joint).await?;
        tx.commit().await?;

        let (mut tx, songs) = self.judged(|c| Box::pin(recordings_judged(c))).await?;
        tx.apply_recordings(songs, &mut report).await?;
        tx.commit().await?;

        let (mut tx, groups) = self.judged(|c| Box::pin(groups_judged(c))).await?;
        tx.apply_groups(groups, &mut report).await?;
        tx.identify_tagless(&mut report).await?;
        tx.join_by_cover(&mut report).await?;
        tx.join_fragments(&mut report).await?;
        tx.commit().await?;
        self.relate_versions().await?;
        Ok(report)
    }
}
