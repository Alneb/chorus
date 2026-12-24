//! The D-Bus side of [`super`]: `org.mpris.MediaPlayer2` and its `Player` interface, on the session bus.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tokio::sync::mpsc::UnboundedSender;
use zbus::object_server::SignalEmitter;
use zbus::{Connection, ObjectPath, Variant, connection, interface};

use super::{App, Changes, NowPlaying, Repeat, Request, State, seek_by, seek_to, volume};
use crate::player::Command;

const PATH: &str = "/org/mpris/MediaPlayer2";
/// Said when nothing is loaded.
const NO_TRACK: &str = "/org/mpris/MediaPlayer2/TrackList/NoTrack";

/// What plays, and since when it is where it was.
#[derive(Debug)]
struct Told {
    now: NowPlaying,
    at: Instant,
    /// Counts the songs told of: a desktop that asks for a place in an earlier one is late.
    song: u64,
}

impl Told {
    fn position(&self) -> Duration {
        if self.now.state == State::Playing {
            self.now.position + self.at.elapsed().mul_f64(self.now.rate)
        } else {
            self.now.position
        }
    }

    fn track(&self) -> String {
        if self.now.state == State::Stopped { NO_TRACK.into() } else { format!("/org/chorus/song/{}", self.song) }
    }
}

/// The app itself.
#[derive(Debug)]
struct Root {
    app: App,
    asks: UnboundedSender<Request>,
}

#[expect(clippy::unused_self, reason = "properties of the interface")]
#[interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {
        let _ = self.asks.send(Request::Raise);
    }

    // Allowed to do nothing: `CanQuit` says so.
    fn quit(&self) {}

    #[zbus(property)]
    fn can_raise(&self) -> bool {
        self.app.raises
    }

    #[zbus(property)]
    fn can_quit(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn identity(&self) -> &str {
        &self.app.name
    }

    #[zbus(property)]
    fn desktop_entry(&self) -> &str {
        &self.app.launcher
    }

    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        Vec::new()
    }
}

/// The player.
#[derive(Debug)]
struct Player {
    told: Arc<Mutex<Told>>,
    asks: UnboundedSender<Request>,
}

impl Player {
    fn ask(&self, request: impl Into<Request>) {
        let _ = self.asks.send(request.into());
    }

    fn told<T>(&self, read: impl FnOnce(&mut Told) -> T) -> T {
        read(&mut self.told.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

fn micros(d: Duration) -> i64 {
    i64::try_from(d.as_micros()).unwrap_or(i64::MAX)
}

// `CanControl` and its like are properties a desktop reads of each player, though they never change here.
#[expect(clippy::unused_self, reason = "properties of the interface")]
#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn next(&self) {
        self.ask(Command::Next);
    }

    fn previous(&self) {
        self.ask(Command::Previous);
    }

    fn pause(&self) {
        self.ask(Command::Pause);
    }

    fn play_pause(&self) {
        self.ask(Command::Toggle);
    }

    fn stop(&self) {
        self.ask(Command::Stop);
    }

    fn play(&self) {
        self.ask(Command::Play);
    }

    fn seek(&self, offset: i64) {
        self.ask(self.told(|t| seek_by(t.position(), offset, t.now.duration)));
    }

    #[expect(clippy::needless_pass_by_value, reason = "the interface hands it over")]
    fn set_position(&self, track_id: ObjectPath<'_>, position: i64) {
        let to = self.told(|t| (t.track() == track_id.as_str()).then(|| seek_to(position, t.now.duration)).flatten());
        if let Some(to) = to {
            self.ask(to);
        }
    }

    fn open_uri(&self, uri: &str) -> zbus::fdo::Result<()> {
        Err(zbus::fdo::Error::NotSupported(format!("chorus opens no addresses: {uri}")))
    }

    #[zbus(signal)]
    async fn seeked(emitter: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> &str {
        match self.told(|t| t.now.state) {
            State::Playing => "Playing",
            State::Paused => "Paused",
            State::Stopped => "Stopped",
        }
    }

    #[zbus(property)]
    fn loop_status(&self) -> &str {
        match self.told(|t| t.now.repeat) {
            Repeat::Off => "None",
            Repeat::All => "Playlist",
            Repeat::One => "Track",
        }
    }

    // A setter answers with the property as it reads then, so what was asked for is taken as done; what the
    // player makes of it is told after.
    #[zbus(property)]
    fn set_loop_status(&self, status: &str) -> zbus::fdo::Result<()> {
        let repeat = match status {
            "None" => Repeat::Off,
            "Playlist" => Repeat::All,
            "Track" => Repeat::One,
            _ => return Err(zbus::fdo::Error::InvalidArgs("None, Track or Playlist".into())),
        };
        self.told(|t| t.now.repeat = repeat);
        self.ask(Request::Repeat(repeat));
        Ok(())
    }

    #[zbus(property)]
    fn shuffle(&self) -> bool {
        self.told(|t| t.now.shuffle)
    }

    #[zbus(property)]
    fn set_shuffle(&self, on: bool) {
        self.told(|t| t.now.shuffle = on);
        self.ask(Request::Shuffle(on));
    }

    #[zbus(property)]
    fn rate(&self) -> f64 {
        self.told(|t| t.now.rate)
    }

    // The speed is set in chorus: a desktop is told that it can't change it.
    #[zbus(property)]
    fn set_rate(&self, rate: f64) {
        tracing::debug!(rate, "a desktop asked for another speed");
    }

    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        self.rate()
    }

    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        self.rate()
    }

