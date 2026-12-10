//! Media keys and MPRIS (TUI.md §How it runs; one of the owner's four "switch from tuna"
//! features): what plays is published to the desktop (playerctl, KDE/GNOME widgets, keyboard
//! media keys), and their requests become ordinary player [`Command`]s. Every client on a desktop
//! needs this (the TUI, the Tauri app), so it lives here; souvlaki does the D-Bus side (zbus).
//!
//! * **One thread owns the controls** ([`MediaKeys`]): souvlaki's handle isn't guaranteed to be
//!   `Send`, and a slow D-Bus must never stall a UI. UIs send [`NowPlaying`] through a channel.
//! * **Publish on change only** ([`Publisher`]; tuna's lesson 3): metadata when the track
//!   changes, playback when play/pause flips or the position jumps by ≥ 1 s from where it should
//!   be (a seek), volume when it changes. Publishing every frame backed up tuna's D-Bus queue.
//! * **No session bus** (a server, a container): [`MediaKeys::start`] fails and the client runs
//!   without it.

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig, SeekDirection,
};

use crate::audio::Volume;
use crate::library::Library;
use crate::player::{Command, Snapshot, Transport};
use chorus_domain::time::Position;

/// How far a plain "seek" key moves.
pub const SEEK_STEP: Duration = Duration::from_secs(5);
/// A position this far from the expected one is a seek, and is published.
const JUMP: Duration = Duration::from_secs(1);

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
    /// 0–1.
    pub volume: f64,
}

impl NowPlaying {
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
            volume: f64::from(snap.volume.percent()) / 100.0,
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
pub struct Changes {
    pub metadata: bool,
    pub playback: bool,
    pub volume: bool,
}

/// Decides what to publish (pure; `at` is a monotonic time).
#[derive(Debug, Default)]
pub struct Publisher {
    last: Option<(NowPlaying, Duration)>,
}

impl Publisher {
    pub fn diff(&mut self, now: &NowPlaying, at: Duration) -> Changes {
        let changes = match &self.last {
            None => Changes { metadata: true, playback: true, volume: true },
            Some((prev, then)) => {
                let expected =
                    if prev.state == State::Playing { prev.position + at.saturating_sub(*then) } else { prev.position };
                let drift = now.position.abs_diff(expected);
                Changes {
                    metadata: (&now.title, &now.artist, &now.album, now.duration, &now.art)
                        != (&prev.title, &prev.artist, &prev.album, prev.duration, &prev.art),
                    playback: now.state != prev.state || drift >= JUMP,
                    volume: (now.volume - prev.volume).abs() > 0.004,
                }
            }
        };
        // Keep the last *published* position as the reference, so slow drift still shows.
        if changes.playback || self.last.is_none() {
            self.last = Some((now.clone(), at));
        } else if let Some((prev, _)) = &mut self.last {
            let (position, state) = (prev.position, prev.state);
            *prev = NowPlaying { state, position, ..now.clone() };
        }
        changes
    }
}

/// The player command for a desktop request; `None` for requests a player doesn't take here
/// (raise, quit, open a URI, shuffle: shuffle waits for its own design pass).
pub fn command_for(event: &MediaControlEvent, position: Duration, duration: Option<Duration>) -> Option<Command> {
    let to = |at: Duration| {
        let at = duration.map_or(at, |d| at.min(d));
        Command::Seek(Position(u64::try_from(at.as_millis()).unwrap_or(u64::MAX)))
    };
    let seek = |forward: bool, by: Duration| to(if forward { position + by } else { position.saturating_sub(by) });
    Some(match event {
        MediaControlEvent::Play => Command::Play,
        MediaControlEvent::Pause => Command::Pause,
        MediaControlEvent::Toggle => Command::Toggle,
        MediaControlEvent::Next => Command::Next,
        MediaControlEvent::Previous => Command::Previous,
        MediaControlEvent::Stop => Command::Stop,
        MediaControlEvent::Seek(d) => seek(*d == SeekDirection::Forward, SEEK_STEP),
        MediaControlEvent::SeekBy(d, by) => seek(*d == SeekDirection::Forward, *by),
        MediaControlEvent::SetPosition(MediaPosition(at)) => to(*at),
        MediaControlEvent::SetVolume(v) => {
            // Clamped to 0–100 first, so the cast is exact.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let percent = (v.clamp(0.0, 1.0) * 100.0).round() as u8;
            Command::SetVolume(Volume::new(percent))
        }
        _ => return None,
    })
}

/// The desktop's media controls, on their own thread.
#[derive(Debug)]
pub struct MediaKeys {
    tx: mpsc::Sender<NowPlaying>,
}

impl MediaKeys {
    /// Register as `dbus_name` (MPRIS: `org.mpris.MediaPlayer2.<dbus_name>`); requests go to
    /// `send`. Fails without a session bus.
    pub fn start(dbus_name: &str, display_name: &str, send: impl Fn(Command) + Send + 'static) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel::<NowPlaying>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let (dbus_name, display_name) = (dbus_name.to_owned(), display_name.to_owned());
        std::thread::Builder::new()
            .name("media-keys".into())
            .spawn(move || run(&dbus_name, &display_name, &rx, &ready_tx, send))
            .map_err(|e| e.to_string())?;
        ready_rx.recv().map_err(|e| e.to_string())??;
        Ok(Self { tx })
    }

