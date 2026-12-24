//! What chorus asks of YouTube, YouTube Music included: one budget for both, since they see one address, and that
//! address is shared with whatever else the person runs at home (DISCOVERY.md §4). All its numbers are here.
//!
//! * **People first.** Somebody waiting may ask at any time, evenly: [`STEADY`] calls a second after a burst of
//!   [`BURST`]. What somebody asked for without waiting (a download, the next song of a queue) and what chorus does
//!   by itself (look-ups, suggestions, the updater's canary) have so many calls an hour, the latter fewer, and none
//!   once an hour was busy.
//! * **Told off, it stops.** After "confirm you're not a bot" or a 429, everything nobody waits for pauses for
//!   [`PAUSE`], twice as long each time it happens again, up to [`PAUSE_MOST`]. Plays and searches are let through
//!   again one at a time, later and later ([`AGAIN_AFTER`]), until one works.
//! * **Kept.** The pause and the counts are in a small file beside the extractor's: a restart is no way round them.
//!
//! A call is one question to a provider (a search, a resolve, an album); each is about three requests to YouTube.
//! The rules are pure ([`State`], time passed in); [`Budget`] adds the clock and the file.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

use super::StreamError;
use super::guard::Priority;

/// Calls a second in the long run, and how many may come at once.
pub const STEADY: f64 = 1.0;
pub const BURST: f64 = 5.0;
/// Calls an hour that chorus makes by itself.
pub const BY_ITSELF: u32 = 12;
/// Calls an hour nobody waits for, those included: downloads and next songs.
pub const UNATTENDED: u32 = 100;
/// After this many calls of any kind in an hour, only somebody waiting may ask.
pub const BUSY: u32 = 250;
/// The first pause of what nobody waits for, and the longest.
pub const PAUSE: Duration = Duration::from_secs(30 * 60);
pub const PAUSE_MOST: Duration = Duration::from_secs(8 * 3600);
/// When a play or a search is tried again after the first, second… refusal in a row.
pub const AGAIN_AFTER: [Duration; 5] = [
    Duration::from_secs(60),
    Duration::from_secs(2 * 60),
    Duration::from_secs(5 * 60),
    Duration::from_secs(15 * 60),
    Duration::from_secs(30 * 60),
];
/// Pauses this long after the last refusal start from the beginning.
const FORGIVEN: Duration = Duration::from_secs(24 * 3600);
/// The same for the waits of somebody who pressed play: the bot check comes and goes, and two refusals hours apart
/// aren't in a row. Counted over a day, one refusal kept every song silent for half an hour.
const PLAYS_FORGIVEN: Duration = Duration::from_secs(3600);

/// Calls are counted in steps of five minutes, kept for a day.
const STEP_MS: i64 = 5 * 60 * 1000;
const HOUR: i64 = 12;
const DAY: i64 = 24 * HOUR;

/// Who a call is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Who {
    /// chorus itself: look-ups, suggestions, the canary.
    Itself,
    /// Somebody asked for it, and nobody waits: a download, the next song.
    Later,
    /// Somebody waits for it now.
    Person,
}

/// What is asked. YouTube may refuse one and answer the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// A stream to play.
    Play,
    /// Its catalogue: a search, an album, an artist.
    Look,
}

tokio::task_local! {
    static WHO: Who;
}

/// Run `work` as asked for by `who`. A task marker, since the calls are made deep in the provider adapters; it isn't
/// passed on to a task spawned inside: give that one [`who`] again.
pub async fn asked_by<F: Future>(who: Who, work: F) -> F::Output {
    WHO.scope(who, work).await
}

/// Who the running task asks for; somebody waiting when nobody said.
pub fn who() -> Who {
    WHO.try_with(|w| *w).unwrap_or_else(|_| match crate::extract::priority() {
        Priority::Interactive => Who::Person,
        Priority::Background => Who::Later,
    })
}

/// Whether YouTube refused chorus itself with this, rather than one video or one question.
pub fn is_refusal(e: &StreamError) -> bool {
    let (StreamError::Unavailable(_, m) | StreamError::Broken(_, m)) = e else { return false };
    refuses(m)
}

/// The same for a message (`handlers.py` `REFUSED`; the native client says "HTTP 429").
pub fn refuses(message: &str) -> bool {
    let m = message.to_lowercase();
    [
        "not a bot",
        "rate-limited by youtube",
        "try again later",
        "captcha",
        "too many requests",
        "http 429",
        "http error 429",
    ]
    .iter()
    .any(|s| m.contains(s))
}

/// How often somebody asked, in one step.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Step {
    person: u32,
    later: u32,
    itself: u32,
}

impl Step {
    const fn all(self) -> u32 {
        self.person + self.later + self.itself
    }
}

