//! Another service's row of the same song, when the one it plays from refuses (YouTube's bot check,
//! a video taken down). Only a sure match plays in its place, and it keeps the place for a while:
//! a player asks for a song's bytes in parts, and all must come from one recording.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use chorus_domain::stream::{ProviderId, RemoteRef, StreamRef};
use chorus_domain::stream_match::{SongOrigin, Wanted};
use chorus_providers::stream::{Kinds, RemoteHit, StreamError};

use super::Discover;
use super::identify::{Identified, judge};

/// Longer than any one song plays with a few pauses.
const KEEPS_FOR: Duration = Duration::from_secs(3 * 3600);
/// Nobody else had it a moment ago: a player that tries again every few seconds isn't answered by
/// another search each time.
const NOBODY_FOR: Duration = Duration::from_secs(15 * 60);
/// Somebody waits for the song.
const DEADLINE: Duration = Duration::from_secs(5);
const ROWS: u8 = 10;

/// The song somebody wants to hear.
#[derive(Debug, Clone, Copy)]
pub struct Song<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Default)]
pub(super) struct StandIns {
    found: Mutex<HashMap<StreamRef, (StreamRef, Instant)>>,
    /// The refused streams no other service had the song of, and when that was found out.
    nobody: Mutex<HashMap<(StreamRef, u64), Instant>>,
}

impl StandIns {
    fn get(&self, of: &StreamRef) -> Option<StreamRef> {
        let mut all = self.found.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|_, (_, since)| since.elapsed() < KEEPS_FOR);
        all.get(of).map(|(s, _)| s.clone())
    }

    fn put(&self, of: StreamRef, by: StreamRef) {
        self.found.lock().unwrap_or_else(PoisonError::into_inner).insert(of, (by, Instant::now()));
    }

    /// `of`, by the refused stream and the length of the song that was looked for.
    fn nobody_has(&self, of: &(StreamRef, u64)) -> bool {
        let mut all = self.nobody.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|_, since| since.elapsed() < NOBODY_FOR);
        all.contains_key(of)
    }

    fn put_nobody(&self, of: (StreamRef, u64)) {
        self.nobody.lock().unwrap_or_else(PoisonError::into_inner).insert(of, Instant::now());
    }
}

/// The two YouTubes are one service: what one refuses the other does too.
const fn house(p: ProviderId) -> ProviderId {
    match p {
        ProviderId::YtMusic => ProviderId::YouTube,
        p => p,
    }
}

/// Whether another service can help: not when the request itself was wrong.
pub const fn helps(e: &StreamError) -> bool {
    !matches!(e, StreamError::BadRequest(_) | StreamError::Unsupported(..))
}

impl Discover {
    /// What plays in `stream`'s place now.
    pub fn stand_in(&self, stream: &StreamRef) -> Option<StreamRef> {
        self.inner.stand_ins.get(stream)
    }

    /// What played in `stream`'s place doesn't any more.
    pub fn forget_stand_in(&self, stream: &StreamRef) {
        self.inner.stand_ins.found.lock().unwrap_or_else(PoisonError::into_inner).remove(stream);
    }

    /// What was found for `stream` doesn't play either. It would stand in the way of the stream itself, which
    /// is often refused for a minute only; nor is it looked for again soon.
    pub fn stand_in_failed(&self, stream: &StreamRef, song: Song<'_>) {
        self.forget_stand_in(stream);
        if let Some(ms) = song.duration_ms {
            self.inner.stand_ins.put_nobody((stream.clone(), ms));
        }
    }

    /// Look for `song` at the services other than the one that refused `stream`.
    pub async fn find_stand_in(&self, stream: &StreamRef, song: Song<'_>) -> Option<StreamRef> {
        let wanted = Wanted {
            title: song.title,
            artist: song.artist,
            album: None,
            duration_ms: song.duration_ms,
            origin: SongOrigin::Release,
        };
        // Without its length another recording of it can't be told apart.
        let asked = (stream.clone(), wanted.duration_ms?);
        if self.inner.stand_ins.nobody_has(&asked) {
            return None;
        }
        let words = format!("{} {}", song.artist, song.title);
        let answer = self.search(&words, Kinds::TRACKS, ROWS, DEADLINE).await.ok()?;
        let others: Vec<RemoteHit> =
            answer.hits.into_iter().filter(|h| house(h.target.provider()) != house(stream.provider())).collect();
        let Identified::Sure(hit) = judge(&wanted, &chorus_domain::stream_match::Aliases::default(), &others) else {
            self.inner.stand_ins.put_nobody(asked);
            return None;
        };
        let RemoteRef::Track { stream: by, .. } = hit.target else { return None };
        self.inner.stand_ins.put(stream.clone(), by.clone());
        Some(by)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chorus_domain::stream::TrackKind;
    use chorus_providers::stream::canned::Canned;

    use super::*;

    const fn song(ms: u64) -> Song<'static> {
        Song { title: "Karma Police", artist: "Radiohead", duration_ms: Some(ms) }
    }

    #[tokio::test]
    async fn another_service_plays_the_same_recording_and_keeps_its_place() {
        let youtube = Canned::ytmusic(&[("4IJI6soiQhI", "Karma Police", "Radiohead", 264)]);
        let mut cloud = youtube.clone();
        cloud.id = ProviderId::SoundCloud;
        let by = StreamRef::parse(ProviderId::SoundCloud, "12345").unwrap();
        cloud.rows[0].target = RemoteRef::Track { stream: by.clone(), kind: TrackKind::Song };
        let refused = StreamRef::parse(ProviderId::YouTube, "tIOBLlehkpA").unwrap();

        let alone = Discover::new(vec![Arc::new(youtube.clone())], None);
        assert_eq!(alone.find_stand_in(&refused, song(264_000)).await, None, "YouTube Music is YouTube");
        let both = Discover::new(vec![Arc::new(youtube), Arc::new(cloud)], None);
        assert_eq!(both.find_stand_in(&refused, song(400_000)).await, None, "another recording");
        assert_eq!(both.stand_in(&refused), None);
        assert_eq!(both.find_stand_in(&refused, song(264_500)).await, Some(by.clone()));
        assert_eq!(both.stand_in(&refused), Some(by));
        // It doesn't play either: the stream itself is tried again, and nobody else looked for.
        both.stand_in_failed(&refused, song(264_500));
        assert_eq!(both.stand_in(&refused), None);
        assert_eq!(both.find_stand_in(&refused, song(264_500)).await, None);
    }
}
