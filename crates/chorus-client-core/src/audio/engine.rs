//! The real backend: decode thread → lock-free ring → output callback (CLIENT-CORE.md
//! §AudioBackend).
//!
//! - **Worker thread** (one per engine): takes [`Cmd`]s, opens sources (on helper threads, so a
//!   slow server can't starve the track that is playing), decodes ([`TrackDecoder`]), conforms to
//!   the output ([`Conformer`]) and fills the sample ring. It also turns the renderer's notes into
//!   [`BackendEvent`]s.
//! - **Renderer** (the output's callback: cpal, or a clocked thread for `Silent`/`Wav`): pulls
//!   samples, applies the volume, and is the clock: positions count the frames it has played.
//!   It never blocks, allocates or locks.
//! - **Markers** travel beside the samples in a second ring, each at a sample index: `Start` (a
//!   load or seek begins here), `Advance` (the preloaded track takes over: gapless), `End`. The
//!   renderer acts on a marker when its read position reaches it, so events match what is heard.
//! - **Generations** flush: load, seek and stop bump `generation` at once, on the caller's
//!   thread, so the renderer falls silent immediately (not when the worker gets to the command);
//!   each command carries its generation, the worker stamps its markers with it, and the renderer
//!   drops everything up to the first marker of the newest generation.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use chorus_domain::num::index;
use chorus_domain::time::{Position, Speed};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::convert::Conformer;
use super::decode::{DecodeError, Spec, TrackDecoder};
use super::sound::{Chain, Sound, TrackSound};
use super::source::{self, Wait};
use super::stretch::Stretch;
use super::{AudioBackend, BackendEvent, LoadId, Source, Volume};

/// The sample ring holds this much audio: the decode thread's head start.
const RING_SECONDS: f64 = 0.5;

/// A load or a seek sounds once this much of it is decoded (or all of it, if it is shorter): begun on
/// its first scrap, it would stop again while the next one is read.
const HEAD_START_MS: u32 = 100;

/// A pause fades out over this long, so that it doesn't cut the sound off.
const FADE_OUT_MS: u32 = 150;
/// Going on after a pause comes back this many times quicker: only the click is taken away.
const FADE_IN_SPEED: u32 = 5;

/// What the control side and the renderer share.
#[derive(Debug)]
struct Shared {
    playing: AtomicBool,
    /// The output gain as `f32` bits.
    gain: AtomicU32,
    /// Bumped by load, seek and stop: the renderer drops older audio.
    generation: AtomicU64,
    /// The one the worker is at: an older one means a command waits for it.
    handled: AtomicU64,
    /// The newest generation with its head start in the ring: the renderer begins none before.
    ready: AtomicU64,
    /// The renderer's position (ms in its current load), valid when `pos_generation` is current.
    pos_ms: AtomicU64,
    pos_generation: AtomicU64,
    /// The load the renderer is playing (`LoadId.0`), with `pos_ms`.
    pos_load: AtomicU64,
    /// Frames the renderer had to fill with silence while a track was playing (diagnostics).
    underrun_frames: AtomicU64,
    /// The renderer has nothing to play in the middle of a track.
    dry: AtomicBool,
    /// [`BackendEvent::Dry`] was said, and [`BackendEvent::Flows`] not yet.
    said_dry: AtomicBool,
}

impl Shared {
    /// Asked while the decoder waits for a stream's bytes.
    fn waits(&self, events: &UnboundedSender<BackendEvent>) -> Wait {
        if self.overtaken() {
            return Wait::NoMore;
        }
        if !self.dry.load(Ordering::Acquire) {
            return Wait::Quietly;
        }
        if !self.said_dry.swap(true, Ordering::AcqRel) {
            let _ = events.send(BackendEvent::Dry { load: self.heard() });
        }
        Wait::Dry
    }

    fn heard(&self) -> LoadId {
        LoadId(self.pos_load.load(Ordering::Acquire))
    }

