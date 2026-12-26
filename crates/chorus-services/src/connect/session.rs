//! Who is the player: the session's state machine (CONNECT.md §Session). Pure: it names
//! endpoints and knows no sockets; [`super::Hub`] sends what its answers call for.
//!
//! ```text
//! Idle ──claim──▶ Active{seat} ──hand──▶ Handing{from, to, deadline} ──it sounds──▶ Active{to}
//!                      ▲                              │
//!                      └── called off, timed out ─────┘   (a new turn for `from`)
//! ```
//!
//! Every change of player draws a new [`Epoch`], so what was sent in an earlier turn is
//! recognised: a browser still loading a song can't take playback back from the phone it was
//! just handed to.

use chorus_domain::time::UnixMs;
use chorus_wire::connect::{EndpointId, Epoch};

/// How long a device has to answer a `start`. It answers on arrival, before loading anything, so
/// this only has to outlast a slow mobile connection.
pub const ANSWER_WITHIN_MS: i64 = 5_000;

/// An endpoint's turn at being the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seat {
    pub who: EndpointId,
    pub epoch: Epoch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum State {
    /// Nothing plays anywhere.
    #[default]
    Idle,
    Active(Seat),
    /// `to` was told to start. `from` plays on until `to` sounds.
    Handing {
        from: Option<Seat>,
        to: Seat,
        deadline: UnixMs,
    },
}

/// What a device that left was to the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gone {
    Player,
    /// A handoff waited for it: playback is back where it was.
    NoAnswer,
    Bystander,
}

/// The session: the state, and the last turn given out.
#[derive(Debug, Default)]
pub struct Session {
    state: State,
    last: Epoch,
}

/// A handoff that was carried out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Taken {
    /// The old player, which must stop now.
    pub stops: Option<EndpointId>,
}

impl Session {
    /// Turns grow, also over a restart of the server (a client may hold one from before it):
    /// they start at the clock.
    fn turn(&mut self, who: EndpointId, now: UnixMs) -> Seat {
        self.last = Epoch(u64::try_from(now.0).unwrap_or(0).max(self.last.0 + 1));
        Seat { who, epoch: self.last }
    }

    /// The endpoint whose sound it is (playing or paused): while handing over, still the old one.
    pub fn player(&self) -> Option<Seat> {
        match self.state {
            State::Idle => None,
            State::Active(seat) => Some(seat),
            State::Handing { from, .. } => from,
        }
    }

    /// The endpoint a running handoff waits for.
    pub fn moving_to(&self) -> Option<Seat> {
        match self.state {
            State::Handing { to, .. } => Some(to),
            State::Idle | State::Active(_) => None,
        }
    }

    pub fn is_idle(&self) -> bool {
        self.state == State::Idle
    }

    /// One player, no handoff running.
    pub fn is_settled(&self) -> bool {
        matches!(self.state, State::Active(_))
    }

    /// The device a handoff waits for let its deadline pass: call it off.
    pub fn is_overdue(&self, now: UnixMs) -> bool {
        matches!(self.state, State::Handing { deadline, .. } if now >= deadline)
    }

    /// The last turn given out: at least as new as any a client may hold.
    pub fn latest(&self) -> Epoch {
        self.last
    }

    /// `who` plays from now on. Answers who must stop.
    pub fn claim(&mut self, who: EndpointId, now: UnixMs) -> Vec<EndpointId> {
        let others = self.player().into_iter().chain(self.moving_to()).map(|s| s.who).filter(|&w| w != who).collect();
        self.state = State::Active(self.turn(who, now));
        others
    }

    /// Ask `to` to become the player. Answers its turn, and the device an unfinished handoff had
    /// asked before it, which must stop.
    pub fn hand(&mut self, to: EndpointId, now: UnixMs) -> (Seat, Option<EndpointId>) {
        let from = self.player();
        let dropped = self.moving_to().map(|s| s.who).filter(|&w| w != to);
        let to = self.turn(to, now);
        self.state = State::Handing { from, to, deadline: UnixMs(now.0 + ANSWER_WITHIN_MS) };
        (to, dropped)
    }

    /// `seat` took its `start` and loads: it has until `deadline` to sound. `false`: nothing waits for it.
    pub fn waits_for(&mut self, seat: Seat, deadline: UnixMs) -> bool {
        match &mut self.state {
            State::Handing { to, deadline: until, .. } if *to == seat => {
                *until = deadline;
                true
            }
            _ => false,
        }
    }

    /// `seat` answered its `start`: it is the player. `None` when nothing waits for this answer
    /// (it came too late, or twice).
    pub fn answered(&mut self, seat: Seat) -> Option<Taken> {
        match self.state {
            State::Handing { from, to, .. } if to == seat => {
                self.state = State::Active(to);
                Some(Taken { stops: from.map(|s| s.who).filter(|&w| w != to.who) })
            }
            _ => None,
        }
    }

