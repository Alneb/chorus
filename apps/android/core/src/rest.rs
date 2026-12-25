//! The sleep timer on the phone: client-core's rules ([`chorus_client_core::sleep`]), looked at while it is set.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use chorus_client_core::now;
use chorus_client_core::sleep::{Playing, Sleep, SleepTimer};
use tokio::sync::Notify;

use crate::app::Chorus;
use crate::live::Live;
use crate::steer::Ask;

/// Shorter than the margin the timer leaves before a song's end.
const LOOK: Duration = Duration::from_millis(250);

#[derive(Clone, Default)]
pub struct Rest {
    timer: Arc<Mutex<SleepTimer>>,
    set: Arc<Notify>,
    /// It said to pause since the last interruption began.
    said_so: Arc<AtomicBool>,
}

impl Rest {
    fn timer(&self) -> MutexGuard<'_, SleepTimer> {
        self.timer.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Something the sleep timer can be set to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RestChoice {
    pub name: String,
    pub chosen: bool,
}

#[uniffi::export]
impl Chorus {
    pub fn rest_choices(&self) -> Vec<RestChoice> {
        let now = self.live().map_or(Sleep::Off, |l| l.rest.timer().choice());
        Sleep::ALL.iter().map(|s| RestChoice { name: name(*s), chosen: *s == now }).collect()
    }

    /// Set the sleep timer to a choice of [`Self::rest_choices`], by its place there.
    pub fn rest_after(&self, choice: u32) {
        let Some(live) = self.live() else { return };
        let Some(choice) = usize::try_from(choice).ok().and_then(|i| Sleep::ALL.get(i)) else { return };
        live.rest.timer().set(*choice, live.session.clock.monotonic(), playing(&live));
        live.rest.set.notify_one();
    }

    /// "14 min" while it goes by time, "after this song"; `None` when it is off.
    pub fn resting(&self) -> Option<String> {
        let live = self.live()?;
        let timer = *live.rest.timer();
        said(&timer, live.session.clock.monotonic())
    }

    /// Pause for a call, or for another app that soon gives the sound back.
    pub fn interrupt(&self) {
        if let Some(live) = self.live() {
            live.rest.said_so.store(false, Ordering::Relaxed);
        }
        self.pause();
    }

    /// The interruption is over: go on, unless the sleep timer ran out meanwhile.
    pub fn go_on(&self) {
        if self.live().is_some_and(|l| l.rest.said_so.swap(false, Ordering::Relaxed)) {
            return;
        }
        self.resume_playing();
    }
}

fn name(choice: Sleep) -> String {
    match choice {
        Sleep::Off => "Off".to_owned(),
        Sleep::Minutes(m) => format!("In {m} minutes"),
        Sleep::EndOfTrack => "When this song ends".to_owned(),
    }
}

fn said(timer: &SleepTimer, now: Duration) -> Option<String> {
    match timer.choice() {
        Sleep::Off => None,
        Sleep::Minutes(_) => timer.minutes_left(now).map(|m| format!("{m} min")),
        Sleep::EndOfTrack => Some("after this song".to_owned()),
    }
}

fn playing(live: &Live) -> Playing {
    let snapshot = live.snapshots.borrow();
    let length = snapshot.queue.current_track().and_then(|t| live.shelf().song(t)).map(|s| s.duration_ms);
    let at = snapshot.position_now(live.session.clock.as_ref()).0;
    Playing {
        entry: snapshot.queue.current(),
        left: length.filter(|l| *l > 0).map(|l| Duration::from_millis(l.saturating_sub(at))),
    }
}

/// Pause when the timer says so. What plays on another device goes on: the timer is this phone's.
pub async fn watch(live: Live) {
    loop {
        if live.rest.timer().choice() == Sleep::Off {
            live.rest.set.notified().await;
        }
        tokio::time::sleep(LOOK).await;
        let due = live.rest.timer().due(live.session.clock.monotonic(), playing(&live));
        if due {
            live.rest.said_so.store(true, Ordering::Relaxed);
        }
        if due && !now::elsewhere(&live.snapshots.borrow(), &live.connect.borrow()) {
            live.ask(Ask::Pause);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_how_long_is_left_and_nothing_when_off() {
        let nothing = Playing { entry: None, left: None };
        let mut timer = SleepTimer::default();
        assert_eq!(said(&timer, Duration::ZERO), None);
        timer.set(Sleep::Minutes(15), Duration::ZERO, nothing);
        assert_eq!(said(&timer, Duration::from_secs(61)).as_deref(), Some("14 min"));
        assert_eq!(timer.set(Sleep::EndOfTrack, Duration::ZERO, nothing), Sleep::Off, "no song to wait for");
        assert_eq!((name(Sleep::ALL[0]), name(Sleep::ALL[1])), ("Off".to_owned(), "In 15 minutes".to_owned()));
    }
}