    /// A load, a seek or a stop waits for the worker: what it is at is of no use any more.
    fn overtaken(&self) -> bool {
        self.generation.load(Ordering::Acquire) != self.handled.load(Ordering::Acquire)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MarkKind {
    /// `load` starts (or restarts after a seek) at `start_ms`. `announce`: send
    /// [`BackendEvent::Started`] (only for a load asked to play: the player begins a play on it, so
    /// a seek or a load that starts paused must not).
    Start { start_ms: u64, announce: bool },
    /// `load` follows the current track without a gap.
    Advance,
    /// Nothing follows.
    End,
    /// The same track goes on at the marker's speed.
    Speed,
}

#[derive(Debug, Clone, Copy)]
struct Marker {
    /// The ring sample index (counted since the engine began) where it applies.
    at: u64,
    generation: u64,
    load: LoadId,
    kind: MarkKind,
    /// How fast what follows is.
    speed: Speed,
}

/// From the renderer to the worker (which turns them into [`BackendEvent`]s).
#[derive(Debug, Clone, Copy)]
enum Note {
    Started { load: LoadId },
    Advanced { from: LoadId, ended_at: u64, load: LoadId },
    Ended { load: LoadId, at: u64 },
}

/// The output's half: call [`Renderer::render`] from the audio callback.
pub struct Renderer {
    shared: Arc<Shared>,
    spec: Spec,
    samples: rtrb::Consumer<f32>,
    markers: rtrb::Consumer<Marker>,
    notes: rtrb::Producer<Note>,
    /// Samples taken from the ring so far.
    consumed: u64,
    generation: u64,
    current: Option<Current>,
    /// How far the sound is up, in frames of the fade out: 0 is silent, [`Self::fade`] is whole.
    level: u32,
    /// The visualiser reads what was heard from here.
    sound: Sound,
}

impl std::fmt::Debug for Renderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Renderer").field("spec", &self.spec).field("consumed", &self.consumed).finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy)]
struct Current {
    load: LoadId,
    start_ms: u64,
    /// Hundredths of a frame of the song itself, whatever time they took.
    played: u64,
    speed: Speed,
}

impl Current {
    fn position_ms(&self, rate: u32) -> u64 {
        self.start_ms + self.played * 10 / u64::from(rate)
    }
}

impl Renderer {
    pub fn spec(&self) -> Spec {
        self.spec
    }

    /// Samples ready to play (tests wait on this instead of underrunning). None while a flush is
    /// pending (what the ring holds then is old) or a start waits for its head start.
    #[cfg(test)]
    pub(crate) fn available(&self) -> usize {
        let caught_up = self.shared.generation.load(Ordering::Acquire) == self.generation;
        let begun = self.current.is_some() || self.shared.ready.load(Ordering::Acquire) == self.generation;
        if caught_up && begun { self.samples.slots() } else { 0 }
    }

    /// The length of a whole fade out, in frames.
    fn fade(&self) -> u32 {
        (self.spec.rate * FADE_OUT_MS / 1_000).max(1)
    }

    /// Fill `out` (interleaved, whole frames): audio while playing and while a pause fades out, silence
    /// otherwise.
    pub fn render(&mut self, out: &mut [f32]) {
        let playing = self.shared.playing.load(Ordering::Acquire);
        let filled = if self.catch_up_generation(playing) && (playing || self.level > 0) {
            self.play_into(out, playing)
        } else {
            0
        };
        out[filled..].fill(0.0);
        let short = filled < out.len() && self.current.is_some();
        self.shared.dry.store(short && playing, Ordering::Release);
        if short {
            let frames = (out.len() - filled) / self.spec.channels;
            self.shared.underrun_frames.fetch_add(frames as u64, Ordering::Relaxed);
        }
        if let Some(c) = self.current {
            self.publish(c);
        }
    }

    fn publish(&self, c: Current) {
        self.shared.pos_ms.store(c.position_ms(self.spec.rate), Ordering::Release);
        self.shared.pos_load.store(c.load.0, Ordering::Release);
        self.shared.pos_generation.store(self.generation, Ordering::Release);
    }

    /// After a flush: drop old audio up to the new generation's first marker. `false` while that
    /// marker hasn't arrived yet.
    fn catch_up_generation(&mut self, playing: bool) -> bool {
        let wanted = self.shared.generation.load(Ordering::Acquire);
        if wanted == self.generation {
            return true;
        }
        self.current = None;
        loop {
            let Ok(m) = self.markers.peek().copied() else { return false };
            if m.generation < wanted {
                let _ = self.markers.pop();
                continue;
            }
            // Drop the old samples before it (they are all in the ring: the worker wrote them
            // before the marker).
            while self.consumed < m.at {
                let n = usize::try_from(m.at - self.consumed).unwrap_or(usize::MAX).min(self.samples.slots());
                if n == 0 {
                    return false;
                }
                if let Ok(chunk) = self.samples.read_chunk(n) {
                    chunk.commit_all();
                }
                self.consumed += n as u64;
            }
            self.generation = m.generation;
            // Other audio begins whole, or silent if it waits.
            self.level = if playing { self.fade() } else { 0 };
            return true;
        }
    }

    /// Play from the ring into `out`, acting on markers on the way. Returns the samples written. Not
    /// `playing`: only what is left of the fade out, which never reaches into the next track.
    fn play_into(&mut self, out: &mut [f32], playing: bool) -> usize {
        let gain = f32::from_bits(self.shared.gain.load(Ordering::Relaxed));
        let fade = self.fade();
        let mut i = 0;
        loop {
            // Markers due here.
            let mut next_at = u64::MAX;
            while let Ok(m) = self.markers.peek().copied() {
                if !self.due(m) {
                    next_at = if m.generation == self.generation { m.at } else { u64::MAX };
                    break;
                }
                if !playing {
                    self.level = 0;
                    return i;
                }
                let _ = self.markers.pop();
                self.apply(m);
            }
            if i == out.len() || self.current.is_none() {
                return i;
            }
            let until_marker = usize::try_from(next_at - self.consumed).unwrap_or(usize::MAX);
            let mut n = (out.len() - i).min(self.samples.slots()).min(until_marker);
            if !playing {
                n = n.min(self.level as usize * self.spec.channels);
            }
            if n == 0 {
                if !playing && i < out.len() {
                    self.level = 0;
                }
                return i;
            }
            let (got, _) = self.samples.pop_partial_slice(&mut out[i..i + n]);
            self.sound.tap().push(got, self.spec.channels);
            self.level = level(got, self.spec.channels, gain, Fade { at: self.level, whole: fade, rising: playing });
            let n = got.len();
            i += n;
            self.consumed += n as u64;
            if let Some(c) = self.current.as_mut() {
                c.played += (n / self.spec.channels) as u64 * u64::from(c.speed.percent());
            }
        }
    }

    /// `m` applies here: the ring is played up to it, and a start has its head start.
    fn due(&self, m: Marker) -> bool {
        let ready =
            !matches!(m.kind, MarkKind::Start { .. }) || self.shared.ready.load(Ordering::Acquire) == self.generation;
        m.generation == self.generation && m.at <= self.consumed && ready
    }

    fn apply(&mut self, m: Marker) {
        let rate = self.spec.rate;
        let note = match m.kind {
            MarkKind::Speed => {
                if let Some(c) = self.current.as_mut() {
                    c.speed = m.speed;
                }
                return;
            }
            MarkKind::Start { start_ms, announce } => {
                self.current = Some(Current { load: m.load, start_ms, played: 0, speed: m.speed });
                if !announce {
                    return;
                }
                Note::Started { load: m.load }
            }
            MarkKind::Advance => {
                let Some(prev) = self.current.replace(Current { load: m.load, start_ms: 0, played: 0, speed: m.speed })
                else {
                    return;
                };
                self.publish(prev);
                Note::Advanced { from: prev.load, ended_at: prev.position_ms(rate), load: m.load }
            }
            MarkKind::End => {
                let Some(prev) = self.current.take() else { return };
                // The position stays where the track ended.
                self.publish(prev);
                Note::Ended { load: prev.load, at: prev.position_ms(rate) }
            }
        };
        // Full only if the worker is stuck; an event lost then is the lesser harm.
        let _ = self.notes.push(note);
    }
}

/// How far a pause's fade is.
#[derive(Clone, Copy)]
struct Fade {
    /// Frames of the fade that sound: 0 is silence, `whole` full volume.
    at: u32,
    whole: u32,
    rising: bool,
}

/// Bring `samples` to their volume, along the fade. Returns how far it is after them.
fn level(samples: &mut [f32], channels: usize, gain: f32, mut fade: Fade) -> u32 {
    if fade.rising && fade.at == fade.whole {
        for s in samples {
            *s *= gain;
        }
        return fade.at;
    }
    for frame in samples.chunks_mut(channels) {
        fade.at = if fade.rising { (fade.at + FADE_IN_SPEED).min(fade.whole) } else { fade.at.saturating_sub(1) };
        #[expect(clippy::cast_precision_loss, reason = "a few thousand frames")]
        let gain = gain * (fade.at as f32 / fade.whole as f32);
        for s in frame {
            *s *= gain;
        }
    }
    fade.at
}

/// Worker commands (play, pause and volume go straight to [`Shared`]).
enum Cmd {
    Load {
        load: LoadId,
        source: Source,
        start: Position,
        play: bool,
        generation: u64,
    },
    Preload {
        load: LoadId,
        source: Source,
    },
    CancelPreload,
    /// What the sound chain must know about a load; sent before it.
    Describe {
        load: LoadId,
        sound: TrackSound,
    },
    Seek {
        to: Position,
        generation: u64,
    },
    Stop {
        generation: u64,
    },
    /// A source opened on a helper thread.
    Opened {
        load: LoadId,
        result: Result<TrackDecoder, DecodeError>,
    },
    Shutdown,
}

/// A track being decoded into the ring.
struct Track {
    load: LoadId,
    decoder: TrackDecoder,
    conformer: Conformer,
    /// Fully decoded (its end is marked); kept so a seek back into its tail still works.
    done: bool,
}

#[derive(Debug, Clone, Copy)]
struct Opening {
    load: LoadId,
    start: Position,
    announce: bool,
}

struct Worker {
    shared: Arc<Shared>,
    spec: Spec,
    cmds: Receiver<Cmd>,
    /// For helper threads to hand back opened sources.
    cmd_tx: Sender<Cmd>,
    events: UnboundedSender<BackendEvent>,
    samples: rtrb::Producer<f32>,
    markers: rtrb::Producer<Marker>,
    notes: rtrb::Consumer<Note>,
    /// Samples pushed into the ring so far.
    written: u64,
    /// The newest generation commanded: stamped on markers.
    generation: u64,
    /// Where the newest start is in the ring, until its head start is there too.
    starting: Option<u64>,
    /// Converted samples waiting for room in the ring.
    staged: Vec<f32>,
    staged_from: usize,
    current: Option<Track>,
    /// After a gapless switch: the track whose tail is still in the ring, until the renderer
    /// passes the switch (a seek in that window belongs to it, not to the next track).
    previous: Option<Track>,
    /// Waiting for the current load's source to open.
    opening: Option<Opening>,
    /// The preload: opening (`None`) or open.
    next: Option<(LoadId, Option<Track>)>,
    /// ReplayGain, crossfade, equaliser.
    chain: Chain,
    /// The last of the chain: how fast it plays.
    stretch: Stretch,
    /// The described loads still in use (the current one, the preload).
    sounds: Vec<(LoadId, TrackSound)>,
    /// Where it is told how much of a stream is held, and for which load that was said last.
    sound: Sound,
    told: Option<LoadId>,
}

impl Worker {
    fn run(mut self) {
        loop {
            self.forward_notes();
            self.tell_held();
            let decoding = self.current.as_ref().is_some_and(|t| !t.done);
            let busy = (decoding || self.staged_from < self.staged.len())
                && self.samples.slots() > 0
                && !self.shared.overtaken();
            let cmd = if busy {
                self.cmds.try_recv().ok()
            } else {
                match self.cmds.recv_timeout(Duration::from_millis(5)) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            };
            match cmd {
                Some(Cmd::Shutdown) => return,
                Some(c) => self.handle(c),
                None if busy => {
                    self.fill();
                    self.flows();
                    self.let_start();
                }
                None => {}
            }
        }
    }

    fn tell_held(&mut self) {
        let heard = self.previous.as_ref().or(self.current.as_ref());
        if self.told != heard.map(|t| t.load) {
            self.told = heard.map(|t| t.load);
            self.sound.hold(heard.and_then(|t| t.decoder.held.clone()));
        }
    }

    /// What was waited for is here, or nobody waits for it any more.
    fn flows(&self) {
        if self.shared.said_dry.swap(false, Ordering::AcqRel) {
            let _ = self.events.send(BackendEvent::Flows { load: self.shared.heard() });
        }
    }

    fn forward_notes(&mut self) {
        while let Ok(n) = self.notes.pop() {
            let e = match n {
                Note::Started { load } => BackendEvent::Started { load },
                Note::Advanced { from, ended_at, load } => {
                    if self.previous.as_ref().is_some_and(|p| p.load == from) {
                        self.previous = None;
                    }
                    BackendEvent::Advanced { from, ended_at: Position(ended_at), load }
                }
                Note::Ended { load, at } => BackendEvent::Ended { load, at: Position(at) },
            };
            let _ = self.events.send(e);
        }
    }

    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Load { load, source, start, play, generation } => {
                self.flush(generation);
                self.current = None;
                self.previous = None;
                self.next = None;
                self.opening = Some(Opening { load, start, announce: play });
                self.open(load, source);
            }
            Cmd::Preload { load, source } => {
                self.next = Some((load, None));
                self.open(load, source);
            }
            Cmd::CancelPreload => self.next = None,
            Cmd::Describe { load, sound } => {
                // The newest few: a replaced load is never asked about again.
                if self.sounds.len() >= 4 {
                    self.sounds.remove(0);
                }
                self.sounds.push((load, sound));
            }
            Cmd::Seek { to, generation } => {
                self.flush(generation);
                if let Some(o) = self.opening.as_mut() {
                    o.start = to;
                } else {
                    self.seek(to);
                }
            }
            Cmd::Stop { generation } => {
                self.flush(generation);
                self.current = None;
                self.previous = None;
                self.opening = None;
                self.next = None;
            }
            Cmd::Opened { load, result } => self.opened(load, result),
            Cmd::Shutdown => {}
        }
    }

