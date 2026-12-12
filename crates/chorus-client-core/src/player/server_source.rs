//! The server as the player's [`TrackSource`]: a freshly signed stream URL per play, and the
//! one-time copy choice ("play this copy", G-213).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use chorus_domain::id::{CopyUid, RecordingUid, TrackUid};

use super::{BoxFuture, TrackSource};
use crate::api::Api;
use crate::audio::Source;

/// "Play this copy" [G-213]: the copy the next play of a track streams instead of the server's
/// pick, used once (the play after that is the usual pick again). Shared by the UI and the source.
#[derive(Debug, Clone, Default)]
pub struct CopyChoice(Arc<Mutex<HashMap<TrackUid, (RecordingUid, CopyUid)>>>);

impl CopyChoice {
    pub fn choose(&self, track: TrackUid, recording: RecordingUid, copy: CopyUid) {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(track, (recording, copy));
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
}

impl ServerSource {
    pub fn new(api: Api) -> Self {
        Self::with_choice(api, CopyChoice::default())
    }

    /// A source that honours `choice` (the session keeps the other handle).
    pub fn with_choice(api: Api, choice: CopyChoice) -> Self {
        Self { api, choice }
    }
}

impl TrackSource for ServerSource {
    fn source(&self, track: TrackUid) -> BoxFuture<'static, Result<Source, String>> {
        let (api, chosen) = (self.api.clone(), self.choice.take(track));
        Box::pin(async move {
            // A chosen copy's own signed URL, from its recording's copy list (signed now).
            let url = if let Some((recording, copy)) = chosen {
                let list = api.recording_copies(recording).await.map_err(|e| e.to_string())?;
                let c = list.copies.into_iter().find(|c| c.id == copy).ok_or("that copy is gone")?;
                c.stream_url.ok_or("that copy can't be streamed (missing, or no `stream` scope)")?
            } else {
                let t = api.track(track).await.map_err(|e| e.to_string())?;
                t.stream_url.ok_or("this device's key may not stream (no `stream` scope)")?
            };
            Ok(Source::Url(api.resolve(&url).map_err(|e| e.to_string())?.to_string()))
        })
    }
}
