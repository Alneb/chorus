//! The queue's own way here: read beside the library's sync, or told over the socket.

use chorus_domain::time::Position;
use chorus_wire::queue::QueueDto;
use tracing::warn;

use super::seat::Seat;
use super::{Gone, JUMP_MS, Link, Standing, Then};
use crate::api::Failure;
use crate::player::{Command, RESTART_AFTER, Transport};

impl Link {
    /// Read the server's queue beside everything else; the answer comes to [`Self::queue_came`].
    pub(super) fn fetch(&self, then: Then) {
        let (api, tx) = (self.parts.api.clone(), self.fetched.clone());
        tokio::spawn(async move {
            let _ = tx.send((then, api.queue().await));
        });
    }

    pub(super) async fn queue_came(&mut self, then: Then, queue: Result<QueueDto, Failure>) -> Result<(), Gone> {
        let at = match queue {
            Ok(q) => {
                let at = Position(q.position_ms);
                self.queue_is(q).await?;
                Some(at)
            }
            Err(e) => {
                warn!(error = %e, ?then, "connect: reading the queue (going on with ours)");
                self.view.send_modify(|v| v.queue = Standing::Remembered);
                None
            }
        };
        match then {
            Then::Look => match at {
                Some(at) if self.rests_elsewhere(at) => self.player(Command::StartAt { at, play: false }).await,
                _ => Ok(()),
            },
            // Taken away again while the queue was on its way: nothing to start any more.
            Then::Start { epoch, .. } if self.seat != Seat::Player(epoch) => Ok(()),
            Then::Start { at, play, .. } => self.player(Command::TakeOver { at, play }).await,
            Then::Play { on } if on != self.connection => Ok(()),
            Then::Play { .. } => self.play_current().await,
        }
    }

    /// Play the queue's current song from its start. The queue's own news may have put it on a moment ago.
    pub(super) async fn play_current(&self) -> Result<(), Gone> {
        let at = self.parts.snapshots.borrow().position_now(self.parts.clock.as_ref());
        let again = Command::StartAt { at: Position(0), play: true };
        self.player(if at > RESTART_AFTER { again } else { Command::Play }).await
    }

    /// The server's queue: somebody may have moved it on since.
    pub(super) async fn queue_is(&mut self, queue: QueueDto) -> Result<(), Gone> {
        self.played &= queue.version <= self.parts.snapshots.borrow().queue.version();
        self.player(Command::Adopt(queue)).await?;
        self.view.send_modify(|v| v.queue = Standing::Current);
        Ok(())
    }

    /// A song waits here, paused, at another place than where the user left it on another device.
    pub(super) fn rests_elsewhere(&self, at: Position) -> bool {
        let snap = self.parts.snapshots.borrow();
        self.seat == Seat::Remote
            && !self.played
            && !self.view.borrow().other_active()
            && matches!(snap.transport, Transport::Paused | Transport::Idle | Transport::Stopped)
            && snap.queue.current().is_some()
            && snap.position.0.abs_diff(at.0) > JUMP_MS
    }
}