    fn seek(&mut self, to: Position) {
        if !self.undo_switch_if_unheard() {
            return;
        }
        let Some(mut t) = self.current.take() else { return };
        match t.decoder.seek(to).and_then(|()| self.conformer_for(&t.decoder)) {
            Ok(c) => {
                t.conformer = c;
                t.done = false;
                self.mark(t.load, MarkKind::Start { start_ms: to.0, announce: false });
                self.current = Some(t);
            }
            // The next command needs it.
            Err(_) if self.shared.overtaken() => self.current = Some(t),
            Err(e) => self.fail(t.load, to, &e),
        }
    }

    /// The renderer is still in the track before a gapless switch: make it current again and the
    /// next one a preload from its start (both were flushed). `false`: called away before it was done.
    fn undo_switch_if_unheard(&mut self) -> bool {
        let heard = self.shared.pos_load.load(Ordering::Acquire);
        if self.previous.as_ref().is_none_or(|p| p.load.0 != heard) {
            self.previous = None;
            return true;
        }
        let Some(prev) = self.previous.take() else { return true };
        // The next one may be gone already (it broke at its first bytes): the one that is heard still counts.
        if let Some(mut next) = self.current.replace(prev) {
            match next.decoder.seek(Position(0)).and_then(|()| self.conformer_for(&next.decoder)) {
                Ok(c) => {
                    next.conformer = c;
                    next.done = false;
                    self.next = Some((next.load, Some(next)));
                }
                Err(_) if self.shared.overtaken() => {
                    self.previous = self.current.replace(next);
                    return false;
                }
                Err(e) => self.fail(next.load, Position(0), &e),
            }
        }
        true
    }