/// One of [`What`], as it was refused.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Refused {
    /// In a row.
    times: u32,
    /// Nobody asks before then.
    until: Option<UnixMs>,
    /// One was let through since, to find out whether it answers again.
    #[serde(default)]
    trying: bool,
}

/// The budget at one moment. Pure.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    steps: BTreeMap<i64, Step>,
    play: Refused,
    look: Refused,
    /// Pauses in a row, and what nobody waits for resumes then.
    pauses: u32,
    paused_until: Option<UnixMs>,
    refused_at: Option<UnixMs>,
    why: Option<String>,
    /// Tokens left, and when that was so.
    #[serde(skip)]
    tokens: Option<(f64, UnixMs)>,
}

/// What the budget says to a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Says {
    Go,
    /// Too many at once: go then.
    Wait(Duration),
    /// Not before then.
    No(UnixMs),
}

/// What the server page shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Spent {
    pub hour: u32,
    pub day: u32,
    /// Of the hour's, those nobody waited for, and how many of them an hour may have.
    pub hour_unattended: u32,
    pub paused_until: Option<UnixMs>,
    pub plays_until: Option<UnixMs>,
    pub why: Option<String>,
}

fn after(now: UnixMs, wait: Duration) -> UnixMs {
    UnixMs(now.0.saturating_add(i64::try_from(wait.as_millis()).unwrap_or(i64::MAX)))
}

impl State {
    fn sum(&self, now: UnixMs, steps: i64) -> Step {
        let from = now.0.div_euclid(STEP_MS) - steps + 1;
        self.steps.range(from..).fold(Step::default(), |a, (_, b)| Step {
            person: a.person + b.person,
            later: a.later + b.later,
            itself: a.itself + b.itself,
        })
    }

    fn refused(&mut self, what: What) -> &mut Refused {
        match what {
            What::Play => &mut self.play,
            What::Look => &mut self.look,
        }
    }

    /// Until when `who` can't ask `what`; `None`: it can.
    pub fn shut(&self, now: UnixMs, who: Who, what: What) -> Option<UnixMs> {
        let ahead = |t: Option<UnixMs>| t.filter(|t| *t > now);
        let refused = match what {
            What::Play => self.play,
            What::Look => self.look,
        };
        if let Some(until) = ahead(refused.until) {
            return Some(until);
        }
        if who < Who::Person {
            if let Some(until) = ahead(self.paused_until) {
                return Some(until);
            }
            let hour = self.sum(now, HOUR);
            let full = (who == Who::Itself && hour.itself >= BY_ITSELF)
                || hour.later + hour.itself >= UNATTENDED
                || hour.all() >= BUSY;
            if full {
                return Some(UnixMs((now.0.div_euclid(STEP_MS) + 1) * STEP_MS));
            }
        }
        None
    }

    /// May `who` ask `what` now? "Go" is counted.
    pub fn ask(&mut self, now: UnixMs, who: Who, what: What) -> Says {
        if let Some(until) = self.shut(now, who, what) {
            return Says::No(until);
        }
        let (tokens, at) = self.tokens.unwrap_or((BURST, now));
        #[expect(clippy::cast_precision_loss, reason = "a few seconds in milliseconds")]
        let since = now.0.saturating_sub(at.0).max(0) as f64 / 1000.0;
        let tokens = (tokens + since * STEADY).min(BURST);
        // A person always finds one left.
        let need = if who == Who::Person { 1.0 } else { 2.0 };
        if tokens < need {
            self.tokens = Some((tokens, now));
            return Says::Wait(Duration::from_secs_f64((need - tokens) / STEADY));
        }
        self.tokens = Some((tokens - 1.0, now));
        let step = now.0.div_euclid(STEP_MS);
        self.steps.retain(|s, _| *s > step - DAY);
        let count = self.steps.entry(step).or_default();
        match who {
            Who::Person => count.person += 1,
            Who::Later => count.later += 1,
            Who::Itself => count.itself += 1,
        }
        // While it is refused, one at a time finds out whether it answers again.
        let r = self.refused(what);
        if r.times > 0 {
            (r.until, r.trying) = (Some(after(now, AGAIN_AFTER[0])), true);
        }
        Says::Go
    }

