//! The session's sync passes: when one runs, what it changes for the player, and how a UI sees it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use chorus_domain::time::Position;
use chorus_wire::queue::QueueDto;
use tokio::sync::{Notify, watch};
use tokio::task::{JoinError, JoinSet};
use tracing::{debug, warn};

use crate::api::Admission;
use crate::client::{Client, Freshness};
use crate::player::{Command, PlayerHandle, Snapshot, Transport};
use crate::sync::{PassReport, QueueNews, SnapshotProgress, Suspects, SyncError};

/// A sync pass runs at start, on Connect's wake-ups, and at least this often.
pub const SYNC_EVERY: Duration = Duration::from_secs(300);
/// And again this soon after one failed.
const SYNC_AGAIN: Duration = Duration::from_secs(5);

/// A look at the whole mirror that broke off starts again no sooner than this.
const LOOK_AGAIN: Duration = Duration::from_secs(3600);

/// What the sync loop is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SyncStatus {
    #[default]
    Starting,
    Running,
    Done {
        freshness: Option<Freshness>,
    },
    /// The device key was refused (revoked, or missing a scope): log in again.
    HeldForCredentials,
    /// The server can't be reached (or failed); the mirror still answers.
    Offline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SyncView {
    pub status: SyncStatus,
    /// Bumped after every pass that changed mirrored documents (not for skipped changes such as
    /// listens), and during a snapshot after each
    /// catalogue kind it finished (a `watch` may skip states; a counter can't lose a change).
    pub generation: u64,
    /// A snapshot is copying the catalogue: how far it has got (`None` otherwise).
    pub progress: Option<SnapshotProgress>,
    /// Bumped after every pass that saw the user's alerts change (and after a snapshot): an
    /// app fetches `Api::alerts` again when it moves [G-033].
    pub alerts: u64,
}

impl SyncView {
    /// A pass has finished and changed the mirror: the whole first sync is in, not only the
    /// kinds a snapshot has copied so far (`generation` alone moves mid-snapshot).
    pub fn synced(&self) -> bool {
        self.generation >= 1 && matches!(self.status, SyncStatus::Done { .. })
    }
}

/// Sync at start, when woken and every so often, for as long as someone looks at `view`.
pub(super) async fn sync_loop(
    client: Client,
    player: PlayerHandle,
    snapshots: watch::Receiver<Snapshot>,
    wake: Arc<Notify>,
    view: watch::Sender<SyncView>,
) {
    let restored = adopt_queue(&client, &player, &snapshots, false, Command::Adopt).await;
    let mut syncing = Syncing { client, player, snapshots, restored, failures: 0, broke_off: None };
    let mut progress = syncing.client.progress();
    // One look at the whole mirror at most, beside the passes; gone with this loop.
    let mut look: JoinSet<Result<Suspects, SyncError>> = JoinSet::new();
    loop {
        view.send_modify(|v| v.status = SyncStatus::Running);
        let before = cursor(&syncing.client).await;
        let result = {
            let pass = syncing.client.sync();
            tokio::pin!(pass);
            loop {
                tokio::select! {
                    r = &mut pass => break r,
                    Ok(()) = progress.changed() => {
                        let now = *progress.borrow_and_update();
                        view.send_modify(|v| show_progress(v, now));
                    }
                }
            }
        };
        let (status, changed, alerts) = match result {
            Ok(report) => syncing.passed(report.pass).await,
            Err(e) => syncing.failed(&e, before).await,
        };
        view.send_modify(|v| {
            v.status = status;
            v.generation += u64::from(changed);
            v.alerts += u64::from(alerts);
            v.progress = None;
        });
        if view.is_closed() {
            return;
        }
        // Once a day: a page that changed without any change naming it is found by comparing.
        if look.is_empty() && syncing.may_look() {
            let engine = syncing.client.engine().clone();
            if matches!(engine.look_over_due().await, Ok(true)) {
                look.spawn(async move { engine.look_over().await });
            }
        }
        tokio::select! {
            () = wake.notified() => {}
            () = tokio::time::sleep(next_pass(syncing.failures)) => {}
            Some(found) = look.join_next() => {
                if syncing.mend(found).await {
                    view.send_modify(|v| v.generation += 1);
                }
            }
        }
    }
}

/// The sync loop between two passes.
struct Syncing {
    client: Client,
    player: PlayerHandle,
    snapshots: watch::Receiver<Snapshot>,
    /// The player has been given the queue as it was left.
    restored: bool,
    /// Passes failed in a row.
    failures: u32,
    /// When a look at the mirror last broke off: not again within [`LOOK_AGAIN`].
    broke_off: Option<Instant>,
}

/// The status after a pass, and whether mirrored documents and the user's alerts changed.
type After = (SyncStatus, bool, bool);

impl Syncing {
    async fn adopt(&mut self, how: fn(QueueDto) -> Command) {
        self.restored = adopt_queue(&self.client, &self.player, &self.snapshots, self.restored, how).await;
    }