    fn open(&self, load: LoadId, source: Source) {
        let tx = self.cmd_tx.clone();
        let (shared, events) = (self.shared.clone(), self.events.clone());
        let spawned = std::thread::Builder::new().name("chorus-audio-open".into()).spawn(move || {
            let result = source::open(&source, Arc::new(move || shared.waits(&events)));
            let _ = tx.send(Cmd::Opened { load, result });
        });
        if let Err(e) = spawned {
            let _ = self.cmd_tx.send(Cmd::Opened { load, result: Err(DecodeError::Open(e.to_string())) });
        }
    }

    fn opened(&mut self, load: LoadId, result: Result<TrackDecoder, DecodeError>) {
        if let Some(Opening { start, announce, .. }) = self.opening.filter(|o| o.load == load) {
            let mut decoder = match result {
                Ok(d) => d,
                Err(e) => {
                    self.opening = None;
                    self.fail(load, start, &e);
                    return;
                }
            };
            let sought = if start.0 > 0 { decoder.seek(start) } else { Ok(()) };
            if self.shared.overtaken() {
                // Again behind the command that waits: a seek only changes where this load starts.
                let _ = self.cmd_tx.send(Cmd::Opened { load, result: Ok(decoder) });
                return;
            }
            self.opening = None;
            match sought.and_then(|()| self.conformer_for(&decoder)) {
                Ok(conformer) => {
                    self.mark(load, MarkKind::Start { start_ms: start.0, announce });
                    self.current = Some(Track { load, decoder, conformer, done: false });
                }
                Err(e) => self.fail(load, start, &e),
            }
        } else if self.next.as_ref().is_some_and(|(l, t)| *l == load && t.is_none()) {
            match result
                .and_then(|decoder| Ok(Track { load, conformer: self.conformer_for(&decoder)?, decoder, done: false }))
            {
                Ok(t) => self.next = Some((load, Some(t))),
                Err(e) => {
                    self.next = None;
                    self.fail(load, Position(0), &e);
                }
            }
        }
        // Otherwise: replaced or cancelled while opening.
    }

