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
//! * **Cookies.** With cookies an administrator uploaded, what a person plays or downloads isn't stopped by a bot
//!   check YouTube gave a stranger ([`Session`]): those are asked with the cookies. chorus itself never is.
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

use super::guard::Priority;
use super::{Cause, StreamError};
use crate::extract::cookies::CookieFolder;

/// Calls a second in the long run, and how many may come at once.
pub const STEADY: f64 = 1.0;
pub const BURST: f64 = 5.0;
/// Searches and pages somebody waits for come at [`STEADY`] up to this many calls of people an hour, then at
/// [`SLOWED`]: that many are a script's, and YouTube refuses the server for everybody (2026-12-26: 1,750 in 35 minutes).
/// Plays aren't slowed.
pub const MANY: u32 = 400;
pub const SLOWED: f64 = 0.1;
/// Calls an hour that chorus makes by itself, after which it asks for no stream.
pub const BY_ITSELF: u32 = 12;
/// The same for the catalogue, which YouTube tells strangers what it refuses them as streams: where the pictures, albums
/// and artists of streamed songs come from. With [`BY_ITSELF`] for these too, 49 artists of 1,000 had been asked about in
/// five days, and the lists of albums never.
pub const LOOKS_BY_ITSELF: u32 = 36;
/// The same for the passes that find the songs of playlists and listens, counted on their own: out of one share with the
/// artists and albums they got one song an hour, and 7,000 waited (2026-12-30).
pub const SONGS_BY_ITSELF: u32 = 24;
/// Calls an hour nobody waits for, those included: downloads and next songs.
pub const UNATTENDED: u32 = 140;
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
    /// chorus itself too: the passes that find the songs of playlists and listens.
    Songs,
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

/// As whom YouTube would be asked, should it refuse a stranger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Session {
    Stranger,
    /// With the uploaded cookies.
    Account,
}

/// Whom a refusal stops, the widest last.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stops {
    /// A bot check: whoever asks without cookies.
    Strangers,
    /// A bot check in spite of the cookies.
    Accounts,
    /// Too many requests from this address.
    #[default]
    Everybody,
}

impl Stops {
    fn of(session: Session, why: &str) -> Self {
        match session {
            _ if !bot_check(why) => Self::Everybody,
            Session::Stranger => Self::Strangers,
            Session::Account => Self::Accounts,
        }
    }

    fn stops(self, session: Session) -> bool {
        session == Session::Stranger || self > Self::Strangers
    }
}