    /// Tell the desktop what plays (cheap: published only when something changed).
    pub fn update(&self, now: NowPlaying) {
        let _ = self.tx.send(now);
    }
}

/// The last published position, when it was published, the track's length, and whether it plays.
type Where = (Duration, Instant, Option<Duration>, bool);

fn run(
    dbus_name: &str,
    display_name: &str,
    rx: &mpsc::Receiver<NowPlaying>,
    ready: &mpsc::Sender<Result<(), String>>,
    send: impl Fn(Command) + Send + 'static,
) {
    let config = PlatformConfig { dbus_name, display_name, hwnd: None };
    let mut controls = match MediaControls::new(config) {
        Ok(c) => c,
        Err(e) => return drop(ready.send(Err(format!("{e:?}")))),
    };
    // Where playback is, for relative seeks.
    let at: Arc<Mutex<Where>> = Arc::new(Mutex::new((Duration::ZERO, Instant::now(), None, false)));
    let seen = at.clone();
    let attached = controls.attach(move |event| {
        let (position, since, duration, playing) = *seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = if playing { position + since.elapsed() } else { position };
        if let Some(cmd) = command_for(&event, now, duration) {
            send(cmd);
        }
    });
    if let Err(e) = attached {
        return drop(ready.send(Err(format!("{e:?}"))));
    }
    let _ = ready.send(Ok(()));
    let start = Instant::now();
    let mut publisher = Publisher::default();
    while let Ok(now) = rx.recv() {
        let changes = publisher.diff(&now, start.elapsed());
        *at.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            (now.position, Instant::now(), now.duration, now.state == State::Playing);
        if changes.metadata {
            let _ = controls.set_metadata(MediaMetadata {
                title: Some(&now.title),
                artist: Some(&now.artist),
                album: Some(&now.album),
                cover_url: now.art.as_deref(),
                duration: now.duration,
            });
        }
        if changes.playback {
            let progress = Some(MediaPosition(now.position));
            let _ = controls.set_playback(match now.state {
                State::Playing => MediaPlayback::Playing { progress },
                State::Paused => MediaPlayback::Paused { progress },
                State::Stopped => MediaPlayback::Stopped,
            });
        }
        if changes.volume {
            let _ = controls.set_volume(now.volume);
        }
    }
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
            volume: 0.5,
        }
    }

    #[test]
    fn publishes_only_flips_jumps_and_new_tracks() {
        let mut p = Publisher::default();
        let s = Duration::from_secs;
        assert_eq!(p.diff(&np(State::Playing, 10), s(0)), Changes { metadata: true, playback: true, volume: true });
        // Playing on as expected: nothing to say, for many ticks.
        for t in 1..20 {
            assert_eq!(p.diff(&np(State::Playing, 10 + t), s(t)), Changes::default(), "tick {t}");
        }
        // A seek: the position is 30 s off.
        assert!(p.diff(&np(State::Playing, 60), s(20)).playback);
        // Pause flips.
        assert!(p.diff(&np(State::Paused, 60), s(21)).playback);
        assert_eq!(p.diff(&np(State::Paused, 60), s(40)), Changes::default());
        let mut next = np(State::Paused, 60);
        next.title = "u".into();
        next.volume = 0.8;
        let c = p.diff(&next, s(41));
        assert!(c.metadata && c.volume && !c.playback);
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
        let at = Duration::from_secs(10);
        let len = Some(Duration::from_secs(12));
        assert_eq!(command_for(&MediaControlEvent::Toggle, at, len), Some(Command::Toggle));
        assert_eq!(
            command_for(&MediaControlEvent::Seek(SeekDirection::Forward), at, len),
            Some(Command::Seek(Position(12_000))),
            "clamped to the track's end"
        );
        assert_eq!(
            command_for(&MediaControlEvent::SeekBy(SeekDirection::Backward, Duration::from_secs(30)), at, len),
            Some(Command::Seek(Position(0)))
        );
        assert_eq!(
            command_for(&MediaControlEvent::SetPosition(MediaPosition(Duration::from_secs(3))), at, len),
            Some(Command::Seek(Position(3_000)))
        );
        assert_eq!(
            command_for(&MediaControlEvent::SetVolume(0.42), at, len),
            Some(Command::SetVolume(Volume::new(42)))
        );
        assert_eq!(command_for(&MediaControlEvent::Raise, at, len), None);
        assert_eq!(command_for(&MediaControlEvent::SetShuffle(true), at, len), None);
    }
}