    fn conformer_for(&self, d: &TrackDecoder) -> Result<Conformer, DecodeError> {
        Conformer::new(d.spec(), self.spec).map_err(|e| DecodeError::Unsupported(e.to_string()))
    }

    fn fail(&mut self, load: LoadId, at: Position, e: &DecodeError) {
        tracing::warn!(load = load.0, error = %e, "audio failed");
        let _ = self.events.send(BackendEvent::Failed { load, at, error: e.to_string() });
    }

    /// Everything in the ring and the stage is now old (the renderer already knows: the engine
    /// bumped the shared generation).
    fn flush(&mut self, generation: u64) {
        self.staged.clear();
        self.staged_from = 0;
        self.chain.clear();
        self.stretch.clear();
        self.stretch.set_speed(self.chain.speed());
        self.generation = generation;
        self.shared.handled.store(generation, Ordering::Release);
        self.starting = None;
        self.flows();
    }

    /// Let the renderer begin what [`Self::mark`] started, once enough of it is in the ring.
    fn let_start(&mut self) {
        let Some(at) = self.starting else { return };
        let head = u64::from(self.spec.rate * HEAD_START_MS / 1_000) * self.spec.channels as u64;
        let all = self.staged_from == self.staged.len() && self.current.as_ref().is_none_or(|t| t.done);
        if all || self.written - at >= head {
            self.starting = None;
            self.shared.ready.store(self.generation, Ordering::Release);
        }
    }