    /// YouTube refused `what`: nobody asks for a while, and what nobody waits for pauses longer.
    pub fn told_off(&mut self, now: UnixMs, what: What, why: &str) {
        if self.refused_at.is_some_and(|t| after(t, FORGIVEN) < now) {
            self.pauses = 0;
        }
        if self.refused_at.is_some_and(|t| after(t, PLAYS_FORGIVEN) < now) {
            (self.play.times, self.look.times) = (0, 0);
        }
        self.refused_at = Some(now);
        self.why = Some(crate::http::clip(why));
        // Calls that were under way together are refused together: one refusal, one pause.
        let r = self.refused(what);
        if r.trying || r.until.is_none_or(|t| t <= now) {
            let step = usize::try_from(r.times).unwrap_or(usize::MAX).min(AGAIN_AFTER.len() - 1);
            *r =
                Refused { times: r.times.saturating_add(1), until: Some(after(now, AGAIN_AFTER[step])), trying: false };
        }
        if self.paused_until.is_none_or(|t| t <= now) {
            let pause = PAUSE.saturating_mul(1 << self.pauses.min(8)).min(PAUSE_MOST);
            self.pauses = self.pauses.saturating_add(1);
            self.paused_until = Some(after(now, pause));
        }
    }

    /// YouTube answered `what`. The pause of what nobody waits for runs out by itself.
    pub fn answered(&mut self, now: UnixMs, what: What) -> bool {
        let r = self.refused(what);
        let was = r.times > 0;
        *r = Refused::default();
        // Fine again, and no pause left: the next refusal is a first one.
        if self.pauses > 0 && self.paused_until.is_none_or(|t| after(t, PAUSE) <= now) {
            (self.pauses, self.why) = (0, None);
            return true;
        }
        was
    }

    pub fn spent(&self, now: UnixMs) -> Spent {
        let (hour, day) = (self.sum(now, HOUR), self.sum(now, DAY));
        let ahead = |t: Option<UnixMs>| t.filter(|t| *t > now);
        Spent {
            hour: hour.all(),
            day: day.all(),
            hour_unattended: hour.later + hour.itself,
            paused_until: ahead(self.paused_until),
            plays_until: ahead(self.play.until).filter(|_| self.play.times > 0),
            why: self.why.clone().filter(|_| ahead(self.paused_until).is_some() || self.play.times > 0),
        }
    }
}

/// The budget with its file. One for the process ([`share`]), so that every way to YouTube finds it.
#[derive(Debug)]
pub struct Budget {
    state: Mutex<(State, UnixMs)>,
    file: Option<PathBuf>,
}

/// Counts are written down this often; a refusal at once.
const WRITTEN_EVERY_MS: i64 = 60 * 1000;
/// A person's call waits this long for its turn, then says so.
const MOST_WAIT: Duration = Duration::from_secs(8);

static SHARED: OnceLock<Arc<Budget>> = OnceLock::new();

/// The process's budget, kept in `file`. The first call decides.
pub fn share(file: PathBuf) -> Arc<Budget> {
    SHARED.get_or_init(|| Arc::new(Budget::open(Some(file)))).clone()
}

/// Whether the running task may ask YouTube's catalogue now: a look-up started without it would only write a song
/// off as not found.
pub fn may_look() -> bool {
    shared().is_none_or(|b| b.shut(who(), What::Look).is_none())
}

/// The process's budget, when there is one.
pub fn shared() -> Option<Arc<Budget>> {
    SHARED.get().cloned()
}

