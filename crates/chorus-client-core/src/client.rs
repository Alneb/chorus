//! What a UI holds (docs/design/MIRROR.md §Reads): one server and one user's mirror, its sync
//! engine and its write outbox. Reads come from the mirror ([`Client::reads`], instant, offline
//! too); online-only reads go to the server ([`Client::api`]); safe writes go through the
//! outbox ([`Client::write`]: shown at once, sent when possible). [`Client::freshness`] tells a
//! UI how current its mirrored reads are. The desktop app's Tauri commands call this; the TUI
//! and Android use it the same way.

use chorus_domain::time::UnixMs;

use crate::api::{Admission, Api};
use crate::mirror::{Mirror, MirrorError};
use crate::sync::{PassReport, SnapshotProgress, SyncEngine, SyncError};
use crate::writes::{FlushReport, Op, Writes};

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
        self.flush().await
    }

    /// [`Self::write`], or why the server refused this one, in words.
    pub async fn write_or_why(&self, op: Op) -> Result<(), String> {
        let seq = self.writes.queue(op).await.map_err(|e| e.to_string())?;
        if self.flush().await.map_err(|e| e.to_string())?.refused == 0 {
            return Ok(());
        }
        let refused = self.writes.refused().await.map_err(|e| e.to_string())?;
        refused.into_iter().find(|r| r.pending.seq == seq).map_or(Ok(()), |r| Err(r.reason))
    }

    /// Send the queue; what a refused write had changed here is read again from the server.
    async fn flush(&self) -> Result<FlushReport, MirrorError> {
        let report = self.writes.flush(&self.api).await?;
        if !report.undo.is_empty()
            && let Err(e) = self.engine.read_again(report.undo.clone()).await
        {
            tracing::warn!(error = %e, "a refused write stays on screen until its document changes");
        }
        Ok(report)
    }

    /// Send the outbox, then pull the server's changes.
    pub async fn sync(&self) -> Result<SyncReport, SyncError> {
        let flush = self.flush().await?;
        if flush.stopped == Some(Admission::HoldForCredentials) {
            return Ok(SyncReport { flush, pass: None });
        }
        let pass = self.engine.pass().await?;
        Ok(SyncReport { flush, pass: Some(pass) })
    }

    /// A running snapshot's progress ([`SyncEngine::progress`]).
    pub fn progress(&self) -> tokio::sync::watch::Receiver<Option<SnapshotProgress>> {
        self.engine.progress()
    }

    pub async fn freshness(&self) -> Result<Freshness, MirrorError> {
        let state = self.mirror.state().await?;
        let n = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
        Ok(Freshness {
            synced_at: state.synced_at.map(UnixMs),
            incomplete: state.cursor.is_none() || state.snapshot_from.is_some(),
            pending_writes: n(self.writes.pending().await?.len()),
            refused_writes: n(self.writes.refused().await?.len()),
        })
    }
}
