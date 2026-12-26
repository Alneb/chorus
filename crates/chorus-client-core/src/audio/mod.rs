//! The audio backend seam (docs/design/CLIENT-CORE.md §AudioBackend).
//!
//! A backend plays **one track now and, for gapless playback, one next** — never a playlist. The
//! player actor owns the queue; the backend owns only samples and a clock. Every instruction
//! carries a [`LoadId`], and every [`BackendEvent`] carries it back, so the actor can ignore
//! events about loads it has already replaced (the race tuna fought by following mpv's
//! `playlist_pos`).
//!
//! Implementations: [`fake::FakeBackend`] (tests), and [`engine::Engine`]: symphonia (+ libopus)
//! → lock-free ring → an [`output::Output`] (the cpal device behind the `cpal` feature, a WAV
//! file, or silence). Start one with [`output::open`].

use std::fmt::Debug;
use std::path::PathBuf;

use chorus_domain::time::{Position, Speed};

pub mod convert;
pub mod decode;
pub mod disc;
mod drawn;
pub mod engine;
pub mod fake;
pub mod output;
pub mod sound;
pub mod source;
pub mod spectrum;
mod stretch;
#[cfg(any(test, feature = "test-util"))]
pub mod test_audio;

/// One instruction to load or preload something; events about it carry the same id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LoadId(pub u64);

/// A stream URL, with the login gate's header when the server sits behind one.
#[derive(Clone, PartialEq, Eq)]
pub struct StreamUrl {
    pub url: String,
    pub gate: Option<crate::gate::Gate>,
    /// Read in parts of this many bytes: YouTube slows down one long answer.
    pub part: Option<u64>,
    /// The same song elsewhere (the server's stream), read on from where this one stops working.
    pub spare: Option<Box<StreamUrl>>,
    /// Who hears whether it could be read.
    pub hears: Option<Hears>,
    /// For the server's stream: what is left when the server can't get the song now.
    pub last: Option<LastWay>,
}

/// Given why the server has no stream: the song elsewhere, or the reasons on both sides for the listener. It waits for
/// the network, so only the audio threads call it.
#[derive(Clone)]
pub struct LastWay(pub std::sync::Arc<AskElsewhere>);

/// Given why the server has no stream: the song elsewhere, or the reasons.
pub type AskElsewhere = dyn Fn(&str) -> Result<StreamUrl, String> + Send + Sync;

impl std::fmt::Debug for LastWay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LastWay")
    }
}

/// What is left when a stream fails doesn't make it another one.
impl PartialEq for LastWay {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for LastWay {}

/// Told `true` when a stream opens, `false` when it is refused or breaks off for good.
#[derive(Clone)]
pub struct Hears(pub std::sync::Arc<dyn Fn(bool) + Send + Sync>);

impl std::fmt::Debug for Hears {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Hears")
    }
}

/// Who hears of a stream doesn't make it another one.
impl PartialEq for Hears {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Hears {}

impl std::fmt::Debug for StreamUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The URL carries a signature: only its path is shown.
        let path = self.url.split('?').next().unwrap_or_default();
        f.debug_struct("StreamUrl").field("url", &path).field("gate", &self.gate).finish_non_exhaustive()
    }
}

impl From<&str> for StreamUrl {
    fn from(url: &str) -> Self {
        url.to_owned().into()
    }
}

impl From<String> for StreamUrl {
    fn from(url: String) -> Self {
        Self { url, gate: None, part: None, spare: None, hears: None, last: None }
    }
}

/// Where the audio comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A (signed) stream URL.
    Url(StreamUrl),
    /// A file of the offline cache.
    File(PathBuf),
    /// A song of the audio CD in this computer's drive.
    Disc(disc::DiscSong),
}

/// Output volume, 0–100 %.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Volume(u8);

impl Volume {
    pub const MAX: Self = Self(100);

    /// Values above 100 are clamped.
    pub fn new(percent: u8) -> Self {
        Self(percent.min(100))
    }

    pub const fn percent(self) -> u8 {
        self.0
    }
}

impl Default for Volume {
    fn default() -> Self {
        Self::MAX
    }
}

/// What a backend reports, asynchronously.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackendEvent {
    /// The load began making sound. Only for [`AudioBackend::load`] with `play`: a load that
    /// starts paused begins when the player says so, and a seek is no new start.
    Started { load: LoadId },
    /// The current load ended at `ended_at` and the preloaded `load` took over without a gap.
    Advanced { from: LoadId, ended_at: Position, load: LoadId },
    /// The load played to its end (nothing was preloaded).
    Ended { load: LoadId, at: Position },
    /// The load (or the preload) can't be played (any more); `at` is where it stopped, because
    /// after a failure the backend may no longer know (found by the player's tests).
    Failed { load: LoadId, at: Position, error: String },
    /// The sound stopped because nothing more of the load has come yet; it goes on by itself.
    Dry { load: LoadId },
    /// Enough has come: the sound goes on.
    Flows { load: LoadId },
}

/// See the module docs. Every method returns at once; real work happens on the backend's own
/// threads, and results come back as [`BackendEvent`]s.
pub trait AudioBackend: Send + Debug {
    /// Facts the sound chain uses for `load` (its loudness, its place on its album); called just
    /// before [`Self::load`] or [`Self::preload`]. A backend without a sound chain ignores it.
    fn describe(&mut self, _load: LoadId, _sound: sound::TrackSound) {}
    /// Replace whatever plays with `source` from `start`, playing or paused. Drops any preload.
    fn load(&mut self, load: LoadId, source: Source, start: Position, play: bool);
    /// Decode `source` ahead, to follow the current load without a gap. Replaces an earlier preload.
    fn preload(&mut self, load: LoadId, source: Source);
    fn cancel_preload(&mut self);
    fn play(&mut self);
    fn pause(&mut self);
    fn seek(&mut self, to: Position);
    /// Silence and forget the current load and the preload.
    fn stop(&mut self);
    fn set_volume(&mut self, volume: Volume);
    /// The position in the current load.
    fn position(&self) -> Position;
    /// How fast it moves.
    fn speed(&self) -> Speed {
        Speed::default()
    }
}
