//! The player's queue sync (docs/design/CLIENT-CORE.md §Queue sync): every edit applies here at
//! once, travels to the server one at a time, and is replayed when the server's queue moved on.

use std::sync::Arc;
use std::time::Duration;

use chorus_domain::listen::EndReason;
use chorus_domain::queue::{Queue, QueueError, QueueOp};
use chorus_wire::queue::QueueDto;
use tracing::{info, warn};

use super::{Actor, QueueMsg, Transport};
use crate::api::{Admission, Failure, QueueEditError};
use crate::queue_sync::{Remap, queue_of};

/// Queue edits that failed to reach the server are retried after this, doubling up to
/// [`RETRY_MAX`] (offline edits wait as intents meanwhile).
const RETRY_FIRST: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(30);
/// Once retries are this far apart (some 7 s without the server), the edits that wait are late.
const LATE_AFTER: Duration = Duration::from_secs(8);
/// How the error begins that says so.
const HELD: &str = "queue edits wait";

impl Actor {
    /// Apply an edit here at once and queue it for the server. `there`: another device plays, so a song it picks is
    /// that one's to play.
    pub(super) fn local_edit(&mut self, op: QueueOp, there: bool) -> Result<(), QueueError> {
        if there && op.picks() {
            self.qs.pick(op)?;
        } else {
            self.qs.edit(op)?;
        }
        if self.remote.is_none() {
            self.qs.settle_locally();
        }
        self.queue = Arc::new(self.qs.local().clone());
        self.pump();
        Ok(())
    }

    /// Send the next intent, unless one is in flight, a retry is pending or we're held.
    pub(super) fn pump(&mut self) {
        if self.in_flight.is_some() || self.hold || self.retry {
            return;
        }
        let (Some(remote), Some((seq, edit))) = (&self.remote, self.qs.next_to_send()) else { return };
        self.in_flight = Some(seq);
        let fut = remote.edit(edit);
        let tx = self.queue_tx.clone();
        tokio::spawn(async move {
            let _ = tx.send(QueueMsg::Answer(seq, fut.await));
        });
    }

    pub(super) async fn queue_msg(&mut self, msg: QueueMsg) {
        match msg {
            QueueMsg::Retry => {
                self.retry = false;
                self.pump();
            }
            QueueMsg::Answer(seq, res) => {
                self.in_flight = None;
                let mut backoff = None;
                match res {
                    Ok(dto) => match queue_of(&dto) {
                        Ok(q) => {
                            let r = self.qs.confirmed(seq, q);
                            self.rebased(r).await;
                        }
                        Err(e) => self.refuse(seq, format!("the server's queue is unreadable: {e}")).await,
                    },
                    Err(QueueEditError::Conflict(dto)) => match queue_of(&dto) {
                        Ok(q) => self.take(q).await,
                        Err(e) => self.refuse(seq, format!("the server's queue is unreadable: {e}")).await,
                    },
                    Err(QueueEditError::Failed(f)) => match f.admission() {
                        Admission::Retry => {
                            if !matches!(f, Failure::Away(_)) {
                                self.qs.mark_unsure();
                            }
                            backoff = Some(f);
                        }
                        Admission::HoldForCredentials => {
                            self.hold = true;
                            self.qs.mark_late();
                            self.error = Some(format!("{HELD}: log in again ({f})"));
                        }
                        Admission::Refused => self.refuse(seq, f.to_string()).await,
                    },
                }
                if let Some(stash) = self.stash.take() {
                    self.take_newer(stash).await;
                }
                if let Some(f) = backoff {
                    let delay = self.waited.map_or(RETRY_FIRST, |d| (d * 2).min(RETRY_MAX));
                    warn!(error = %f, retry_in = ?delay, "player: a queue edit didn't reach the server");
                    (self.retry, self.waited) = (true, Some(delay));
                    if delay >= LATE_AFTER {
                        self.qs.mark_late();
                    }
                    let tx = self.queue_tx.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(delay).await;
                        let _ = tx.send(QueueMsg::Retry);
                    });
                } else {
                    self.waited = None;
                    self.pump();
                }
            }
        }
    }

    async fn refuse(&mut self, seq: u64, why: String) {
        warn!(error = %why, "player: the server refused a queue edit");
        self.error = Some(format!("queue edit refused: {why}"));
        let r = self.qs.refused(seq);
        self.rebased(r).await;
    }

    /// A server queue to replay our intents on (someone else's edit, from sync), unless it is older than what is
    /// known here. `restored`: the server counts anew, so it isn't, however low its number.
    pub(super) async fn adopt(&mut self, dto: &QueueDto, restored: bool) {
        let q = match queue_of(dto) {
            Ok(q) => q,
            Err(e) => {
                warn!(error = %e, "player: ignoring an unreadable server queue");
                return;
            }
        };
        if self.in_flight.is_some() {
            // (The answer on its way tells a restored server's queue too.)
            if self.stash.as_ref().is_none_or(|s| s.version() < q.version()) {
                self.stash = Some(q);
            }
        } else {
            if restored {
                self.take(q).await;
            } else {
                self.take_newer(q).await;
            }
            // The server is there, and lets us in: what waits for it needn't wait longer.
            self.retry = false;
            if std::mem::take(&mut self.hold) && self.error.as_ref().is_some_and(|e| e.starts_with(HELD)) {
                self.error = None;
            }
            self.pump();
        }
    }

    async fn take_newer(&mut self, server: Queue) {
        if !self.qs.is_old(&server) {
            self.take(server).await;
        }
    }

    /// The server's queue, with our intents replayed on it. While music plays here they all count;
    /// else the late ones don't say what plays any more.
    async fn take(&mut self, server: Queue) {
        if !self.current.as_ref().is_some_and(|c| c.want_play) {
            let forgotten = self.qs.forget_late(&server);
            if forgotten > 0 {
                info!(forgotten, "player: the queue moved on elsewhere: old edits made here are forgotten");
            }
        }
        let r = self.qs.adopt(server);
        self.rebased(r).await;
    }

    /// The local queue was re-derived: follow the ids, report dropped intents, and play what is
    /// current now if that changed under us.
    async fn rebased(&mut self, r: Remap) {
        if let Some(c) = self.current.as_mut() {
            c.entry = r.id(c.entry);
        }
        if let Some(p) = self.preload.as_mut() {
            p.entry = r.id(p.entry);
        }
        if let Some((op, e)) = r.dropped.first() {
            warn!(?op, error = %e, dropped = r.dropped.len(), "player: queue edits no longer fit the server's queue");
            self.error = Some(format!("{} queue edit(s) no longer fit: {e}", r.dropped.len()));
        }
        self.queue = Arc::new(self.qs.local().clone());
        let want = self.queue.current();
        if self.is_remote() {
            self.let_go().await;
        } else if let Some(c) = &self.current
            && Some(c.entry) != want
        {
            let play = c.want_play;
            self.start_or(want, play, EndReason::Skipped, Transport::Idle).await;
        }
        self.refresh_preload();
    }
}
