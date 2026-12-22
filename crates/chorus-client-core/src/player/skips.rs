//! Jumping over what isn't music in a streamed track (SponsorBlock's parts).

use chorus_domain::id::TrackUid;
use chorus_domain::listen::PlayEventKind;
use chorus_domain::skip::SkipSegment;
use chorus_domain::time::Position;

use super::{Actor, Found, Transport};
use crate::audio::LoadId;

impl Actor {
    /// Ask what to skip in a streamed track; the answer comes back as a message.
    pub(super) fn ask_skips(&self, load: LoadId, track: TrackUid) {
        let fut = self.source.skips(track);
        let tx = self.resolved_tx.clone();
        tokio::spawn(async move {
            let segments = fut.await;
            if !segments.is_empty() {
                let _ = tx.send((load, Found::Skips(segments)));
            }
        });
    }

    pub(super) fn skips_found(&mut self, load: LoadId, segments: Vec<SkipSegment>) {
        if let Some(c) = self.current.as_mut().filter(|c| c.load == load) {
            c.skips.segments = segments;
        } else if let Some(p) = self.preload.as_mut().filter(|p| p.load == load) {
            p.skips.segments = segments;
        }
    }

    pub(super) fn may_skip(&self) -> bool {
        self.transport == Transport::Playing
            && self.current.as_ref().is_some_and(|c| c.loaded && !c.skips.segments.is_empty())
    }

    /// Jump over the part being played, if it isn't music.
    pub(super) async fn skip(&mut self) {
        let from = self.backend.position();
        let Some(to) = self.current.as_mut().and_then(|c| c.skips.take(from)) else { return };
        self.seek(from, to).await;
        self.publish();
    }

    pub(super) async fn seek(&mut self, from: Position, to: Position) {
        self.backend.seek(to);
        self.emit(PlayEventKind::Seeked { from, to }).await;
    }
}