    /// A marker at the end of what is written and staged.
    fn mark(&mut self, load: LoadId, kind: MarkKind) {
        let pending = (self.staged.len() - self.staged_from) as u64;
        let m =
            Marker { at: self.written + pending, generation: self.generation, load, kind, speed: self.stretch.speed() };
        if matches!(kind, MarkKind::Start { .. }) {
            self.starting = Some(m.at);
        }
        // The marker ring is sized for far more markers than can be pending at once.
        if self.markers.push(m).is_err() {
            tracing::error!("audio marker ring full");
        }
    }

    /// Move staged samples into the ring; decode more when the stage is empty.
    fn fill(&mut self) {
        if self.staged_from < self.staged.len() {
            let (pushed, _) = self.samples.push_partial_slice(&self.staged[self.staged_from..]);
            self.staged_from += pushed.len();
            self.written += pushed.len() as u64;
            return;
        }
        self.staged.clear();
        self.staged_from = 0;
        let Some(t) = self.current.as_mut().filter(|t| !t.done) else { return };
        let load = t.load;
        let block = match t.decoder.next_block() {
            Ok(Some(block)) => t.conformer.push(block).map(|s| (s.to_vec(), false)),
            Ok(None) => t.conformer.finish().map(|s| (s.to_vec(), true)),
            // A read given up for the command that waits, which may still need the track.
            Err(_) if self.shared.overtaken() => return,
            Err(e) => {
                self.current = None;
                let at = self.position();
                self.fail(load, at, &e);
                return;
            }
        };
        match block {
            Ok((samples, ended)) => {
                let samples = self.chain.block(samples, &self.sound_of(load));
                let speed = self.chain.speed();
                if speed != self.stretch.speed() {
                    self.finish_stretch(load);
                    self.stretch.set_speed(speed);
                    self.mark(load, MarkKind::Speed);
                }
                self.staged.extend(self.stretch.block(samples));
                if ended {
                    self.track_ended();
                }
            }
            Err(e) => {
                self.current = None;
                let at = self.position();
                self.fail(load, at, &DecodeError::Decode(e.to_string()));
            }
        }
    }

