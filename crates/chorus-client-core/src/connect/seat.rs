//! Whether this client is the player, by its own lights (CONNECT.md §What a client keeps). Pure;
//! the browser keeps the same rules (`web/src/lib/player/seat.ts`), and both answer
//! `tests/connect-examples.json` alike: a changed rule starts there.

use chorus_wire::connect::{EndpointId, Epoch, PlayerView};
use serde::Deserialize;

/// This client's part in the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Seat {
    /// Another device is the player, or none is.
    #[default]
    Remote,
    /// The user pressed play here, and the server hasn't confirmed it yet.
    Claiming,
    /// The player, in this turn.
    Player(Epoch),
}

/// Whose the session is, as the server says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Whose {
    Mine(Epoch),
    /// On its way here: our `start` came, and the old player hasn't stopped yet.
    Arriving,
    Others,
    Nobodys,
}

impl Whose {
    pub fn of(view: &PlayerView, me: Option<EndpointId>) -> Self {
        match view.active {
            _ if me.is_none() => Self::Nobodys,
            active if active == me => Self::Mine(view.epoch),
            _ if view.moving_to == me => Self::Arriving,
            Some(_) => Self::Others,
            None => Self::Nobodys,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    /// Sound began here, and not because the server said so.
    Played,
    /// The same while the server couldn't be told.
    PlayedOffline,
    /// The server's `start`.
    Start(Epoch),
    /// The server's `stop`.
    Stop(Epoch),
    /// The session as the server sees it now, and whether sound comes from here.
    Session { whose: Whose, sounding: bool },
    /// The connection is back.
    Back { sounding: bool },
}

/// What to do about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Act {
    /// Tell the server the user plays here.
    Claim,
    /// Answer the `start`, then carry it out.
    Begin(Epoch),
    /// Stop the sound.
    Silence,
    /// Tell the server what plays here, in our turn.
    Report,
}

impl Seat {
    pub fn on(self, event: Event) -> (Self, Option<Act>) {
        match (self, event) {
            (Self::Remote, Event::Played) => (Self::Claiming, Some(Act::Claim)),
            (_, Event::PlayedOffline) => (Self::Claiming, None),
            // Sent before the server heard our claim: playing here is newer.
            (Self::Claiming, Event::Start(_) | Event::Stop(_)) => (self, None),
            (_, Event::Start(epoch)) => (Self::Player(epoch), Some(Act::Begin(epoch))),
            (Self::Player(mine), Event::Stop(epoch)) if epoch < mine => (self, None),
            (_, Event::Stop(_)) => (Self::Remote, Some(Act::Silence)),
            (_, Event::Session { whose: Whose::Mine(epoch), .. }) => (Self::Player(epoch), None),
            // Away while playback moved, or the server restarted. Still sounding, we say so: the
            // server makes us the player again, or tells us to stop.
            (Self::Player(_), Event::Session { whose: Whose::Others | Whose::Nobodys, sounding }) => {
                if sounding {
                    (self, Some(Act::Report))
                } else {
                    (Self::Remote, None)
                }
            }
            (Self::Claiming, Event::Back { sounding }) => {
                if sounding {
                    (self, Some(Act::Claim))
                } else {
                    (Self::Remote, None)
                }
            }
            (Self::Player(_), Event::Back { sounding: true }) => (self, Some(Act::Report)),
            (_, Event::Played | Event::Session { .. } | Event::Back { .. }) => (self, None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Deserialize)]
    struct Example {
        about: String,
        steps: Vec<(Event, Seat, Option<Act>)>,
    }

    #[test]
    fn the_shared_examples_hold() {
        let examples: Vec<Example> = serde_json::from_str(include_str!("../../tests/connect-examples.json")).unwrap();
        assert!(examples.len() >= 8);
        for Example { about, steps } in examples {
            let mut seat = Seat::default();
            for (i, (event, want, act)) in steps.into_iter().enumerate() {
                let (next, did) = seat.on(event);
                assert_eq!((next, did), (want, act), "{about}: step {i} ({event:?} from {seat:?})");
                seat = next;
            }
        }
    }

    #[test]
    fn whose_session_it_is() {
        let (me, other) = (EndpointId(1), EndpointId(2));
        let view = |active, moving_to| PlayerView { active, moving_to, epoch: Epoch(5), ..PlayerView::default() };
        assert_eq!(Whose::of(&view(Some(me), None), Some(me)), Whose::Mine(Epoch(5)));
        assert_eq!(Whose::of(&view(Some(me), Some(other)), Some(me)), Whose::Mine(Epoch(5)), "until it answers");
        assert_eq!(Whose::of(&view(Some(other), Some(me)), Some(me)), Whose::Arriving);
        assert_eq!(Whose::of(&view(None, Some(me)), Some(me)), Whose::Arriving);
        assert_eq!(Whose::of(&view(Some(other), None), Some(me)), Whose::Others);
        assert_eq!(Whose::of(&view(None, None), Some(me)), Whose::Nobodys);
    }
}
