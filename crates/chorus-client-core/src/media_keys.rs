//! Media keys and MPRIS (TUI.md §How it runs; one of the owner's four "switch from tuna"
//! features): what plays is published to the desktop (playerctl, KDE/GNOME widgets, keyboard
//! media keys), and their requests come back as [`Request`]s, most of them ordinary player
//! [`Command`]s. Every client on a desktop needs this (the TUI, the Tauri app), so it lives here.
//!
//! * **A thread of its own** ([`MediaKeys`]): a slow D-Bus must never stall a UI. UIs send [`NowPlaying`]
//!   through a channel.
//! * **Publish on change only** ([`Publisher`]; tuna's lesson 3): metadata when the track
//!   changes, a seek when the position jumps by ≥ 1 s from where it should be, the rest when it
//!   changes. Publishing every frame backed up tuna's D-Bus queue.
//! * **No session bus** (a server, a container), or another system than Linux: [`MediaKeys::start`] fails
//!   and the client runs without it.

#[cfg(target_os = "linux")]
mod mpris;

use std::time::{Duration, Instant};

use chorus_domain::queue::Repeat;
use chorus_domain::time::Position;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use crate::audio::Volume;
use crate::library::Library;
use crate::player::{Command, Snapshot, Transport};

/// A position this far from the expected one is a seek, and is published.
const JUMP: Duration = Duration::from_secs(1);

/// Who the desktop is told plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// The last part of its name on the bus, `org.mpris.MediaPlayer2.<bus>`.
    pub bus: String,
    /// What people read.
    pub name: String,
    /// Its launcher's file name without `.desktop`: the desktop shows that one's icon.
    pub launcher: String,
    /// It has a window to bring to the front ([`Request::Raise`]).
    pub raises: bool,
}

/// What the desktop asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Player(Command),
    /// On or off; the client knows which way of shuffling its user chose.
    Shuffle(bool),
    Repeat(Repeat),
    /// Show the window.
    Raise,
}

impl From<Command> for Request {
    fn from(c: Command) -> Self {
        Self::Player(c)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Playing,
    Paused,
    Stopped,
}

/// What the desktop is told.
#[derive(Debug, Clone, PartialEq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: Option<Duration>,
    /// `file://…` of the cached cover.
    pub art: Option<String>,
    pub state: State,
    pub position: Duration,
    /// How fast it plays: 1 is the song's own speed.
    pub rate: f64,
    /// 0–1.
    pub volume: f64,
    pub shuffle: bool,
    pub repeat: Repeat,
}

impl NowPlaying {
    /// Before anything was told.
    #[cfg(target_os = "linux")]
    fn nothing() -> Self {
        Self {
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            duration: None,
            art: None,
            state: State::Stopped,
            position: Duration::ZERO,
            rate: 1.0,
            volume: 1.0,
            shuffle: false,
            repeat: Repeat::Off,
        }
    }

    /// From a player snapshot: `position` is the snapshot's extrapolated position, `art` the
    /// cached cover file of the playing album, if any.
    pub fn from_snapshot(
        snap: &Snapshot,
        library: &Library,
        position: Position,
        art: Option<&std::path::Path>,
    ) -> Self {
        let track = snap.queue.current_track().and_then(|t| library.track(t));
        let state = match snap.transport {
            Transport::Playing | Transport::Loading => State::Playing,
            Transport::Paused => State::Paused,
            Transport::Idle | Transport::Stopped => State::Stopped,
        };
        Self {
            title: track.map(|t| t.title.clone()).unwrap_or_default(),
            artist: track.map(|t| t.credit.clone()).unwrap_or_default(),
            album: track.map(|t| t.album_title.clone()).unwrap_or_default(),
            duration: track.and_then(|t| t.duration_ms).map(Duration::from_millis),
            art: art.and_then(art_url),
            state: if track.is_none() { State::Stopped } else { state },
            position: Duration::from_millis(position.0),
            rate: f64::from(snap.speed.percent()) / 100.0,
            volume: f64::from(snap.volume.percent()) / 100.0,
            shuffle: snap.queue.shuffle().is_some(),
            repeat: snap.queue.repeat(),
        }
    }
}

/// `mpris:artUrl` for a cached cover: a percent-encoded `file://` URL of an absolute path (a
/// space or a non-ASCII letter in the data dir must not break the URI), `None` for a relative
/// path, which no desktop could open. Local files with a real image extension are what mpv-mpris
/// and other local players publish; KDE's and GNOME's widgets load those directly.
pub fn art_url(path: &std::path::Path) -> Option<String> {
    reqwest::Url::from_file_path(path).ok().map(String::from)
}