    /// `None`: the server didn't take the key.
    async fn passed(&mut self, pass: Option<PassReport>) -> After {
        let Some(pass) = pass else { return (SyncStatus::HeldForCredentials, false, false) };
        match pass.queue {
            QueueNews::Same => {}
            QueueNews::Changed => self.adopt(Command::Adopt).await,
            QueueNews::Restored => self.adopt(Command::AdoptRestored).await,
        }
        let freshness = self.client.freshness().await.ok();
        // Only a pass that changed mirrored documents moves `generation`: a listen,
        // a device or a request change is skipped by the plan and touches nothing an
        // app shows from the mirror, so it must not make the TUI re-read its whole
        // library after every played track.
        let changed = pass.snapshot || pass.refetched > 0;
        self.failures = 0;
        (SyncStatus::Done { freshness }, changed, pass.alerts)
    }

    /// Whether a look at the mirror may begin: after a pass that went well, and not soon after one broke off.
    fn may_look(&self) -> bool {
        self.failures == 0 && self.broke_off.is_none_or(|at| at.elapsed() >= LOOK_AGAIN)
    }

    /// Put right what a look found; whether anything changed.
    async fn mend(&mut self, found: Result<Result<Suspects, SyncError>, JoinError>) -> bool {
        let mended = match found {
            Ok(Ok(suspects)) => self.client.engine().mend(suspects).await,
            Ok(Err(e)) => Err(e),
            Err(e) => {
                warn!(error = %e, "comparing the mirror with the server ended early");
                self.broke_off = Some(Instant::now());
                return false;
            }
        };
        match mended {
            Ok(n) => n > 0,
            Err(e) => {
                debug!(error = %e, "comparing the mirror with the server broke off; later again");
                self.broke_off = Some(Instant::now());
                false
            }
        }
    }

    /// `before`: the last change the mirror held as the pass began.
    async fn failed(&mut self, e: &SyncError, before: Option<i64>) -> After {
        if e.admission() == Admission::HoldForCredentials {
            return (SyncStatus::HeldForCredentials, false, false);
        }
        warn!(error = %e, "sync pass failed");
        if let SyncError::Mirror(e) = e {
            self.client.reads().doubted(e);
        }
        self.failures += 1;
        // Pages before the one that failed are in the mirror, and nothing will tell of them again.
        let moved = cursor(&self.client).await != before;
        if moved {
            self.adopt(Command::Adopt).await;
        }
        (SyncStatus::Offline, moved, moved)
    }
}

/// The last change the mirror holds.
async fn cursor(client: &Client) -> Option<i64> {
    client.reads().state().await.ok()?.cursor
}

/// How long until the next pass nobody asks for, after so many failed in a row: soon after the first, since the
/// line may be fine and nothing else may wake it, then less and less often.
fn next_pass(failures: u32) -> Duration {
    match failures {
        0 => SYNC_EVERY,
        n => SYNC_AGAIN.saturating_mul(2_u32.saturating_pow(n - 1)).min(SYNC_EVERY),
    }
}

/// A snapshot's progress into the view; a newly finished kind is a mirror change to reload.
fn show_progress(v: &mut SyncView, now: Option<SnapshotProgress>) {
    let before = v.progress.map_or(0, |p| p.finished);
    if now.is_some_and(|p| p.finished > before) {
        v.generation += 1;
    }
    v.progress = now;
}

/// Give the player the mirrored queue. The first time, and only while nothing plays here, load
/// its current entry paused at the saved position (no play event: nothing was heard). Returns
/// whether the restore has happened.
async fn adopt_queue(
    client: &Client,
    player: &PlayerHandle,
    snaps: &watch::Receiver<Snapshot>,
    restored: bool,
    how: fn(QueueDto) -> Command,
) -> bool {
    let Ok(Some(queue)) = client.reads().queue().await else { return restored };
    let at = Position(queue.position_ms);
    if player.send(how(queue)).await.is_err() {
        return restored;
    }
    let idle = matches!(snaps.borrow().transport, Transport::Idle | Transport::Stopped);
    if !restored && idle {
        let _ = player.send(Command::StartAt { at, play: false }).await;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_kind_bumps_the_generation_and_page_counts_do_not() {
        use crate::sync::{Count, SnapshotKind};
        let mut v = SyncView::default();
        let mut p = SnapshotProgress::default();
        p.set(SnapshotKind::Albums, Count { done: 500, total: Some(812) });
        show_progress(&mut v, Some(p));
        assert_eq!((v.generation, v.progress), (0, Some(p)), "a page: counts only");
        p.finished = 1;
        show_progress(&mut v, Some(p));
        assert_eq!(v.generation, 1, "albums done: reload");
        show_progress(&mut v, Some(p));
        assert_eq!(v.generation, 1, "the same state again: no reload");
        show_progress(&mut v, None);
        assert_eq!((v.generation, v.progress), (1, None), "the snapshot ended");
    }

    #[test]
    fn a_failed_pass_is_tried_again_soon_and_then_less_often() {
        let waits: Vec<u64> = [0, 1, 2, 3, 7, 40].map(|n| next_pass(n).as_secs()).into();
        assert_eq!(waits, [300, 5, 10, 20, 300, 300]);
    }
}
