//! What a UI holds (docs/design/MIRROR.md §Reads): one server and one user's mirror, its sync
//! engine and its write outbox. Reads come from the mirror ([`Client::reads`], instant, offline
//! too); online-only reads go to the server ([`Client::api`]); safe writes go through the
//! outbox ([`Client::write`]: shown at once, sent when possible). [`Client::freshness`] tells a
//! UI how current its mirrored reads are. The desktop app's Tauri commands call this; the TUI
//! and Android use it the same way.

use std::time::Duration;

use chorus_domain::id::PlaylistUid;
use chorus_domain::time::UnixMs;

use crate::api::{Admission, Api};
use crate::mirror::{DocKey, Mirror, MirrorError};
use crate::sync::{PassReport, SnapshotProgress, SyncEngine, SyncError};
use crate::writes::{FlushReport, Op, Writes};

/// How long [`Client::write_and_see`] waits for how the server has it now: what was written shows without.
const SEE: Duration = Duration::from_secs(3);

/// How current the mirrored reads are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Freshness {
    /// When the last sync pass completed; `None` before the first one.
    pub synced_at: Option<UnixMs>,
    /// The first copy (or a re-copy after a reset) hasn't finished: lists may be short.
    pub incomplete: bool,
    /// The user's writes not yet taken by the server (shown already).
    pub pending_writes: u32,
    /// Writes the server refused, kept with the reason for the UI to show.
    pub refused_writes: u32,
}

/// What [`Client::sync`] did: the outbox flush first (so the pull brings the server's view of
/// the user's own writes), then the pull.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncReport {
    pub flush: FlushReport,
    /// `None` when the flush stopped on credentials (the pull would fail the same way).
    pub pass: Option<PassReport>,
}

#[derive(Debug, Clone)]
pub struct Client {
    api: Api,
    mirror: Mirror,
    engine: SyncEngine,
    writes: Writes,
}

impl Client {
    pub fn new(api: Api, mirror: Mirror) -> Self {
        let engine = SyncEngine::new(api.clone(), mirror.clone());
        let writes = Writes::new(mirror.clone());
        Self { api, mirror, engine, writes }
    }

    /// The mirrored reads (`crate::reads::Reads`).
    pub fn reads(&self) -> &Mirror {
        &self.mirror
    }

    /// The server, for online-only reads and writes (deletes, sharing, curation…).
    pub fn api(&self) -> &Api {
        &self.api
    }

    pub fn writes(&self) -> &Writes {
        &self.writes
    }

    /// Queue a safe write (shown in the mirror at once), then try to send the queue. Being
    /// offline is not an error: the op waits for the next [`Self::sync`].
    pub async fn write(&self, op: Op) -> Result<FlushReport, MirrorError> {
        self.writes.queue(op).await?;
        self.send_writes().await
    }

    /// [`Self::write`], or why the server refused this one, in words.
    pub async fn write_or_why(&self, op: Op) -> Result<(), String> {
        let seq = self.writes.queue(op).await.map_err(|e| e.to_string())?;
        self.send_writes().await.map_err(|e| e.to_string())?;
        // Not from that report: a sync at the same moment may have been the one to send it.
        self.writes.why_refused(seq).await.map_err(|e| e.to_string())?.map_or(Ok(()), Err)
    }

    /// [`Self::write_or_why`], and what it changed is read from the server at once, whole: a song just added comes with
    /// its name and what plays it, where the log would tell of it only after all that changed before.
    pub async fn write_and_see(&self, op: Op) -> Result<(), String> {
        let changed = op.changes();
        self.write_or_why(op).await?;
        self.seen(self.engine.read_again(changed)).await;
        Ok(())
    }

    /// The server changed playlists or folders without an [`Op`], `one` of them: they are read from it at once, where the
    /// log would tell of it only after all that changed before.
    pub async fn see_playlists(&self, one: Option<PlaylistUid>) {
        let changed: Vec<DocKey> = [DocKey::Playlists].into_iter().chain(one.map(DocKey::Playlist)).collect();
        if let Err(e) = self.engine.doubt(&changed).await {
            tracing::warn!(error = %e, "a change of the playlists couldn't be noted");
        }
        self.seen(self.engine.read_playlists_again(one)).await;
    }

    /// Reading what the server just changed, for a moment: the log tells of it too.
    async fn seen(&self, read: impl Future<Output = Result<(), SyncError>>) {
        if self.api.line().away().is_some() {
            return;
        }
        match tokio::time::timeout(SEE, read).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => tracing::warn!(error = %e, "a change taken by the server is read again later"),
            Err(_) => tracing::warn!("a change taken by the server is read again later: no answer in time"),
        }
    }

    /// Send the queue; what a refused write had changed here is read again from the server.
    pub async fn send_writes(&self) -> Result<FlushReport, MirrorError> {
        let report = self.writes.flush(&self.api).await?;
        if !report.undo.is_empty()
            && let Err(e) = self.engine.read_again(report.undo.clone()).await
        {
            tracing::warn!(error = %e, "a refused write stays on screen until the next pass");
        }
        Ok(report)
    }

    /// Delete a playlist: on the server, or here alone while it was never sent there.
    pub async fn delete_playlist(&self, id: PlaylistUid) -> Result<(), SyncError> {
        self.writes.delete_playlist(id, self.api.delete_playlist(id)).await?;
        self.see_playlists(Some(id)).await;
        Ok(())
    }

    /// Send the outbox, then pull the server's changes.
    pub async fn sync(&self) -> Result<SyncReport, SyncError> {
        let flush = self.send_writes().await?;
        if flush.stopped == Some(Admission::HoldForCredentials) {
            return Ok(SyncReport { flush, pass: None });
        }
        let pass = self.engine.pass().await?;
        Ok(SyncReport { flush, pass: Some(pass) })
    }

    /// Compares and mends the mirror ([`SyncEngine::look_over`]), between passes.
    pub fn engine(&self) -> &SyncEngine {
        &self.engine
    }

    /// A running snapshot's progress ([`SyncEngine::progress`]).
    pub fn progress(&self) -> tokio::sync::watch::Receiver<Option<SnapshotProgress>> {
        self.engine.progress()
    }

    pub async fn freshness(&self) -> Result<Freshness, MirrorError> {
        let state = self.mirror.state().await?;
        let (pending_writes, refused_writes) = self.writes.counts().await?;
        Ok(Freshness {
            synced_at: state.synced_at.map(UnixMs),
            incomplete: state.cursor.is_none() || state.snapshot_from.is_some(),
            pending_writes,
            refused_writes,
        })
    }
}
