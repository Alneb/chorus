//! What a pass asks and tells beside the changes, now and then: no change says that any of it moved.

use tracing::debug;

use super::{PassReport, SyncEngine};
use crate::mirror::MirrorError;

/// How often the server is told again what is kept here though nothing changed: it may have been restored from a
/// backup, or be a newer one that listens.
const KEPT_EVERY_MS: i64 = 24 * 60 * 60 * 1000;

/// How often the genres are asked for: the sources that name them are read slowly, over days.
const GENRES_EVERY_MS: i64 = 24 * 60 * 60 * 1000;
/// The same after a pass that brought something.
const GENRES_AFTER_CHANGES_MS: i64 = 60 * 60 * 1000;

/// How often it is asked what was heard: a listen more or less says little of what one likes.
const HISTORY_EVERY_MS: i64 = 12 * 60 * 60 * 1000;

impl SyncEngine {
    /// Ask which songs have which genre, when it is time: no change says that a genre moved. After a `pass`
    /// that brought something new songs may wait for theirs. A failure is the next pass's to make good.
    pub(super) async fn keep_genres(&self, pass: &PassReport) -> Result<(), MirrorError> {
        let now = crate::writes::now().0;
        let held = self.mirror.genres_asked().await?;
        let every = if pass.snapshot || pass.library { GENRES_AFTER_CHANGES_MS } else { GENRES_EVERY_MS };
        if held.as_ref().is_some_and(|(at, _)| (0..every).contains(&(now - at))) {
            return Ok(());
        }
        match self.api.genre_index(held.and_then(|(_, version)| version).as_deref()).await {
            Ok(told) => self.mirror.put_genres(Some(&told), now).await,
            // A server from before it, or a guest's account at one before 0.0.27.
            Err(f) if f.is_not_found() || f.is_closed() => self.mirror.put_genres(None, now).await,
            Err(f) => {
                debug!(error = %f, "sync: the genres didn't come; the next pass asks again");
                Ok(())
            }
        }
    }

    /// Ask what was heard, when it is time ([`crate::taste`]). A failure is the next pass's to make good.
    pub(super) async fn keep_history(&self) -> Result<(), MirrorError> {
        let now = crate::writes::now().0;
        if self.mirror.history_asked().await?.is_some_and(|at| (0..HISTORY_EVERY_MS).contains(&(now - at))) {
            return Ok(());
        }
        let told = self.api.play_counts().await;
        if let Err(f) = &told
            && !(f.is_not_found() || f.is_closed())
        {
            debug!(error = %f, "sync: what was heard didn't come; the next pass asks again");
            return Ok(());
        }
        self.mirror.put_history(told.ok().as_deref(), now).await
    }

    /// Tell the server what is kept here, when that changed or was long ago: it deletes streamed songs nobody
    /// has. A failure is the next pass's to make good.
    pub(super) async fn tell_kept(&self) -> Result<(), MirrorError> {
        let (now, kept) = (crate::writes::now().0, self.mirror.kept().await?);
        let doc = serde_json::to_value(&kept).map_err(|e| MirrorError::Corrupt(e.to_string()))?;
        let sum = i64::from(chorus_wire::sync::sum(&doc));
        let told = self.mirror.kept_told().await?;
        if told.is_some_and(|(s, at)| s == sum && (0..KEPT_EVERY_MS).contains(&(now - at))) {
            return Ok(());
        }
        match self.api.tell_kept(&kept).await {
            Ok(()) => self.mirror.set_kept_told(sum, now).await,
            // A server from before it, or a guest's account at one before 0.0.27.
            Err(f) if f.is_not_found() || f.is_closed() => self.mirror.set_kept_told(sum, now).await,
            Err(f) => {
                debug!(error = %f, "sync: the server wasn't told what is kept here; the next pass says it");
                Ok(())
            }
        }
    }
}
