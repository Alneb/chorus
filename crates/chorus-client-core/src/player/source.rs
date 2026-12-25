//! Where the player's audio comes from: a track turned into something the backend opens, and the
//! parts of a stream that aren't music (G-256).

use std::collections::{HashMap, HashSet};
use std::fmt::Debug;
use std::sync::{Arc, Mutex};

use chorus_domain::audio::Codec;
use chorus_domain::copy_rule::Network;
use chorus_domain::id::{CopyUid, RecordingUid, TrackUid};
use chorus_domain::skip::{SkipSegment, skip_target};
use chorus_domain::time::{DurationMs, Position};
use chorus_wire::library::TrackDto;
use tracing::warn;

use super::BoxFuture;
use crate::api::{Api, Failure};
use crate::audio::sound::{Place, TrackSound};
use crate::audio::{Source, StreamUrl};
use crate::lookup::{LookUps, PART};
use crate::taste::Known;

/// A skip to the end lands this long before it, so the track ends by itself (gaplessly, and as
/// completed) instead of seeking past its last frame.
const BEFORE_END_MS: u64 = 500;

/// Of a song that is nowhere but on a CD [G-485].
const ON_A_DISC: &str = "This song is only on a CD: put it into this computer's drive.";

/// What [`TrackSource::source`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playable {
    pub source: Source,
    /// It streams from a provider, so it may have parts to skip ([`TrackSource::skips`]).
    pub streamed: bool,
    pub duration: Option<DurationMs>,
    /// Its loudness and its place on its album (ReplayGain, crossfade).
    pub sound: TrackSound,
}

/// What the sound chain needs of a track.
pub(crate) fn sound_of(t: &TrackDto) -> TrackSound {
    TrackSound { loudness: t.loudness, place: t.number.map(|number| Place { album: t.album_id, disc: t.disc, number }) }
}

/// Turns a track into something the backend can play (an offline file, else a signed URL).
pub trait TrackSource: Send + Sync + Debug {
    fn source(&self, track: TrackUid) -> BoxFuture<'static, Result<Playable, String>>;

    /// The parts of a streamed track to jump over (G-256). Asked while it loads: a slow answer
    /// delays a skip, never the music.
    fn skips(&self, _track: TrackUid) -> BoxFuture<'static, Vec<SkipSegment>> {
        Box::pin(async { Vec::new() })
    }

    /// While the server is away: the tracks that play without it. `None`: the server is there.
    fn kept_while_away(&self) -> BoxFuture<'static, Option<HashSet<TrackUid>>> {
        Box::pin(async { None })
    }

    /// What is known of `tracks` here, for a shuffle.
    fn known(&self, _tracks: Vec<TrackUid>) -> BoxFuture<'static, Known> {
        Box::pin(async { Known::default() })
    }
}

/// Why the server gave no stream, for the listener.
async fn no_stream(api: &Api, e: Failure) -> String {
    let why = match &e {
        // It may be news to the line: until that says so the song counts as a bad one.
        Failure::Away(why) => api.line().verdict().await.or(Some(*why)),
        Failure::Unreachable(_) => api.line().verdict().await,
        // Else the next songs, refused as fast, would be run through while the server restarts, and the music stop.
        e if e.is_a_proxys() => api.line().verdict().await,
        _ => None,
    };
    why.map_or_else(|| e.to_string(), |why| format!("This song isn't on this device, and {why}."))
}

/// "Play this copy" [G-213]: the copy the next play of a track streams instead of the server's
/// pick, used once (the play after that is the usual pick again). Shared by the UI and the source.
#[derive(Debug, Clone, Default)]
pub struct CopyChoice(Arc<Mutex<HashMap<TrackUid, (RecordingUid, CopyUid)>>>);

impl CopyChoice {
    pub fn choose(&self, track: TrackUid, recording: RecordingUid, copy: CopyUid) {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(track, (recording, copy));
    }

    /// Whether the next play of `track` is a copy someone chose.
    pub(crate) fn is_set(&self, track: TrackUid) -> bool {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(&track)
    }

    fn take(&self, track: TrackUid) -> Option<(RecordingUid, CopyUid)> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&track)
    }
}

/// Plays tracks from the server: a freshly signed stream URL per play (never stored).
#[derive(Debug, Clone)]
pub struct ServerSource {
    api: Api,
    choice: CopyChoice,
    /// Asked for a stream before the server is.
    look_ups: Option<LookUps>,
}

impl ServerSource {
    pub fn new(api: Api) -> Self {
        Self::with_choice(api, CopyChoice::default())
    }

