//! A backend that makes no sound: positions follow an injected [`Clock`], and a [`FakeControl`]
//! lets a test end or fail the current track. Used by tests and as the "no audio" output.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use chorus_domain::time::Position;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::{AudioBackend, BackendEvent, LoadId, Source, Volume};
use crate::clock::Clock;

#[derive(Debug)]
struct Loaded {
    load: LoadId,
    source: Source,
    /// The position at `since` (or the frozen position while paused).
    base: Position,
    /// `Some(monotonic time)` while playing.
    since: Option<Duration>,
}

#[derive(Debug, Default)]
struct State {
    current: Option<Loaded>,
    preloaded: Option<(LoadId, Source)>,
    volume: Option<Volume>,
}

#[derive(Debug)]
struct Shared {
    state: Mutex<State>,
    clock: Arc<dyn Clock>,
    events: UnboundedSender<BackendEvent>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn position_of(&self, l: &Loaded) -> Position {
        let played = l.since.map_or(Duration::ZERO, |s| self.clock.monotonic().saturating_sub(s));
        Position(l.base.0.saturating_add(u64::try_from(played.as_millis()).unwrap_or(u64::MAX)))
    }

    fn send(&self, e: BackendEvent) {
        // The player has stopped listening: nothing to tell.
        let _ = self.events.send(e);
    }
}

/// The backend half (give it to the player).
#[derive(Debug)]
pub struct FakeBackend {
    shared: Arc<Shared>,
}

/// The test's half.
#[derive(Debug, Clone)]
pub struct FakeControl {
    shared: Arc<Shared>,
}

/// A fake backend, its control, and the event stream the player reads.
pub fn fake(clock: Arc<dyn Clock>) -> (FakeBackend, FakeControl, UnboundedReceiver<BackendEvent>) {
    let (tx, rx) = unbounded_channel();
    let shared = Arc::new(Shared { state: Mutex::new(State::default()), clock, events: tx });
    (FakeBackend { shared: shared.clone() }, FakeControl { shared }, rx)
}

impl AudioBackend for FakeBackend {
    fn load(&mut self, load: LoadId, source: Source, start: Position, play: bool) {
        let now = self.shared.clock.monotonic();
        {
            let mut s = self.shared.lock();
            s.preloaded = None;
            s.current = Some(Loaded { load, source, base: start, since: play.then_some(now) });
        }
        if play {
            self.shared.send(BackendEvent::Started { load });
        }
    }

    fn preload(&mut self, load: LoadId, source: Source) {
        self.shared.lock().preloaded = Some((load, source));
    }

    fn cancel_preload(&mut self) {
        self.shared.lock().preloaded = None;
    }

    fn play(&mut self) {
        let now = self.shared.clock.monotonic();
        if let Some(l) = self.shared.lock().current.as_mut().filter(|l| l.since.is_none()) {
            l.since = Some(now);
        }
    }

    fn pause(&mut self) {
        let mut s = self.shared.lock();
        let pos = s.current.as_ref().map(|l| self.shared.position_of(l));
        if let (Some(l), Some(pos)) = (s.current.as_mut(), pos) {
            l.base = pos;
            l.since = None;
        }
    }

    fn seek(&mut self, to: Position) {
        let now = self.shared.clock.monotonic();
        if let Some(l) = self.shared.lock().current.as_mut() {
            l.base = to;
            if l.since.is_some() {
                l.since = Some(now);
            }
        }
    }

    fn stop(&mut self) {
        let mut s = self.shared.lock();
        s.current = None;
        s.preloaded = None;
    }

    fn set_volume(&mut self, volume: Volume) {
        self.shared.lock().volume = Some(volume);
    }

    fn position(&self) -> Position {
        self.shared.lock().current.as_ref().map_or(Position(0), |l| self.shared.position_of(l))
    }
}

impl FakeControl {
    /// The current track reaches its end: the preload takes over without a gap
    /// ([`BackendEvent::Advanced`]), or playback ends ([`BackendEvent::Ended`]).
    pub fn finish(&self) {
        let now = self.shared.clock.monotonic();
        let event = {
            let mut s = self.shared.lock();
            let Some(cur) = s.current.take() else { return };
            let at = self.shared.position_of(&cur);
            if let Some((load, source)) = s.preloaded.take() {
                s.current = Some(Loaded { load, source, base: Position(0), since: Some(now) });
                BackendEvent::Advanced { from: cur.load, ended_at: at, load }
            } else {
                BackendEvent::Ended { load: cur.load, at }
            }
        };
        self.shared.send(event);
    }

    /// Send any event, as a backend thread could (tests of stale and odd events).
    pub fn emit(&self, event: BackendEvent) {
        self.shared.send(event);
    }

    /// The current track fails to play.
    pub fn fail(&self, error: &str) {
        let failed = {
            let mut s = self.shared.lock();
            s.current.take().map(|l| (l.load, self.shared.position_of(&l)))
        };
        if let Some((load, at)) = failed {
            self.shared.send(BackendEvent::Failed { load, at, error: error.to_owned() });
        }
    }

    /// What is loaded now, and whether it is playing.
    pub fn loaded(&self) -> Option<(LoadId, Source, bool)> {
        self.shared.lock().current.as_ref().map(|l| (l.load, l.source.clone(), l.since.is_some()))
    }

    pub fn preloaded(&self) -> Option<(LoadId, Source)> {
        self.shared.lock().preloaded.clone()
    }

    pub fn volume(&self) -> Option<Volume> {
        self.shared.lock().volume
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::time::UnixMs;

    use super::*;
    use crate::clock::ManualClock;

    #[test]
    fn position_follows_the_clock_while_playing_only() {
        let clock = ManualClock::new(UnixMs(0));
        let (mut b, ctl, mut rx) = fake(Arc::new(clock.clone()));
        b.load(LoadId(1), Source::Url("a".into()), Position(1_000), true);
        assert_eq!(rx.try_recv().unwrap(), BackendEvent::Started { load: LoadId(1) });
        clock.advance(Duration::from_secs(2));
        assert_eq!(b.position(), Position(3_000));
        b.pause();
        clock.advance(Duration::from_secs(5));
        assert_eq!(b.position(), Position(3_000));
        b.play();
        b.seek(Position(10_000));
        clock.advance(Duration::from_secs(1));
        assert_eq!(b.position(), Position(11_000));
        b.preload(LoadId(2), Source::Url("b".into()));
        ctl.finish();
        assert_eq!(
            rx.try_recv().unwrap(),
            BackendEvent::Advanced { from: LoadId(1), ended_at: Position(11_000), load: LoadId(2) }
        );
        ctl.finish();
        assert_eq!(rx.try_recv().unwrap(), BackendEvent::Ended { load: LoadId(2), at: Position(0) });
        assert_eq!(ctl.loaded(), None);
    }
}