    /// The current track is fully decoded (its last samples are staged): the preload takes over
    /// right after them, or the end is marked.
    fn track_ended(&mut self) {
        let Some(mut t) = self.current.take() else { return };
        t.done = true;
        if let Some((load, Some(next))) = self.next.take() {
            // A crossfade starts the next track now, its first seconds mixed with this one's
            // last; else this one plays out and the next joins it without a gap.
            if !self.chain.start_mix(&self.sound_of(t.load), &self.sound_of(load)) {
                self.release();
            }
            self.finish_stretch(t.load);
            self.mark(load, MarkKind::Advance);
            self.previous = Some(t);
            self.current = Some(next);
        } else {
            // A preload still opening comes too late for a gapless join: the player will load it.
            self.next = None;
            self.release();
            self.finish_stretch(t.load);
            self.mark(t.load, MarkKind::End);
            self.current = Some(t);
        }
    }

    /// What the chain held back for a crossfade that won't be.
    fn release(&mut self) {
        let held = self.chain.release();
        self.staged.extend(self.stretch.block(held));
    }

    /// What the stretch still holds plays as it was recorded.
    fn finish_stretch(&mut self, load: LoadId) {
        let rest = self.stretch.finish();
        if rest.is_empty() {
            return;
        }
        let speed = self.stretch.speed();
        self.stretch.set_speed(Speed::default());
        self.mark(load, MarkKind::Speed);
        self.stretch.set_speed(speed);
        self.staged.extend(rest);
    }

    fn position(&self) -> Position {
        Position(self.shared.pos_ms.load(Ordering::Acquire))
    }

    fn sound_of(&self, load: LoadId) -> TrackSound {
        self.sounds.iter().rev().find(|(l, _)| *l == load).map(|(_, s)| *s).unwrap_or_default()
    }
}

/// The engine as the player sees it.
pub struct Engine {
    shared: Arc<Shared>,
    cmds: Sender<Cmd>,
    worker: Option<JoinHandle<()>>,
    /// Where the last load or seek asked to be: the position until the renderer has played some
    /// of it.
    target: (u64, Position),
    /// Keeps the output running (a cpal stream's thread, a clocked thread); stops it when dropped.
    output: Option<Box<dyn std::any::Any + Send>>,
    sound: Sound,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine").field("target", &self.target).finish_non_exhaustive()
    }
}

/// An engine for an output of `spec`, and the renderer the output must call.
pub(crate) fn engine(spec: Spec) -> (Engine, Renderer, UnboundedReceiver<BackendEvent>) {
    let shared = Arc::new(Shared {
        playing: AtomicBool::new(false),
        gain: AtomicU32::new(1.0f32.to_bits()),
        generation: AtomicU64::new(0),
        handled: AtomicU64::new(0),
        ready: AtomicU64::new(0),
        pos_ms: AtomicU64::new(0),
        pos_generation: AtomicU64::new(0),
        pos_load: AtomicU64::new(u64::MAX),
        underrun_frames: AtomicU64::new(0),
        dry: AtomicBool::new(false),
        said_dry: AtomicBool::new(false),
    });
    let ring = index(f64::from(spec.rate) * RING_SECONDS) * spec.channels;
    let (samples_tx, samples_rx) = rtrb::RingBuffer::new(ring);
    let (markers_tx, markers_rx) = rtrb::RingBuffer::new(256);
    let (notes_tx, notes_rx) = rtrb::RingBuffer::new(256);
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (events_tx, events_rx) = unbounded_channel();
    let sound = Sound::default();
    let worker = Worker {
        shared: shared.clone(),
        spec,
        cmds: cmd_rx,
        cmd_tx: cmd_tx.clone(),
        events: events_tx,
        samples: samples_tx,
        markers: markers_tx,
        notes: notes_rx,
        written: 0,
        generation: 0,
        starting: None,
        staged: Vec::new(),
        staged_from: 0,
        current: None,
        previous: None,
        opening: None,
        next: None,
        chain: Chain::new(sound.clone(), spec.rate, spec.channels),
        stretch: Stretch::new(spec.rate, spec.channels),
        sounds: Vec::new(),
        sound: sound.clone(),
        told: None,
    };
    let handle = std::thread::Builder::new().name("chorus-audio-decode".into()).spawn(move || worker.run()).ok();
    if handle.is_none() {
        tracing::error!("can't start the audio decode thread");
    }
    let renderer = Renderer {
        shared: shared.clone(),
        spec,
        samples: samples_rx,
        markers: markers_rx,
        notes: notes_tx,
        consumed: 0,
        generation: 0,
        current: None,
        level: 0,
        sound: sound.clone(),
    };
    let engine = Engine { shared, cmds: cmd_tx, worker: handle, target: (0, Position(0)), output: None, sound };
    (engine, renderer, events_rx)
}

