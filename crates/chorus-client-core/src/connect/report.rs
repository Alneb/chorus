//! What this client tells the server of itself: that it plays, where, and that it can't.

use std::time::Duration;

use chorus_domain::queue::EntryId;
use chorus_domain::time::Speed;
use chorus_wire::connect::ClientMsg;
use tracing::debug;

use super::seat::{Act, Event, Seat};
use super::view::millis;
use super::{JUMP_MS, Link};
use crate::player::Transport;

/// What this client last told the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Reported {
    playing: bool,
    entry: Option<EntryId>,
    volume: u8,
    position: u64,
    speed: Speed,
    at: Duration,
}

impl Link {
    /// Move our seat, and what it asks us to say. [`Act::Silence`] is [`Self::order`]'s to do.
    pub(super) fn act(&mut self, event: Event) -> Option<ClientMsg> {
        let (seat, act) = self.seat.on(event);
        if seat != self.seat {
            debug!(?event, from = ?self.seat, to = ?seat, "connect: our seat");
        }
        self.seat = seat;
        match act? {
            Act::Claim => {
                let now = self.now();
                self.last = Some(now);
                Some(ClientMsg::Claim { position_ms: now.position, entry: now.entry, speed: now.speed })
            }
            Act::Begin(epoch) => {
                self.awaited = true;
                Some(ClientMsg::Ack { epoch })
            }
            Act::Report => self.report(true),
            Act::Silence => None,
        }
    }

    pub(super) fn now(&self) -> Reported {
        let snap = self.parts.snapshots.borrow();
        Reported {
            playing: snap.transport == Transport::Playing,
            entry: snap.queue.current(),
            volume: snap.volume.percent(),
            position: snap.position_now(self.parts.clock.as_ref()).0,
            speed: snap.speed,
            at: self.parts.clock.monotonic(),
        }
    }

    /// Whether sound began here since the last look.
    pub(super) fn began(&mut self) -> bool {
        let transport = self.parts.snapshots.borrow_and_update().transport;
        // Loading is a moment between two states.
        let sounds = if transport == Transport::Loading { self.sounding } else { transport == Transport::Playing };
        self.played |= sounds;
        sounds & !std::mem::replace(&mut self.sounding, sounds)
    }

    pub(super) fn offline_look(&mut self) {
        if self.began() {
            self.act(Event::PlayedOffline);
        }
    }

    /// What the player's latest snapshot gives us to say, if anything (`due`: it is time to
    /// report even without a change).
    pub(super) fn look(&mut self, due: bool) -> Option<ClientMsg> {
        if let Some(failed) = self.failed() {
            return Some(failed);
        }
        if self.began()
            && let Some(claim) = self.act(Event::Played)
        {
            return Some(claim);
        }
        self.report(due).or_else(|| self.slow())
    }

    /// A song that took long to begin, for the server's log. After all else there is to say: it has time.
    fn slow(&mut self) -> Option<ClientMsg> {
        let slow = self.parts.snapshots.borrow().slow.clone();
        (slow.count != std::mem::replace(&mut self.slow, slow.count))
            .then(|| ClientMsg::Trouble { what: slow.last.to_string() })
    }

    /// It is our turn, and the song can't be played: the server takes the music back to where it came from.
    pub(super) fn failed(&mut self) -> Option<ClientMsg> {
        let (failures, why) = {
            let snap = self.parts.snapshots.borrow();
            (snap.failures, snap.error.clone())
        };
        if failures == std::mem::replace(&mut self.failures, failures) {
            return None;
        }
        let Seat::Player(epoch) = self.seat else { return None };
        self.sounding = false;
        Some(ClientMsg::CouldNotPlay { epoch, why: why.unwrap_or_else(|| "the song can't be played".into()) })
    }

    pub(super) fn report(&mut self, due: bool) -> Option<ClientMsg> {
        let Seat::Player(epoch) = self.seat else { return None };
        if self.parts.snapshots.borrow().transport == Transport::Loading {
            return None;
        }
        let now = self.now();
        // What we last said was before the music went elsewhere: that it sounds again is news, however alike.
        let awaited = now.playing && std::mem::take(&mut self.awaited);
        if !due && !awaited && self.last.is_some_and(|l| now.follows(&l)) {
            return None;
        }
        self.last = Some(now);
        let Reported { playing, entry, volume, speed, position: position_ms, .. } = now;
        Some(ClientMsg::State { epoch: Some(epoch), playing, position_ms, entry, volume: Some(volume), speed })
    }
}

impl Reported {
    /// Nothing happened since `last` but time.
    fn follows(&self, last: &Self) -> bool {
        let passed = if last.playing { millis(self.at.saturating_sub(last.at)) } else { 0 };
        (self.playing, self.entry, self.volume) == (last.playing, last.entry, last.volume)
            && self.position.abs_diff(last.position + passed) <= JUMP_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seek_is_news_and_time_passing_is_not() {
        let at = |secs, position| Reported {
            playing: true,
            entry: None,
            volume: 50,
            speed: Speed::default(),
            position,
            at: Duration::from_secs(secs),
        };
        assert!(at(5, 15_100).follows(&at(0, 10_000)));
        assert!(!at(5, 60_000).follows(&at(0, 10_000)));
        assert!(!Reported { volume: 60, ..at(0, 0) }.follows(&at(0, 0)));
        let paused = Reported { playing: false, ..at(0, 10_000) };
        assert!(Reported { at: Duration::from_secs(60), ..paused }.follows(&paused));
        assert!(!at(0, 10_000).follows(&paused));
    }
}