/// Which parts changed since the last publish.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[expect(clippy::struct_excessive_bools, reason = "each is a property of the desktop's by itself")]
pub struct Changes {
    /// Another song, and not only its cover.
    pub song: bool,
    pub metadata: bool,
    pub state: bool,
    /// The position isn't where time brought it.
    pub jump: bool,
    pub rate: bool,
    pub volume: bool,
    pub shuffle: bool,
    pub repeat: bool,
}

impl Changes {
    pub fn any(self) -> bool {
        self != Self::default()
    }
}

/// Decides what to publish (pure; `at` is a monotonic time).
#[derive(Debug, Default)]
pub struct Publisher {
    last: Option<(NowPlaying, Duration)>,
}

impl Publisher {
    pub fn diff(&mut self, now: &NowPlaying, at: Duration) -> Changes {
        let Some((prev, then)) = &mut self.last else {
            self.last = Some((now.clone(), at));
            return Changes {
                song: true,
                metadata: true,
                state: true,
                jump: false,
                rate: true,
                volume: true,
                shuffle: true,
                repeat: true,
            };
        };
        let passed = if prev.state == State::Playing { at.saturating_sub(*then) } else { Duration::ZERO };
        let expected = prev.position + passed.mul_f64(prev.rate);
        let song = (&now.title, &now.artist, &now.album, now.duration)
            != (&prev.title, &prev.artist, &prev.album, prev.duration);
        let changes = Changes {
            song,
            metadata: song || now.art != prev.art,
            state: now.state != prev.state,
            jump: now.position.abs_diff(expected) >= JUMP,
            rate: (now.rate - prev.rate).abs() > 0.004,
            volume: (now.volume - prev.volume).abs() > 0.004,
            shuffle: now.shuffle != prev.shuffle,
            repeat: now.repeat != prev.repeat,
        };
        // The last *published* position stays the reference, so slow drift still shows.
        if changes.state || changes.jump || changes.rate {
            (*prev, *then) = (now.clone(), at);
        } else {
            *prev = NowPlaying { position: prev.position, ..now.clone() };
        }
        changes
    }
}

/// To `micros` into a song of this `length`; `None` before its start or after its end, where a desktop's
/// request for a place is to be ignored.
fn seek_to(micros: i64, length: Option<Duration>) -> Option<Command> {
    let at = Duration::from_micros(u64::try_from(micros).ok()?);
    length.is_none_or(|l| at <= l).then(|| seek(at))
}

/// `micros` on from `at`, or back; no further than the song goes.
fn seek_by(at: Duration, micros: i64, length: Option<Duration>) -> Command {
    let by = Duration::from_micros(micros.unsigned_abs());
    let to = if micros < 0 { at.saturating_sub(by) } else { at + by };
    seek(length.map_or(to, |l| to.min(l)))
}

fn seek(at: Duration) -> Command {
    Command::Seek(Position(u64::try_from(at.as_millis()).unwrap_or(u64::MAX)))
}

/// `to` is 0 to 1, or whatever else a desktop says.
fn volume(to: f64) -> Command {
    // Clamped to 0–100 first, so the cast is exact; nonsense (NaN) is 0.
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0..=100")]
    let percent = (to.clamp(0.0, 1.0) * 100.0).round() as u8;
    Command::SetVolume(Volume::new(percent))
}

/// The desktop's media controls, on their own thread.
#[derive(Debug)]
pub struct MediaKeys {
    tx: UnboundedSender<NowPlaying>,
}

impl MediaKeys {
    /// Register `app`; requests go to `send`. Fails without a session bus, or when the name is taken.
    pub fn start(app: App, send: impl Fn(Request) + Send + 'static) -> Result<Self, String> {
        let (tx, rx) = mpsc::unbounded_channel();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        std::thread::Builder::new()
            .name("media-keys".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
                match runtime {
                    Ok(runtime) => runtime.block_on(run(app, rx, &ready_tx, send)),
                    Err(e) => drop(ready_tx.send(Err(e.to_string()))),
                }
            })
            .map_err(|e| e.to_string())?;
        ready_rx.recv().map_err(|e| e.to_string())??;
        Ok(Self { tx })
    }

    /// Tell the desktop what plays (cheap: published only when something changed).
    pub fn update(&self, now: NowPlaying) {
        let _ = self.tx.send(now);
    }
}

type Ready = std::sync::mpsc::Sender<Result<(), String>>;