impl Engine {
    /// The sound settings and the visualiser's tap.
    pub fn sound(&self) -> Sound {
        self.sound.clone()
    }

    /// Keep `output` alive as long as the engine.
    pub(crate) fn hold_output(&mut self, output: Box<dyn std::any::Any + Send>) {
        self.output = Some(output);
    }

    fn send(&self, cmd: Cmd) {
        // The worker only stops when the engine is dropped.
        let _ = self.cmds.send(cmd);
    }

    /// Frames of silence while a track should have been playing (diagnostics).
    pub fn underrun_frames(&self) -> u64 {
        self.shared.underrun_frames.load(Ordering::Relaxed)
    }

    /// Start a new generation (silencing the old audio at once); `to` is the position until the
    /// renderer plays from it.
    fn new_generation(&mut self, to: Position) -> u64 {
        let generation = self.shared.generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.target = (generation, to);
        generation
    }
}

impl AudioBackend for Engine {
    fn describe(&mut self, load: LoadId, sound: TrackSound) {
        self.send(Cmd::Describe { load, sound });
    }

    fn load(&mut self, load: LoadId, source: Source, start: Position, play: bool) {
        self.shared.playing.store(play, Ordering::Release);
        let generation = self.new_generation(start);
        self.send(Cmd::Load { load, source, start, play, generation });
    }

    fn preload(&mut self, load: LoadId, source: Source) {
        self.send(Cmd::Preload { load, source });
    }

    fn cancel_preload(&mut self) {
        self.send(Cmd::CancelPreload);
    }

    fn play(&mut self) {
        self.shared.playing.store(true, Ordering::Release);
    }

    fn pause(&mut self) {
        self.shared.playing.store(false, Ordering::Release);
    }

    fn seek(&mut self, to: Position) {
        let generation = self.new_generation(to);
        self.send(Cmd::Seek { to, generation });
    }

    fn stop(&mut self) {
        self.shared.playing.store(false, Ordering::Release);
        let generation = self.new_generation(Position(0));
        self.send(Cmd::Stop { generation });
    }

    fn set_volume(&mut self, volume: Volume) {
        self.shared.gain.store(gain(volume).to_bits(), Ordering::Relaxed);
    }

    fn position(&self) -> Position {
        let (generation, target) = self.target;
        let g1 = self.shared.pos_generation.load(Ordering::Acquire);
        let ms = self.shared.pos_ms.load(Ordering::Acquire);
        let g2 = self.shared.pos_generation.load(Ordering::Acquire);
        if g1 == g2 && g1 == generation { Position(ms) } else { target }
    }

    fn speed(&self) -> Speed {
        self.sound.settings().speed
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // It may wait for a stream.
        self.new_generation(Position(0));
        self.send(Cmd::Shutdown);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

/// Volume percent → amplitude. Squared, a common approximation of perceived loudness: 50 % is
/// −12 dB rather than a barely audible −6 dB.
fn gain(v: Volume) -> f32 {
    let p = f32::from(v.percent()) / 100.0;
    p * p
}

#[cfg(test)]
mod tests;