    /// Get YouTube's streams without the server where that works (docs/design/CLIENT-LOOKUPS.md).
    #[must_use]
    pub fn looking_up(self, look_ups: LookUps) -> Self {
        Self { look_ups: Some(look_ups), ..self }
    }

    /// A source that honours `choice` (the session keeps the other handle).
    pub fn with_choice(api: Api, choice: CopyChoice) -> Self {
        Self { api, choice, look_ups: None }
    }
}

/// A signed stream address that says which network asks.
fn on_network(url: String, network: Network) -> String {
    match network {
        Network::Any => url,
        n => format!("{url}&network={}", n.as_str()),
    }
}

impl TrackSource for ServerSource {
    fn source(&self, track: TrackUid) -> BoxFuture<'static, Result<Playable, String>> {
        let (api, chosen, look_ups) = (self.api.clone(), self.choice.take(track), self.look_ups.clone());
        Box::pin(async move {
            let t = match api.track(track).await {
                Ok(t) => t,
                Err(e) => return Err(no_stream(&api, e).await),
            };
            let duration = t.duration_ms.map(DurationMs);
            let sound = sound_of(&t);
            // A chosen copy's own signed URL, from its recording's copy list (signed now). A
            // remote copy has none ("can't be streamed yet"), so a chosen one is never a
            // provider's stream: nothing to skip.
            let (url, streamed) = if let Some((recording, copy)) = chosen {
                let list = api.recording_copies(recording).await.map_err(|e| e.to_string())?;
                let c = list.copies.into_iter().find(|c| c.id == copy).ok_or("that copy is gone")?;
                (c.stream_url.ok_or("that copy can't be streamed (missing, or no `stream` scope)")?, false)
            } else {
                // Raw samples without an address: no file or stream has it.
                let only_on_disc = t.codec == Codec::Pcm && t.stream_url.is_none();
                let why = if only_on_disc { ON_A_DISC } else { "this device's key may not stream (no `stream` scope)" };
                let url = t.stream_url.ok_or(why)?;
                (url, t.streamed.is_some())
            };
            let last = match (&look_ups, t.streamed) {
                (Some(l), Some(p)) if streamed => l.last_way(&api, track, p),
                _ => None,
            };
            let served = StreamUrl {
                gate: api.gate(),
                last,
                ..api.resolve(&on_network(url, api.line().network())).map_err(|e| e.to_string())?.to_string().into()
            };
            let found = match (&look_ups, t.streamed) {
                (Some(l), Some(p)) if streamed => l.find(&api, track, p).await,
                _ => None,
            };
            let source = match found {
                Some(f) => {
                    let hears = look_ups.map(|l| l.hears(track));
                    StreamUrl { part: Some(PART), spare: Some(Box::new(served)), hears, ..f.url.into() }
                }
                None => served,
            };
            Ok(Playable { source: Source::Url(source), streamed, duration, sound })
        })
    }

    fn kept_while_away(&self) -> BoxFuture<'static, Option<HashSet<TrackUid>>> {
        let away = self.api.line().away().is_some();
        Box::pin(async move { away.then(HashSet::new) })
    }

    fn skips(&self, track: TrackUid) -> BoxFuture<'static, Vec<SkipSegment>> {
        let api = self.api.clone();
        Box::pin(async move {
            match api.track_skips(track).await {
                Ok(s) => s.into_iter().map(Into::into).collect(),
                Err(e) => {
                    warn!(error = %e, "player: no skip segments; the track plays in full");
                    Vec::new()
                }
            }
        })
    }
}

/// What is left to jump over in one play.
#[derive(Debug, Default)]
pub(super) struct Skips {
    pub segments: Vec<SkipSegment>,
    pub duration: Option<DurationMs>,
}

impl Skips {
    /// Where to jump from `at`. Each part is skipped once: going back plays it.
    pub fn take(&mut self, at: Position) -> Option<Position> {
        let target = skip_target(&self.segments, at.0)?;
        self.segments.retain(|s| s.start_ms > target);
        let last = self.duration.map_or(u64::MAX, |d| d.0.saturating_sub(BEFORE_END_MS));
        let to = target.min(last);
        (to > at.0).then_some(Position(to))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_says_its_network_when_it_is_known() {
        assert_eq!(on_network("/stream/1?s=d1".into(), Network::Any), "/stream/1?s=d1");
        assert_eq!(on_network("/stream/1?s=d1".into(), Network::Mobile), "/stream/1?s=d1&network=mobile");
    }
}
