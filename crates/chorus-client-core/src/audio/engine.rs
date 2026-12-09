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

use chorus_domain::time::Position;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::convert::Conformer;
use super::decode::{DecodeError, Spec, TrackDecoder};
use super::source;
use super::{AudioBackend, BackendEvent, LoadId, Source, Volume};

/// The sample ring holds this much audio: the decode thread's head start.
const RING_SECONDS: f64 = 0.5;

/// What the control side and the renderer share.
#[derive(Debug)]
struct Shared {
    playing: AtomicBool,
    /// The output gain as `f32` bits.
    gain: AtomicU32,
    /// Bumped by load, seek and stop: the renderer drops older audio.
    generation: AtomicU64,
    /// The renderer's position (ms in its current load), valid when `pos_generation` is current.
    pos_ms: AtomicU64,
    pos_generation: AtomicU64,
    /// The load the renderer is playing (`LoadId.0`), with `pos_ms`.
    pos_load: AtomicU64,
    /// Frames the renderer had to fill with silence while a track was playing (diagnostics).
    underrun_frames: AtomicU64,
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
}

#[derive(Debug, Clone, Copy)]
struct Marker {
    /// The ring sample index (counted since the engine began) where it applies.
    at: u64,
    generation: u64,
    load: LoadId,
    kind: MarkKind,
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
    frames: u64,
}

impl Current {
    fn position_ms(&self, rate: u32) -> u64 {
        self.start_ms + self.frames * 1_000 / u64::from(rate)
    }
}

impl Renderer {
    pub fn spec(&self) -> Spec {
        self.spec
    }

    /// Samples ready to play (tests wait on this instead of underrunning). None while a flush is
    /// pending: what the ring holds then is old.
    #[cfg(test)]
    pub(crate) fn available(&self) -> usize {
        if self.shared.generation.load(Ordering::Acquire) == self.generation { self.samples.slots() } else { 0 }
    }