tokio::task_local! {
    static WHO: Who;
    static AS_STRANGER: ();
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

/// Whether the running task asks for a person, waiting or not: a play or a download, no look-up and no guess at what
/// plays next. Only these may use the uploaded cookies.
pub fn for_a_person() -> bool {
    who() > Who::Songs && crate::extract::priority() == Priority::Interactive
}

/// Run `work` without the uploaded cookies, whoever it is for: something else is tried before them.
pub async fn as_stranger<F: Future>(work: F) -> F::Output {
    AS_STRANGER.scope((), work).await
}

/// Whether the running task may use the uploaded cookies.
pub fn may_use_cookies() -> bool {
    for_a_person() && AS_STRANGER.try_with(|()| ()).is_err()
}

/// Whether the service refuses this server, now or since a moment ago.
pub fn keeps_out(e: &StreamError) -> bool {
    let no_site_either = matches!(e, StreamError::Unavailable(_, m) if Cause::of(m) == Cause::NoSiteEither);
    let paused = matches!(e, StreamError::CircuitOpen(_, _, Cause::Limited | Cause::NoSiteEither));
    is_refusal(e) || paused || no_site_either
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

/// YouTube asks for a sign-in, which is about the session, and not only about the address.
fn bot_check(why: &str) -> bool {
    why.to_lowercase().replace('\u{2019}', "'").contains("not a bot")
}

/// How often somebody asked, in one step.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Step {
    person: u32,
    later: u32,
    itself: u32,
    #[serde(default)]
    songs: u32,
}

impl Step {
    const fn by_itself(self) -> u32 {
        self.itself + self.songs
    }

    const fn all(self) -> u32 {
        self.person + self.later + self.by_itself()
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
    #[serde(default)]
    stops: Stops,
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
    pause_stops: Stops,
    /// Only streams pause: it was a stream that wanted a sign-in, and the catalogue wants none.
    pause_of_plays: bool,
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

pub(super) fn after(now: UnixMs, wait: Duration) -> UnixMs {
    UnixMs(now.0.saturating_add(i64::try_from(wait.as_millis()).unwrap_or(i64::MAX)))
}

impl State {
    fn sum(&self, now: UnixMs, steps: i64) -> Step {
        let from = now.0.div_euclid(STEP_MS) - steps + 1;
        self.steps.range(from..).fold(Step::default(), |a, (_, b)| Step {
            person: a.person + b.person,
            later: a.later + b.later,
            itself: a.itself + b.itself,
            songs: a.songs + b.songs,
        })
    }

    fn refused(&mut self, what: What) -> &mut Refused {
        match what {
            What::Play => &mut self.play,
            What::Look => &mut self.look,
        }
    }

    /// Until when nobody asks `what` as `session`, after a refusal.
    fn refusing(&self, now: UnixMs, what: What, session: Session) -> Option<UnixMs> {
        let refused = match what {
            What::Play => self.play,
            What::Look => self.look,
        };
        refused.until.filter(|t| *t > now && refused.stops.stops(session))
    }

    /// Until when nobody asks `what` unless somebody waits for it.
    fn pausing(&self, now: UnixMs, what: What) -> Option<UnixMs> {
        self.paused_until.filter(|t| *t > now && (what == What::Play || !self.pause_of_plays))
    }

    /// Until when `who` can't ask `what`; `None`: it can.
    pub fn shut(&self, now: UnixMs, who: Who, what: What, session: Session) -> Option<UnixMs> {
        if let Some(until) = self.refusing(now, what, session) {
            return Some(until);
        }
        if who < Who::Person {
            if let Some(until) = self.pausing(now, what).filter(|_| self.pause_stops.stops(session)) {
                return Some(until);
            }
            let hour = self.sum(now, HOUR);
            let full = match (who, what) {
                (Who::Itself, What::Look) => hour.itself >= LOOKS_BY_ITSELF,
                (Who::Songs, What::Look) => hour.songs >= SONGS_BY_ITSELF,
                (Who::Itself | Who::Songs, What::Play) => hour.by_itself() >= BY_ITSELF,
                (Who::Later | Who::Person, _) => false,
            } || hour.later + hour.by_itself() >= UNATTENDED
                || hour.all() >= BUSY;
            if full {
                return Some(UnixMs((now.0.div_euclid(STEP_MS) + 1) * STEP_MS));
            }
        }
        None
    }

    /// May `who` ask `what` now? "Go" is counted.
    pub fn ask(&mut self, now: UnixMs, who: Who, what: What, session: Session) -> Says {
        if let Some(until) = self.shut(now, who, what, session) {
            return Says::No(until);
        }
        let (tokens, at) = self.tokens.unwrap_or((BURST, now));
        #[expect(clippy::cast_precision_loss, reason = "a few seconds in milliseconds")]
        let since = now.0.saturating_sub(at.0).max(0) as f64 / 1000.0;
        let slowed = what == What::Look && self.sum(now, HOUR).person >= MANY;
        let steady = if slowed { SLOWED } else { STEADY };
        let tokens = (tokens + since * steady).min(BURST);
        // A person always finds one left.
        let need = if who == Who::Person { 1.0 } else { 2.0 };
        if tokens < need {
            self.tokens = Some((tokens, now));
            return Says::Wait(Duration::from_secs_f64((need - tokens) / steady));
        }
        self.tokens = Some((tokens - 1.0, now));
        let step = now.0.div_euclid(STEP_MS);
        self.steps.retain(|s, _| *s > step - DAY);
        let count = self.steps.entry(step).or_default();
        match who {
            Who::Person => count.person += 1,
            Who::Later => count.later += 1,
            Who::Itself => count.itself += 1,
            Who::Songs => count.songs += 1,
        }
        // While it is refused, one at a time finds out whether it answers again.
        let r = self.refused(what);
        if r.times > 0 && r.stops.stops(session) {
            (r.until, r.trying) = (Some(after(now, AGAIN_AFTER[0])), true);
        }
        Says::Go
    }

    /// YouTube refused `what`: nobody asks for a while, and what nobody waits for pauses longer.
    pub fn told_off(&mut self, now: UnixMs, what: What, session: Session, why: &str) {
        let stops = Stops::of(session, why);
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
        // The cookies refused in a stranger's pause are news: that pause didn't stop them.
        let news = stops > Stops::Strangers && r.stops == Stops::Strangers;
        if r.trying || news || r.until.is_none_or(|t| t <= now) {
            let step = usize::try_from(r.times).unwrap_or(usize::MAX).min(AGAIN_AFTER.len() - 1);
            let until = Some(after(now, AGAIN_AFTER[step]));
            *r = Refused { times: r.times.saturating_add(1), until, trying: false, stops };
        }
        r.stops = r.stops.max(stops);
        let of_plays = what == What::Play && stops < Stops::Everybody;
        if self.paused_until.is_none_or(|t| t <= now) {
            self.pause_of_plays = of_plays;
            let pause = PAUSE.saturating_mul(1 << self.pauses.min(8)).min(PAUSE_MOST);
            self.pauses = self.pauses.saturating_add(1);
            (self.paused_until, self.pause_stops) = (Some(after(now, pause)), stops);
        }
        self.pause_stops = self.pause_stops.max(stops);
        self.pause_of_plays &= of_plays;
    }

    /// Other cookies were uploaded: a bot check until now, YouTube's last word, was none of theirs. The pauses go on
    /// for whoever asks without them.
    pub fn other_cookies(&mut self) {
        if self.why.as_deref().is_some_and(bot_check) {
            (self.play.stops, self.pause_stops) = (Stops::Strangers, Stops::Strangers);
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

    /// `plays`: as whom a person's play would be asked.
    pub fn spent(&self, now: UnixMs, plays: Session) -> Spent {
        let (hour, day) = (self.sum(now, HOUR), self.sum(now, DAY));
        let ahead = |t: Option<UnixMs>| t.filter(|t| *t > now);
        Spent {
            hour: hour.all(),
            day: day.all(),
            hour_unattended: hour.later + hour.by_itself(),
            paused_until: ahead(self.paused_until),
            plays_until: ahead(self.play.until).filter(|_| self.play.times > 0 && self.play.stops.stops(plays)),
            why: self.why.clone().filter(|_| ahead(self.paused_until).is_some() || self.play.times > 0),
        }
    }
}

/// The budget with its file. One for the process ([`share`]), so that every way to YouTube finds it.
#[derive(Debug)]
pub struct Budget {
    state: Mutex<(State, UnixMs)>,
    file: Option<PathBuf>,
    /// Where uploaded cookies are.
    cookies: Option<CookieFolder>,
}

/// Counts are written down this often; a refusal at once.
const WRITTEN_EVERY_MS: i64 = 60 * 1000;
/// A person's call waits this long for its turn, then says so.
const MOST_WAIT: Duration = Duration::from_secs(8);

static SHARED: OnceLock<Arc<Budget>> = OnceLock::new();

/// The process's budget, kept in `file`, which looks for uploaded cookies in `cookies`. The first call decides.
pub fn share(file: PathBuf, cookies: CookieFolder) -> Arc<Budget> {
    SHARED.get_or_init(|| Arc::new(Budget::open(Some(file)).with_cookies(cookies))).clone()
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
        Self { state: Mutex::new((kept.unwrap_or_default(), UnixMs(0))), file, cookies: None }
    }

    #[must_use]
    pub fn with_cookies(mut self, cookies: CookieFolder) -> Self {
        self.cookies = Some(cookies);
        self
    }

    /// As whom YouTube is asked `what` for `who` if it refuses a stranger: with the cookies only for a stream that
    /// a person asked for ([`for_a_person`]).
    pub fn session(&self, who: Who, what: What) -> Session {
        let persons = who != Who::Itself && crate::extract::priority() == Priority::Interactive;
        let stranger = AS_STRANGER.try_with(|()| ()).is_ok();
        if what == What::Play && persons && !stranger { self.plays() } else { Session::Stranger }
    }

    /// As whom a person's play is asked.
    fn plays(&self) -> Session {
        if self.cookies.as_ref().is_some_and(CookieFolder::usable) { Session::Account } else { Session::Stranger }
    }

    /// Other cookies were uploaded ([`State::other_cookies`]): what is played or downloaded is asked with them now.
    pub fn other_cookies(&self) {
        self.with(|s, _| {
            s.other_cookies();
            ((), true)
        });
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
    pub async fn turn(&self, who: Who, what: What, session: Session) -> Result<(), UnixMs> {
        let mut waited = Duration::ZERO;
        loop {
            match self.with(|s, now| (s.ask(now, who, what, session), false)) {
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
        let session = self.session(who, what);
        self.with(|s, now| (s.shut(now, who, what, session), false))
    }

    /// Whether it is a refusal that keeps `session` from asking `what`, and not the counts.
    pub fn is_refused(&self, what: What, session: Session) -> bool {
        self.with(|s, now| (s.pausing(now, what).or(s.refusing(now, what, session)).is_some(), false))
    }

    /// Until when YouTube isn't asked for somebody who waits, after a refusal.
    pub fn refused_until(&self) -> Option<UnixMs> {
        [What::Play, What::Look].into_iter().filter_map(|what| self.shut(Who::Person, what)).max()
    }

    /// Note how a call went.
    pub fn note<T>(&self, what: What, session: Session, out: &Result<T, StreamError>) {
        match out {
            Err(e) if is_refusal(e) => self.told_off(what, session, &e.to_string()),
            Ok(_) | Err(StreamError::NotFound | StreamError::Withheld(..)) => {
                self.with(|s, now| ((), s.answered(now, what)));
            }
            Err(_) => {}
        }
    }

    /// YouTube refused a call: the pauses begin.
    pub fn told_off(&self, what: What, session: Session, why: &str) {
        self.with(|s, now| {
            s.told_off(now, what, session, why);
            ((), true)
        });
        let spent = self.spent();
        tracing::warn!(why, hour = spent.hour, day = spent.day, "YouTube refuses this address: asking less");
    }

    pub fn spent(&self) -> Spent {
        let plays = self.plays();
        self.with(|s, now| (s.spent(now, plays), false))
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
        s.told_off(at(0), What::Play, Session::Stranger, "Sign in to confirm you're not a bot");
        assert_eq!(s.ask(at(1), Who::Later, What::Play, Session::Stranger), Says::No(at(30)));
        assert_eq!(s.ask(at(0), Who::Person, What::Play, Session::Stranger), Says::No(at(1)));
        assert_eq!(s.ask(at(0), Who::Person, What::Look, Session::Stranger), Says::Go, "its search still answers");
        s.told_off(at(1), What::Play, Session::Stranger, "not a bot");
        assert_eq!(s.ask(at(2), Who::Person, What::Play, Session::Stranger), Says::No(at(3)), "later each time");
        assert_eq!(
            s.ask(at(4), Who::Itself, What::Play, Session::Stranger),
            Says::No(at(30)),
            "one pause for calls refused together"
        );
        s.told_off(at(31), What::Play, Session::Stranger, "not a bot");
        assert_eq!(s.ask(at(40), Who::Itself, What::Play, Session::Stranger), Says::No(at(91)));
    }

    /// The catalogue answered all the while, and nobody asked it for days: a stream was refused every few hours.
    #[test]
    fn a_stream_that_wants_a_sign_in_does_not_pause_the_catalogue() {
        let mut s = State::default();
        s.told_off(at(0), What::Play, Session::Stranger, "not a bot");
        assert_eq!(s.ask(at(1), Who::Itself, What::Look, Session::Stranger), Says::Go);
        s.told_off(at(2), What::Look, Session::Stranger, "not a bot");
        assert_eq!(s.shut(at(5), Who::Itself, What::Look, Session::Stranger), Some(at(30)), "refused itself");

        let mut limited = State::default();
        limited.told_off(at(0), What::Play, Session::Stranger, "HTTP Error 429");
        assert_eq!(
            limited.shut(at(1), Who::Later, What::Look, Session::Stranger),
            Some(at(30)),
            "too many of any kind"
        );
    }

    #[test]
    fn plays_refused_together_wait_as_after_one() {
        let mut s = State::default();
        for _ in 0..5 {
            s.told_off(at(0), What::Play, Session::Stranger, "not a bot");
        }
        assert_eq!(s.ask(at(1), Who::Person, What::Play, Session::Stranger), Says::Go, "a minute, not half an hour");
        s.told_off(at(1), What::Play, Session::Stranger, "not a bot");
        assert_eq!(
            s.ask(at(2), Who::Person, What::Play, Session::Stranger),
            Says::No(at(3)),
            "the one that tried counts"
        );
    }

    #[test]
    fn a_refusal_hours_later_is_a_first_one_for_a_play() {
        let mut s = State::default();
        for hour in 0..6 {
            s.told_off(at(hour * 120), What::Play, Session::Stranger, "not a bot");
        }
        assert_eq!(s.ask(at(601), Who::Person, What::Play, Session::Stranger), Says::Go, "a minute, not half an hour");
        assert!(
            matches!(s.ask(at(601), Who::Itself, What::Play, Session::Stranger), Says::No(_)),
            "the rest pauses longer each time"
        );
    }

    #[test]
    fn a_play_that_works_ends_the_waiting() {
        let mut s = State::default();
        s.told_off(at(0), What::Play, Session::Stranger, "not a bot");
        assert_eq!(s.ask(at(2), Who::Person, What::Play, Session::Stranger), Says::Go);
        assert!(
            matches!(s.ask(at(2), Who::Person, What::Play, Session::Stranger), Says::No(_)),
            "one at a time finds out"
        );
        s.answered(at(2), What::Play);
        assert_eq!(s.ask(at(2), Who::Person, What::Play, Session::Stranger), Says::Go);
        assert!(matches!(s.ask(at(2), Who::Later, What::Play, Session::Stranger), Says::No(_)));
    }

    #[test]
    fn chorus_itself_gives_way_first() {
        let mut s = State::default();
        let mut asked = 0;
        for i in 0..200 {
            asked +=
                u32::from(s.ask(UnixMs(at(0).0 + i * 5_000), Who::Itself, What::Look, Session::Stranger) == Says::Go);
        }
        assert_eq!(asked, LOOKS_BY_ITSELF);
        assert!(matches!(s.ask(at(20), Who::Itself, What::Play, Session::Stranger), Says::No(_)), "nor a stream");
        assert_eq!(s.ask(at(5), Who::Later, What::Play, Session::Stranger), Says::Go);
        assert!(matches!(s.ask(at(5), Who::Itself, What::Look, Session::Stranger), Says::No(_)));
        assert_eq!(s.ask(at(120), Who::Itself, What::Look, Session::Stranger), Says::Go, "another hour");
    }

    /// The jobs for artists and albums ask in bursts, and took the whole hour each time.
    #[test]
    fn the_songs_of_listens_have_a_share_nothing_else_takes() {
        let mut s = State::default();
        let mut asked = |who, from: i64| {
            let ask = |i: i64| s.ask(UnixMs(at(from).0 + i * 5_000), who, What::Look, Session::Stranger) == Says::Go;
            u32::try_from((0..200).map(ask).filter(|went| *went).count()).unwrap()
        };
        assert_eq!(asked(Who::Itself, 0), LOOKS_BY_ITSELF);
        assert_eq!(asked(Who::Songs, 20), SONGS_BY_ITSELF);
    }

    #[test]
    fn a_burst_is_spread_out() {
        let mut s = State::default();
        for _ in 0..5 {
            assert_eq!(s.ask(at(0), Who::Person, What::Look, Session::Stranger), Says::Go);
        }
        assert!(matches!(s.ask(at(0), Who::Person, What::Look, Session::Stranger), Says::Wait(_)));
    }

    #[test]
    fn a_script_is_slowed_and_a_play_is_not() {
        let mut s = State::default();
        let step = at(0).0.div_euclid(STEP_MS);
        s.steps.insert(step, Step { person: MANY, ..Step::default() });
        s.tokens = Some((0.0, at(0)));
        let wait = |says| match says {
            Says::Wait(w) => w.as_secs(),
            _ => 0,
        };
        assert_eq!(wait(s.clone().ask(at(0), Who::Person, What::Look, Session::Stranger)), 10);
        assert_eq!(wait(s.ask(at(0), Who::Person, What::Play, Session::Stranger)), 1);
    }

    #[test]
    fn a_restart_keeps_the_pause() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("budget.json");
        Budget::open(Some(file.clone())).told_off(What::Look, Session::Stranger, "HTTP 429");
        assert!(Budget::open(Some(file)).spent().paused_until.is_some());
    }

    const BOT: &str = "Sign in to confirm you\u{2019}re not a bot";

    #[test]
    fn a_strangers_bot_check_does_not_stop_who_has_cookies() {
        let mut s = State::default();
        s.told_off(at(0), What::Play, Session::Stranger, BOT);
        for _ in 0..2 {
            assert_eq!(s.ask(at(0), Who::Person, What::Play, Session::Account), Says::Go, "not one at a time either");
        }
        assert_eq!(s.ask(at(0), Who::Later, What::Play, Session::Account), Says::Go);
        assert_eq!(s.shut(at(0), Who::Person, What::Play, Session::Stranger), Some(at(1)));
        assert_eq!(s.shut(at(1), Who::Itself, What::Play, Session::Stranger), Some(at(30)));
        assert_eq!(s.spent(at(0), Session::Stranger).plays_until, Some(at(1)));
        assert_eq!(s.spent(at(0), Session::Account).plays_until, None);
    }

    #[test]
    fn a_bot_check_answered_with_cookies_is_an_answer() {
        let mut s = State::default();
        assert_eq!(s.ask(at(0), Who::Person, What::Play, Session::Account), Says::Go);
        s.answered(at(0), What::Play);
        assert_eq!(s, State { steps: s.steps.clone(), tokens: s.tokens, ..State::default() });
    }

    #[test]
    fn refused_cookies_and_a_rate_limit_stop_everybody() {
        for (session, why) in [(Session::Account, BOT), (Session::Stranger, "HTTP Error 429: Too Many Requests")] {
            let mut s = State::default();
            s.told_off(at(0), What::Play, Session::Stranger, BOT);
            s.told_off(at(0), What::Play, session, why);
            assert_eq!(s.shut(at(1), Who::Person, What::Play, Session::Account), Some(at(2)), "{why}");
            assert_eq!(s.shut(at(3), Who::Later, What::Play, Session::Account), Some(at(30)), "{why}");
        }
    }

    #[test]
    fn an_upload_ends_a_bot_checks_pause_for_a_person_alone() {
        // Written down before there were cookies: whom it stopped wasn't said.
        let mut old = State::default();
        old.told_off(at(0), What::Play, Session::Stranger, BOT);
        let mut json = serde_json::to_value(&old).unwrap();
        json.as_object_mut().unwrap().remove("pause_stops");
        json["play"].as_object_mut().unwrap().remove("stops");
        let mut s: State = serde_json::from_value(json).unwrap();
        assert!(s.shut(at(0), Who::Person, What::Play, Session::Account).is_some());
        s.other_cookies();
        assert_eq!(s.shut(at(0), Who::Person, What::Play, Session::Account), None);
        assert_eq!(s.shut(at(0), Who::Later, What::Play, Session::Account), None);
        assert_eq!(s.shut(at(2), Who::Itself, What::Play, Session::Stranger), Some(at(30)));

        let mut limited = State::default();
        limited.told_off(at(0), What::Play, Session::Stranger, "HTTP 429");
        limited.other_cookies();
        assert_eq!(limited.shut(at(0), Who::Person, What::Play, Session::Account), Some(at(1)), "never after a 429");
    }

    #[tokio::test]
    async fn only_a_persons_stream_is_asked_with_the_cookies() {
        let dir = tempfile::tempdir().unwrap();
        let cookies = CookieFolder::in_cache(dir.path());
        let b = Budget::open(None).with_cookies(cookies.clone());
        assert_eq!(b.session(Who::Person, What::Play), Session::Stranger, "there are none");
        let line = ".youtube.com\tTRUE\t/\tTRUE\t0\tLOGIN_INFO\tmade-up\n".to_owned();
        cookies.put(&chorus_domain::secret::Secret::new(line)).unwrap();
        assert_eq!(b.session(Who::Person, What::Play), Session::Account);
        assert_eq!(b.session(Who::Later, What::Play), Session::Account, "a download");
        assert_eq!(b.session(Who::Person, What::Look), Session::Stranger);
        assert_eq!(b.session(Who::Itself, What::Play), Session::Stranger);

        assert!(for_a_person());
        assert!(asked_by(Who::Later, async { for_a_person() }).await);
        assert!(!asked_by(Who::Itself, async { for_a_person() }).await);
        assert!(!crate::extract::background(async { for_a_person() }).await, "a guess at the next song");
        let guess = crate::extract::background(async { b.session(who(), What::Play) }).await;
        assert_eq!(guess, Session::Stranger);
        cookies.remove().unwrap();
        assert_eq!(b.session(Who::Person, What::Play), Session::Stranger);
    }
}