    #[zbus(property)]
    fn volume(&self) -> f64 {
        self.told(|t| t.now.volume)
    }

    #[zbus(property)]
    fn set_volume(&self, to: f64) {
        self.told(|t| t.now.volume = to.clamp(0.0, 1.0));
        self.ask(volume(to));
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        micros(self.told(|t| t.position()))
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<&str, Variant<'_>> {
        self.told(|t| {
            let mut of = HashMap::new();
            if let Ok(id) = ObjectPath::try_from(t.track()) {
                of.insert("mpris:trackid", Variant::from(id));
            }
            of.insert("xesam:title", Variant::from(t.now.title.clone()));
            of.insert("xesam:artist", Variant::from(vec![t.now.artist.clone()]));
            of.insert("xesam:album", Variant::from(t.now.album.clone()));
            if let Some(length) = t.now.duration {
                of.insert("mpris:length", Variant::from(micros(length)));
            }
            if let Some(art) = &t.now.art {
                of.insert("mpris:artUrl", Variant::from(art.clone()));
            }
            of
        })
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_seek(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }
}

/// The player on the session bus, for as long as this is held.
#[derive(Debug)]
pub(super) struct OnBus {
    bus: Connection,
    told: Arc<Mutex<Told>>,
}

impl OnBus {
    /// Take `app`'s name on the bus; what a desktop asks for goes to `asks`.
    pub(super) async fn new(app: App, asks: UnboundedSender<Request>) -> zbus::Result<Self> {
        let told = Arc::new(Mutex::new(Told { now: NowPlaying::nothing(), at: Instant::now(), song: 0 }));
        let name = format!("org.mpris.MediaPlayer2.{}", app.bus);
        let player = Player { told: told.clone(), asks: asks.clone() };
        // The objects first: who sees the name asks for them at once.
        let bus = connection::Builder::session()
            .serve_at(PATH, Root { app, asks })
            .serve_at(PATH, player)
            .name(name)
            .build()
            .await?;
        Ok(Self { bus, told })
    }

    /// Tell the desktop `now`, of which `changes` are new to it.
    pub(super) async fn tell(&self, now: NowPlaying, changes: Changes) -> zbus::Result<()> {
        let position = now.position;
        {
            let mut told = self.told.lock().unwrap_or_else(PoisonError::into_inner);
            told.song += u64::from(changes.song);
            (told.now, told.at) = (now, Instant::now());
        }
        let served = self.bus.object_server().interface::<_, Player>(PATH).await?;
        let to = served.signal_emitter();
        let player = served.get().await;
        if changes.metadata {
            player.metadata_changed(to).await?;
        }
        if changes.state {
            player.playback_status_changed(to).await?;
        }
        if changes.jump {
            Player::seeked(to, micros(position)).await?;
        }
        if changes.volume {
            player.volume_changed(to).await?;
        }
        if changes.shuffle {
            player.shuffle_changed(to).await?;
        }
        if changes.repeat {
            player.loop_status_changed(to).await?;
        }
        if changes.rate {
            player.rate_changed(to).await?;
            player.minimum_rate_changed(to).await?;
            player.maximum_rate_changed(to).await?;
        }
        Ok(())
    }
}