#[cfg(target_os = "linux")]
async fn run(app: App, mut told: UnboundedReceiver<NowPlaying>, ready: &Ready, send: impl Fn(Request)) {
    let (asks, mut asked) = mpsc::unbounded_channel();
    let bus = match mpris::OnBus::new(app, asks).await {
        Ok(bus) => bus,
        Err(e) => return drop(ready.send(Err(e.to_string()))),
    };
    let _ = ready.send(Ok(()));
    let start = Instant::now();
    let mut publisher = Publisher::default();
    loop {
        tokio::select! {
            now = told.recv() => {
                let Some(now) = now else { return };
                let changes = publisher.diff(&now, start.elapsed());
                if changes.any()
                    && let Err(e) = bus.tell(now, changes).await
                {
                    tracing::debug!(error = %e, "the desktop wasn't told what plays");
                }
            }
            Some(request) = asked.recv() => send(request),
        }
    }
}

#[cfg(not(target_os = "linux"))]
#[expect(clippy::unused_async, reason = "as on Linux")]
async fn run(_app: App, _told: UnboundedReceiver<NowPlaying>, ready: &Ready, _send: impl Fn(Request)) {
    let _ = ready.send(Err("media keys work on Linux only".into()));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn np(state: State, pos: u64) -> NowPlaying {
        NowPlaying {
            title: "t".into(),
            artist: "a".into(),
            album: "b".into(),
            duration: Some(Duration::from_secs(200)),
            art: None,
            state,
            position: Duration::from_secs(pos),
            rate: 1.0,
            volume: 0.5,
            shuffle: false,
            repeat: Repeat::Off,
        }
    }

    #[test]
    fn publishes_only_flips_jumps_and_new_tracks() {
        let mut p = Publisher::default();
        let s = Duration::from_secs;
        let first = p.diff(&np(State::Playing, 10), s(0));
        assert!(first.song && first.metadata && first.state && first.volume && !first.jump);
        // Playing on as expected: nothing to say, for many ticks.
        for t in 1..20 {
            assert_eq!(p.diff(&np(State::Playing, 10 + t), s(t)), Changes::default(), "tick {t}");
        }
        // A seek: the position is 30 s off.
        assert_eq!(p.diff(&np(State::Playing, 60), s(20)), Changes { jump: true, ..Changes::default() });
        // Pause flips.
        assert_eq!(p.diff(&np(State::Paused, 60), s(20)), Changes { state: true, ..Changes::default() });
        assert_eq!(p.diff(&np(State::Paused, 60), s(40)), Changes::default());
        let next = NowPlaying { title: "u".into(), volume: 0.8, shuffle: true, ..np(State::Paused, 60) };
        let expected = Changes { song: true, metadata: true, volume: true, shuffle: true, ..Changes::default() };
        assert_eq!(p.diff(&next, s(41)), expected);
    }

    #[test]
    fn at_another_speed_the_position_moves_with_it() {
        let mut p = Publisher::default();
        let s = Duration::from_secs;
        let fast = |pos| NowPlaying { rate: 2.0, ..np(State::Playing, pos) };
        p.diff(&fast(10), s(0));
        assert_eq!(p.diff(&fast(30), s(10)), Changes::default());
        assert!(p.diff(&fast(40), s(11)).jump);
    }

    #[test]
    fn art_urls_are_encoded_file_urls() {
        let p = std::path::Path::new("/home/a b/.local/share/chorus/covers/x é.jpg");
        assert_eq!(art_url(p).as_deref(), Some("file:///home/a%20b/.local/share/chorus/covers/x%20%C3%A9.jpg"));
        assert_eq!(art_url(std::path::Path::new("covers/x.jpg")), None, "relative paths can't be opened");
    }

    /// A changed cover alone (it finished loading after the track started) republishes the
    /// metadata: that is how MPRIS gets art the TUI fetched late.
    #[test]
    fn late_art_republishes_the_metadata() {
        let mut p = Publisher::default();
        let s = Duration::from_secs;
        p.diff(&np(State::Playing, 10), s(0));
        let mut with_art = np(State::Playing, 11);
        with_art.art = Some("file:///c/x.jpg".into());
        assert_eq!(p.diff(&with_art, s(1)), Changes { metadata: true, ..Changes::default() });
    }

    #[test]
    fn desktop_requests_become_commands() {
        let (at, length) = (Duration::from_secs(10), Some(Duration::from_secs(12)));
        assert_eq!(seek_by(at, 5_000_000, length), Command::Seek(Position(12_000)), "no further than the end");
        assert_eq!(seek_by(at, -30_000_000, length), Command::Seek(Position(0)));
        assert_eq!(seek_to(3_000_000, length), Some(Command::Seek(Position(3_000))));
        assert_eq!((seek_to(-1, length), seek_to(13_000_000, length)), (None, None));
        assert_eq!(volume(0.42), Command::SetVolume(Volume::new(42)));
        assert_eq!(volume(f64::NAN), Command::SetVolume(Volume::new(0)));
    }
}