    /// Fill `out` (interleaved, whole frames): audio while playing, silence otherwise.
    pub fn render(&mut self, out: &mut [f32]) {
        let filled = if self.catch_up_generation() && self.shared.playing.load(Ordering::Acquire) {
            self.play_into(out)
        } else {
            0
        };
        out[filled..].fill(0.0);
        if filled < out.len() && self.current.is_some() {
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
    fn catch_up_generation(&mut self) -> bool {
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
            return true;
        }
    }

    /// Play from the ring into `out`, acting on markers on the way. Returns the samples written.
    fn play_into(&mut self, out: &mut [f32]) -> usize {
        let gain = f32::from_bits(self.shared.gain.load(Ordering::Relaxed));
        let mut i = 0;
        loop {
            // Markers due here.
            let mut next_at = u64::MAX;
            while let Ok(m) = self.markers.peek().copied() {
                if m.generation != self.generation || m.at > self.consumed {
                    next_at = if m.generation == self.generation { m.at } else { u64::MAX };
                    break;
                }
                let _ = self.markers.pop();
                self.apply(m);
            }
            if i == out.len() || self.current.is_none() {
                return i;
            }
            let until_marker = usize::try_from(next_at - self.consumed).unwrap_or(usize::MAX);
            let n = (out.len() - i).min(self.samples.slots()).min(until_marker);
            if n == 0 {
                return i;
            }
            let (got, _) = self.samples.pop_partial_slice(&mut out[i..i + n]);
            for s in got.iter_mut() {
                *s *= gain;
            }
            let n = got.len();
            i += n;
            self.consumed += n as u64;
            if let Some(c) = self.current.as_mut() {
                c.frames += (n / self.spec.channels) as u64;
            }
        }
    }

    fn apply(&mut self, m: Marker) {
        let rate = self.spec.rate;
        let note = match m.kind {
            MarkKind::Start { start_ms, announce } => {
                self.current = Some(Current { load: m.load, start_ms, frames: 0 });
                if !announce {
                    return;
                }
                Note::Started { load: m.load }
            }
            MarkKind::Advance => {
                let Some(prev) = self.current.replace(Current { load: m.load, start_ms: 0, frames: 0 }) else { return };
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
}

impl Worker {
    fn run(mut self) {
        loop {
            self.forward_notes();
            let decoding = self.current.as_ref().is_some_and(|t| !t.done);
            let busy = (decoding || self.staged_from < self.staged.len()) && self.samples.slots() > 0;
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
                None if busy => self.fill(),
                None => {}
            }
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
        self.undo_switch_if_unheard();
        let Some(mut t) = self.current.take() else { return };
        match t.decoder.seek(to).and_then(|()| self.conformer_for(&t.decoder)) {
            Ok(c) => {
                t.conformer = c;
                t.done = false;
                self.mark(t.load, MarkKind::Start { start_ms: to.0, announce: false });
                self.current = Some(t);
            }
            Err(e) => self.fail(t.load, to, &e),
        }
    }

    /// The renderer is still in the track before a gapless switch: make it current again and the
    /// next one a preload from its start (both were flushed).
    fn undo_switch_if_unheard(&mut self) {
        let heard = self.shared.pos_load.load(Ordering::Acquire);
        if self.previous.as_ref().is_none_or(|p| p.load.0 != heard) {
            self.previous = None;
            return;
        }
        let (Some(prev), Some(mut next)) = (self.previous.take(), self.current.take()) else { return };
        let rewound = next.decoder.seek(Position(0)).and_then(|()| self.conformer_for(&next.decoder));
        match rewound {
            Ok(c) => {
                next.conformer = c;
                next.done = false;
                self.next = Some((next.load, Some(next)));
            }
            Err(e) => self.fail(next.load, Position(0), &e),
        }
        self.current = Some(prev);
    }

    fn open(&self, load: LoadId, source: Source) {
        let tx = self.cmd_tx.clone();
        let spawned = std::thread::Builder::new().name("chorus-audio-open".into()).spawn(move || {
            let result = source::open(&source);
            let _ = tx.send(Cmd::Opened { load, result });
        });
        if let Err(e) = spawned {
            let _ = self.cmd_tx.send(Cmd::Opened { load, result: Err(DecodeError::Open(e.to_string())) });
        }
    }

    fn opened(&mut self, load: LoadId, result: Result<TrackDecoder, DecodeError>) {
        if let Some(Opening { start, announce, .. }) = self.opening.filter(|o| o.load == load) {
            self.opening = None;
            let track = result.and_then(|mut decoder| {
                if start.0 > 0 {
                    decoder.seek(start)?;
                }
                let conformer = self.conformer_for(&decoder)?;
                Ok(Track { load, decoder, conformer, done: false })
            });
            match track {
                Ok(t) => {
                    self.mark(load, MarkKind::Start { start_ms: start.0, announce });
                    self.current = Some(t);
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
        self.generation = generation;
    }

    /// A marker at the end of what is written and staged.
    fn mark(&mut self, load: LoadId, kind: MarkKind) {
        let pending = (self.staged.len() - self.staged_from) as u64;
        let m = Marker { at: self.written + pending, generation: self.generation, load, kind };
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
            Err(e) => {
                self.current = None;
                let at = self.position();
                self.fail(load, at, &e);
                return;
            }
        };
        match block {
            Ok((samples, ended)) => {
                self.staged = samples;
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
            self.mark(load, MarkKind::Advance);
            self.previous = Some(t);
            self.current = Some(next);
        } else {
            // A preload still opening comes too late for a gapless join: the player will load it.
            self.next = None;
            self.mark(t.load, MarkKind::End);
            self.current = Some(t);
        }
    }

    fn position(&self) -> Position {
        Position(self.shared.pos_ms.load(Ordering::Acquire))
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
        pos_ms: AtomicU64::new(0),
        pos_generation: AtomicU64::new(0),
        pos_load: AtomicU64::new(u64::MAX),
        underrun_frames: AtomicU64::new(0),
    });
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let ring = (f64::from(spec.rate) * RING_SECONDS) as usize * spec.channels;
    let (samples_tx, samples_rx) = rtrb::RingBuffer::new(ring);
    let (markers_tx, markers_rx) = rtrb::RingBuffer::new(256);
    let (notes_tx, notes_rx) = rtrb::RingBuffer::new(256);
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (events_tx, events_rx) = unbounded_channel();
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
        staged: Vec::new(),
        staged_from: 0,
        current: None,
        previous: None,
        opening: None,
        next: None,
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
    };
    let engine = Engine { shared, cmds: cmd_tx, worker: handle, target: (0, Position(0)), output: None };
    (engine, renderer, events_rx)
}

impl Engine {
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
}

impl Drop for Engine {
    fn drop(&mut self) {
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
mod tests {
    use std::path::Path;
    use std::time::Instant;

    use super::*;
    use crate::audio::test_audio::{self, RATE, max_error};

    const STEREO_48K: Spec = Spec { rate: RATE, channels: 2 };

    struct Rig {
        engine: Engine,
        renderer: Renderer,
        events: UnboundedReceiver<BackendEvent>,
        seen: Vec<BackendEvent>,
    }

    impl Rig {
        fn new(spec: Spec) -> Self {
            let (engine, renderer, events) = engine(spec);
            Self { engine, renderer, events, seen: Vec::new() }
        }

        /// Play like a device would, but only what is ready: a test never underruns, so any
        /// silence in the result is the engine's. Stops when `done` holds for the events so far.
        fn pull_until(&mut self, done: impl Fn(&[BackendEvent]) -> bool) -> Vec<f32> {
            let ch = self.renderer.spec().channels;
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut out = Vec::new();
            loop {
                while let Ok(e) = self.events.try_recv() {
                    self.seen.push(e);
                }
                if done(&self.seen) {
                    return out;
                }
                assert!(Instant::now() < deadline, "timed out; events so far: {:?}", self.seen);
                let n = self.renderer.available().min(4_800 * ch);
                let mut buf = vec![0.0; n - n % ch];
                // Also with nothing ready: markers due now (an `End`) are acted on.
                self.renderer.render(&mut buf);
                if buf.is_empty() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                out.extend_from_slice(&buf);
            }
        }

        /// Pull about `frames` frames.
        fn pull_frames(&mut self, frames: usize) -> Vec<f32> {
            let ch = self.renderer.spec().channels;
            let mut out = Vec::new();
            let deadline = Instant::now() + Duration::from_secs(20);
            while out.len() < frames * ch {
                assert!(Instant::now() < deadline, "timed out pulling");
                let n = self.renderer.available().min(frames * ch - out.len());
                let mut buf = vec![0.0; n - n % ch];
                self.renderer.render(&mut buf);
                if buf.is_empty() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                out.extend_from_slice(&buf);
            }
            out
        }
    }

    fn ended(events: &[BackendEvent]) -> bool {
        events.iter().any(|e| matches!(e, BackendEvent::Ended { .. } | BackendEvent::Failed { .. }))
    }

    fn file(p: &Path) -> Source {
        Source::File(p.to_owned())
    }

    #[test]
    fn a_track_plays_to_its_end() {
        let dir = tempfile::tempdir().unwrap();
        let a = test_audio::sine(dir.path(), "a", "opus", 0, 48_000);
        let mut rig = Rig::new(STEREO_48K);
        rig.engine.load(LoadId(1), file(&a), Position(0), true);
        let s = rig.pull_until(ended);
        assert_eq!(
            rig.seen,
            [BackendEvent::Started { load: LoadId(1) }, BackendEvent::Ended { load: LoadId(1), at: Position(1_000) }]
        );
        assert_eq!(s.len(), 2 * 48_000);
        let err = max_error(&s, 0);
        assert!(err < 0.02, "max error {err}");
        assert_eq!(rig.engine.position(), Position(1_000));
        assert_eq!(rig.engine.underrun_frames(), 0);
    }

    /// The point of the engine: two files of one sine, joined at a frame no codec frame size
    /// divides, come out as the one sine: no gap, no overlap, no click at the seam.
    #[test]
    fn gapless_across_two_files() {
        let dir = tempfile::tempdir().unwrap();
        for (ext, tolerance) in [("opus", 0.02), ("flac", 1e-5), ("mp3", 0.005), ("ogg", 0.02)] {
            let a = test_audio::sine(dir.path(), "a", ext, 0, 72_000);
            let b = test_audio::sine(dir.path(), "b", ext, 72_000, 144_000);
            let mut rig = Rig::new(STEREO_48K);
            rig.engine.load(LoadId(1), file(&a), Position(0), true);
            rig.engine.preload(LoadId(2), file(&b));
            let s = rig.pull_until(ended);
            assert_eq!(
                rig.seen,
                [
                    BackendEvent::Started { load: LoadId(1) },
                    BackendEvent::Advanced { from: LoadId(1), ended_at: Position(1_500), load: LoadId(2) },
                    BackendEvent::Ended { load: LoadId(2), at: Position(1_500) },
                ],
                "{ext}"
            );
            assert_eq!(s.len() / 2, 144_000, "{ext}: every frame of both files, nothing more");
            let err = max_error(&s, 0);
            assert!(err < tolerance, "{ext}: max error {err} (a gap or a click at the seam)");
            assert_eq!(rig.engine.underrun_frames(), 0, "{ext}");
        }
    }

    #[test]
    fn seek_restarts_at_the_exact_frame_without_a_new_start() {
        let dir = tempfile::tempdir().unwrap();
        let a = test_audio::sine(dir.path(), "a", "flac", 0, 3 * 48_000);
        let mut rig = Rig::new(STEREO_48K);
        rig.engine.load(LoadId(1), file(&a), Position(0), true);
        let before = rig.pull_frames(24_000);
        assert!(max_error(&before, 0) < 1e-5);
        rig.engine.seek(Position(2_000));
        assert_eq!(rig.engine.position(), Position(2_000), "at once, before any audio of it is heard");
        let after = rig.pull_until(ended);
        assert_eq!(after.len() / 2, 48_000, "the last second");
        assert!(max_error(&after, 96_000) < 1e-5, "continues from frame 96 000");
        assert_eq!(
            rig.seen,
            [BackendEvent::Started { load: LoadId(1) }, BackendEvent::Ended { load: LoadId(1), at: Position(3_000) }]
        );
    }

    /// A seek in the last half second of a track, after the decoder has moved on to the
    /// preloaded one: it belongs to the track being heard, and the gapless switch still follows.
    #[test]
    fn a_seek_just_before_a_gapless_switch_stays_in_the_track_heard() {
        let dir = tempfile::tempdir().unwrap();
        let a = test_audio::sine(dir.path(), "a", "flac", 0, 72_000);
        let b = test_audio::sine(dir.path(), "b", "flac", 72_000, 144_000);
        let mut rig = Rig::new(STEREO_48K);
        rig.engine.load(LoadId(1), file(&a), Position(0), true);
        rig.engine.preload(LoadId(2), file(&b));
        rig.pull_frames(60_000); // 1.25 s into a; the ring (0.5 s) already reaches into b
        std::thread::sleep(Duration::from_millis(50)); // let the decoder fill the ring
        rig.engine.seek(Position(500));
        let s = rig.pull_until(ended);
        assert_eq!(s.len() / 2, 144_000 - 24_000, "a from 0.5 s, then all of b");
        assert!(max_error(&s, 24_000) < 1e-5);
        assert_eq!(
            rig.seen,
            [
                BackendEvent::Started { load: LoadId(1) },
                BackendEvent::Advanced { from: LoadId(1), ended_at: Position(1_500), load: LoadId(2) },
                BackendEvent::Ended { load: LoadId(2), at: Position(1_500) },
            ]
        );
    }

    #[test]
    fn pause_holds_the_position_and_plays_silence() {
        let dir = tempfile::tempdir().unwrap();
        let a = test_audio::sine(dir.path(), "a", "flac", 0, 48_000);
        let mut rig = Rig::new(STEREO_48K);
        rig.engine.load(LoadId(1), file(&a), Position(0), true);
        let mut s = rig.pull_frames(12_000);
        assert_eq!(rig.engine.position(), Position(250));
        rig.engine.pause();
        let mut quiet = vec![1.0; 9_600];
        rig.renderer.render(&mut quiet);
        assert!(quiet.iter().all(|&x| x == 0.0), "silence while paused");
        assert_eq!(rig.engine.position(), Position(250));
        rig.engine.play();
        s.extend(rig.pull_until(ended));
        assert_eq!(s.len() / 2, 48_000, "nothing lost or repeated across the pause");
        assert!(max_error(&s, 0) < 1e-5);
    }

    /// A load that starts paused announces nothing (the player begins the play itself on play).
    #[test]
    fn a_paused_load_waits_and_announces_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let a = test_audio::sine(dir.path(), "a", "flac", 0, 24_000);
        let mut rig = Rig::new(STEREO_48K);
        rig.engine.load(LoadId(1), file(&a), Position(250), false);
        std::thread::sleep(Duration::from_millis(100));
        let mut quiet = vec![1.0; 9_600];
        rig.renderer.render(&mut quiet);
        assert!(quiet.iter().all(|&x| x == 0.0));
        assert_eq!(rig.engine.position(), Position(250));
        rig.engine.play();
        let s = rig.pull_until(ended);
        assert_eq!(s.len() / 2, 12_000);
        assert_eq!(rig.seen, [BackendEvent::Ended { load: LoadId(1), at: Position(500) }]);
    }

    #[test]
    fn volume_scales_the_amplitude() {
        let dir = tempfile::tempdir().unwrap();
        let a = test_audio::sine(dir.path(), "a", "flac", 0, 24_000);
        let mut rig = Rig::new(STEREO_48K);
        rig.engine.set_volume(Volume::new(50));
        rig.engine.load(LoadId(1), file(&a), Position(0), true);
        let s = rig.pull_until(ended);
        let peak = s.iter().copied().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!((peak - test_audio::AMPLITUDE * 0.25).abs() < 1e-3, "50 % → ×0.25, peak {peak}");
    }

    #[test]
    fn failures_are_reported_for_the_right_load() {
        let dir = tempfile::tempdir().unwrap();
        let mut rig = Rig::new(STEREO_48K);
        rig.engine.load(LoadId(1), Source::File(dir.path().join("missing.opus")), Position(0), true);
        rig.pull_until(ended);
        assert!(matches!(rig.seen.as_slice(), [BackendEvent::Failed { load: LoadId(1), .. }]), "{:?}", rig.seen);

        // A broken preload fails alone; the current track plays on and ends normally.
        let a = test_audio::sine(dir.path(), "a", "flac", 0, 24_000);
        let junk = dir.path().join("junk.opus");
        std::fs::write(&junk, b"not audio at all").unwrap();
        let mut rig = Rig::new(STEREO_48K);
        rig.engine.load(LoadId(1), file(&a), Position(0), true);
        rig.engine.preload(LoadId(2), file(&junk));
        let s = rig.pull_until(|e| e.iter().any(|e| matches!(e, BackendEvent::Ended { .. })));
        assert_eq!(s.len() / 2, 24_000);
        assert!(rig.seen.iter().any(|e| matches!(e, BackendEvent::Failed { load: LoadId(2), .. })), "{:?}", rig.seen);
        assert!(rig.seen.contains(&BackendEvent::Ended { load: LoadId(1), at: Position(500) }));
    }

    #[test]
    fn stop_silences_and_a_new_load_plays() {
        let dir = tempfile::tempdir().unwrap();
        let a = test_audio::sine(dir.path(), "a", "flac", 0, 48_000);
        let mut rig = Rig::new(STEREO_48K);
        rig.engine.load(LoadId(1), file(&a), Position(0), true);
        rig.pull_frames(4_800);
        rig.engine.stop();
        std::thread::sleep(Duration::from_millis(20));
        let mut quiet = vec![1.0; 9_600];
        rig.renderer.render(&mut quiet);
        assert!(quiet.iter().all(|&x| x == 0.0));
        rig.engine.load(LoadId(2), file(&a), Position(500), true);
        let s = rig.pull_until(|e| e.iter().any(|e| matches!(e, BackendEvent::Ended { load: LoadId(2), .. })));
        assert_eq!(s.len() / 2, 24_000);
        assert!(max_error(&s, 24_000) < 1e-5);
    }

    /// A 48 kHz file on a 44.1 kHz output keeps its duration (and its pitch).
    #[test]
    fn a_resampled_track_keeps_its_length() {
        let dir = tempfile::tempdir().unwrap();
        let a = test_audio::sine(dir.path(), "a", "opus", 0, 48_000);
        let mut rig = Rig::new(Spec { rate: 44_100, channels: 2 });
        rig.engine.load(LoadId(1), file(&a), Position(0), true);
        let s = rig.pull_until(ended);
        assert_eq!(s.len() / 2, 44_100);
        assert_eq!(rig.seen.last(), Some(&BackendEvent::Ended { load: LoadId(1), at: Position(1_000) }));
    }
}
