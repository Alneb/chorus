//! Where the player's audio comes from: a track turned into something the backend opens, and the
//! parts of a stream that aren't music (G-256).

use std::fmt::Debug;

use chorus_domain::id::TrackUid;
use chorus_domain::skip::{SkipSegment, skip_target};
use chorus_domain::time::{DurationMs, Position};
use tracing::warn;

use super::BoxFuture;
use crate::api::Api;
use crate::audio::Source;

/// A skip to the end lands this long before it, so the track ends by itself (gaplessly, and as
/// completed) instead of seeking past its last frame.
const BEFORE_END_MS: u64 = 500;

/// What [`TrackSource::source`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playable {
    pub source: Source,
    /// It streams from a provider, so it may have parts to skip ([`TrackSource::skips`]).
    pub streamed: bool,
    pub duration: Option<DurationMs>,
}

/// Turns a track into something the backend can play (an offline file, else a signed URL).
pub trait TrackSource: Send + Sync + Debug {
    fn source(&self, track: TrackUid) -> BoxFuture<'static, Result<Playable, String>>;

    /// The parts of a streamed track to jump over (G-256). Asked while it loads: a slow answer
    /// delays a skip, never the music.
    fn skips(&self, _track: TrackUid) -> BoxFuture<'static, Vec<SkipSegment>> {
        Box::pin(async { Vec::new() })
    }
}

/// Plays tracks from the server: a freshly signed stream URL per play (never stored).
#[derive(Debug, Clone)]
pub struct ServerSource {
    api: Api,
}

impl ServerSource {
    pub fn new(api: Api) -> Self {
        Self { api }
    }
}

impl TrackSource for ServerSource {
    fn source(&self, track: TrackUid) -> BoxFuture<'static, Result<Playable, String>> {
        let api = self.api.clone();
        Box::pin(async move {
            let t = api.track(track).await.map_err(|e| e.to_string())?;
            let url = t.stream_url.ok_or("this device's key may not stream (no `stream` scope)")?;
            Ok(Playable {
                source: Source::Url(api.resolve(&url).map_err(|e| e.to_string())?.to_string()),
                streamed: t.streamed.is_some(),
                duration: t.duration_ms.map(DurationMs),
            })
        })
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