impl Budget {
    pub fn open(file: Option<PathBuf>) -> Self {
        let kept = file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok());
        Self { state: Mutex::new((kept.unwrap_or_default(), UnixMs(0))), file }
    }

    fn with<R>(&self, f: impl FnOnce(&mut State, UnixMs) -> (R, bool)) -> R {
        let now = crate::http::now();
        let (out, write) = {
            let mut s = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let (out, at_once) = f(&mut s.0, now);
            let due = at_once || now.0 - s.1.0 > WRITTEN_EVERY_MS;
            if due {
                s.1 = now;
            }
            (out, due.then(|| serde_json::to_vec(&s.0)))
        };
        if let (Some(file), Some(Ok(bytes))) = (&self.file, write) {
            // Beside it first: a crash must not leave half a file, which would read as an empty budget.
            let part = file.with_extension("part");
            if let Err(e) = std::fs::write(&part, bytes).and_then(|()| std::fs::rename(&part, file)) {
                tracing::warn!("the YouTube budget could not be written down: {e}");
            }
        }
        out
    }

    /// Wait for a turn, or hear until when there is none.
    pub async fn turn(&self, who: Who, what: What) -> Result<(), UnixMs> {
        let mut waited = Duration::ZERO;
        loop {
            match self.with(|s, now| (s.ask(now, who, what), false)) {
                Says::Go => return Ok(()),
                Says::No(until) => return Err(until),
                Says::Wait(wait) if who == Who::Person && waited + wait > MOST_WAIT => {
                    return Err(after(crate::http::now(), wait));
                }
                Says::Wait(wait) => {
                    waited += wait;
                    tokio::time::sleep(wait).await;
                }
            }
        }
    }

    /// Until when `who` can't ask `what`; `None`: it can.
    pub fn shut(&self, who: Who, what: What) -> Option<UnixMs> {
        self.with(|s, now| (s.shut(now, who, what), false))
    }

    /// Note how a call went.
    pub fn note<T>(&self, what: What, out: &Result<T, StreamError>) {
        match out {
            Err(e) if is_refusal(e) => self.told_off(what, &e.to_string()),
            Ok(_) | Err(StreamError::NotFound | StreamError::Withheld(..)) => {
                self.with(|s, now| ((), s.answered(now, what)));
            }
            Err(_) => {}
        }
    }

    /// YouTube refused a call: the pauses begin.
    pub fn told_off(&self, what: What, why: &str) {
        self.with(|s, now| {
            s.told_off(now, what, why);
            ((), true)
        });
        let spent = self.spent();
        tracing::warn!(why, hour = spent.hour, day = spent.day, "YouTube refuses this address: asking less");
    }

    pub fn spent(&self) -> Spent {
        self.with(|s, now| (s.spent(now), false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;

    fn at(minutes: i64) -> UnixMs {
        UnixMs(1_800_000_000_000 + minutes * MIN)
    }

    #[test]
    fn a_refusal_pauses_what_nobody_waits_for_longer_each_time() {
        let mut s = State::default();
        s.told_off(at(0), What::Play, "Sign in to confirm you're not a bot");
        assert_eq!(s.ask(at(1), Who::Later, What::Look), Says::No(at(30)));
        assert_eq!(s.ask(at(0), Who::Person, What::Play), Says::No(at(1)));
        assert_eq!(s.ask(at(0), Who::Person, What::Look), Says::Go, "its search still answers");
        s.told_off(at(1), What::Play, "not a bot");
        assert_eq!(s.ask(at(2), Who::Person, What::Play), Says::No(at(3)), "later each time");
        assert_eq!(s.ask(at(2), Who::Itself, What::Look), Says::No(at(30)), "one pause for calls refused together");
        s.told_off(at(31), What::Play, "not a bot");
        assert_eq!(s.ask(at(40), Who::Itself, What::Look), Says::No(at(91)));
    }

    #[test]
    fn plays_refused_together_wait_as_after_one() {
        let mut s = State::default();
        for _ in 0..5 {
            s.told_off(at(0), What::Play, "not a bot");
        }
        assert_eq!(s.ask(at(1), Who::Person, What::Play), Says::Go, "a minute, not half an hour");
        s.told_off(at(1), What::Play, "not a bot");
        assert_eq!(s.ask(at(2), Who::Person, What::Play), Says::No(at(3)), "the one that tried counts");
    }

    #[test]
    fn a_refusal_hours_later_is_a_first_one_for_a_play() {
        let mut s = State::default();
        for hour in 0..6 {
            s.told_off(at(hour * 120), What::Play, "not a bot");
        }
        assert_eq!(s.ask(at(601), Who::Person, What::Play), Says::Go, "a minute, not half an hour");
        assert!(matches!(s.ask(at(601), Who::Itself, What::Look), Says::No(_)), "the rest pauses longer each time");
    }

    #[test]
    fn a_play_that_works_ends_the_waiting() {
        let mut s = State::default();
        s.told_off(at(0), What::Play, "not a bot");
        assert_eq!(s.ask(at(2), Who::Person, What::Play), Says::Go);
        assert!(matches!(s.ask(at(2), Who::Person, What::Play), Says::No(_)), "one at a time finds out");
        s.answered(at(2), What::Play);
        assert_eq!(s.ask(at(2), Who::Person, What::Play), Says::Go);
        assert!(matches!(s.ask(at(2), Who::Later, What::Play), Says::No(_)));
    }

    #[test]
    fn chorus_itself_gives_way_first() {
        let mut s = State::default();
        let mut asked = 0;
        for i in 0..50 {
            asked += u32::from(s.ask(UnixMs(at(0).0 + i * 5_000), Who::Itself, What::Look) == Says::Go);
        }
        assert_eq!(asked, BY_ITSELF);
        assert_eq!(s.ask(at(5), Who::Later, What::Play), Says::Go);
        assert!(matches!(s.ask(at(5), Who::Itself, What::Look), Says::No(_)));
        assert_eq!(s.ask(at(120), Who::Itself, What::Look), Says::Go, "another hour");
    }

    #[test]
    fn a_burst_is_spread_out() {
        let mut s = State::default();
        for _ in 0..5 {
            assert_eq!(s.ask(at(0), Who::Person, What::Look), Says::Go);
        }
        assert!(matches!(s.ask(at(0), Who::Person, What::Look), Says::Wait(_)));
    }

    #[test]
    fn a_restart_keeps_the_pause() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("budget.json");
        Budget::open(Some(file.clone())).told_off(What::Look, "HTTP 429");
        assert!(Budget::open(Some(file)).spent().paused_until.is_some());
    }
}