    /// End a running handoff: back to the old player in a new turn, so a late answer is stale.
    /// Answers the device that was asked, which must not start after all.
    pub fn call_off(&mut self, now: UnixMs) -> Option<EndpointId> {
        let State::Handing { from, to, .. } = self.state else { return None };
        if let Some(seat) = from {
            self.state = State::Active(self.turn(seat.who, now));
        } else {
            self.state = State::Idle;
            self.last = Epoch(self.last.0 + 1);
        }
        Some(to.who)
    }

    /// `who` is gone for good.
    pub fn gone(&mut self, who: EndpointId, now: UnixMs) -> Gone {
        if self.moving_to().is_some_and(|s| s.who == who) {
            self.call_off(now);
            return Gone::NoAnswer;
        }
        match self.state {
            State::Active(seat) if seat.who == who => {
                self.rest();
                Gone::Player
            }
            State::Handing { from: Some(seat), to, deadline } if seat.who == who => {
                // The old player left while the new one starts: the handoff goes on without it.
                self.state = State::Handing { from: None, to, deadline };
                Gone::Bystander
            }
            _ => Gone::Bystander,
        }
    }

    /// Nothing plays any more.
    pub fn rest(&mut self) {
        self.state = State::Idle;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: EndpointId = EndpointId(1);
    const B: EndpointId = EndpointId(2);
    const C: EndpointId = EndpointId(3);
    const START: UnixMs = UnixMs(100);

    fn after(ms: i64) -> UnixMs {
        UnixMs(START.0 + ms)
    }

    fn playing(who: EndpointId) -> (Session, Seat) {
        let mut s = Session::default();
        assert_eq!(s.claim(who, START), []);
        let seat = s.player().unwrap();
        (s, seat)
    }

    #[test]
    fn the_old_player_plays_on_until_the_new_one_answers() {
        let (mut s, a) = playing(A);
        let (b, _) = s.hand(B, after(1));
        assert_eq!((s.player(), s.moving_to()), (Some(a), Some(b)));
        assert_eq!(s.answered(b), Some(Taken { stops: Some(A) }), "A stops now");
        assert_eq!((s.player(), s.moving_to()), (Some(b), None));
        assert_eq!(s.answered(b), None, "an answer counts once");
    }

    #[test]
    fn a_handoff_nobody_answers_goes_back_and_a_late_answer_is_stale() {
        let (mut s, a) = playing(A);
        let (b, _) = s.hand(B, after(0));
        assert!(!s.is_overdue(after(ANSWER_WITHIN_MS - 1)));
        assert!(s.is_overdue(after(ANSWER_WITHIN_MS)));
        assert_eq!(s.call_off(after(ANSWER_WITHIN_MS)), Some(B));
        let back = s.player().unwrap();
        assert_eq!(back.who, A);
        assert!(back.epoch > b.epoch && b.epoch > a.epoch);
        assert_eq!(s.answered(b), None);
        assert_eq!(s.player(), Some(back));
    }

    #[test]
    fn a_second_handoff_replaces_the_first() {
        let (mut s, a) = playing(A);
        let (b, _) = s.hand(B, after(1));
        let (c, dropped) = s.hand(C, after(2));
        assert_eq!(dropped, Some(B), "B is told to stop");
        assert_eq!(s.answered(b), None, "B's answer is stale");
        assert_eq!(s.player(), Some(a));
        assert_eq!(s.answered(c), Some(Taken { stops: Some(A) }));
    }

    #[test]
    fn pressing_play_wins_over_a_running_handoff() {
        let (mut s, _) = playing(A);
        let (b, _) = s.hand(B, after(1));
        assert_eq!(s.claim(C, after(2)), [A, B]);
        assert_eq!(s.answered(b), None);
        assert_eq!(s.player().unwrap().who, C);
    }

    #[test]
    fn who_leaves_decides_what_becomes_of_the_session() {
        let (mut s, _) = playing(A);
        assert_eq!(s.gone(B, after(1)), Gone::Bystander);
        s.hand(B, after(2));
        assert_eq!(s.gone(B, after(3)), Gone::NoAnswer);
        assert_eq!(s.player().unwrap().who, A, "back where it was");
        let (b, _) = s.hand(B, after(4));
        assert_eq!(s.gone(A, after(5)), Gone::Bystander, "the handoff goes on");
        assert_eq!(s.answered(b), Some(Taken { stops: None }));
        assert_eq!(s.gone(B, after(6)), Gone::Player);
        assert!(s.is_idle());
    }

    #[test]
    fn turns_grow_over_a_restart() {
        let (_, before) = playing(A);
        let mut restarted = Session::default();
        restarted.claim(B, after(5_000));
        assert!(restarted.player().unwrap().epoch > before.epoch);
    }
}
