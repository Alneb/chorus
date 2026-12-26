//! Lengths for streamed songs whose service's search told none (Bandcamp's): asked of the song's own page, a few
//! at a time (DISCOVERY.md §Lengths).

use std::time::Duration;

use chorus_domain::time::{DurationMs, UnixMs};
use chorus_store::Store;
use tracing::debug;

use super::{Discover, StreamError};
use crate::error::Result;
use crate::metadata::words::song_page_says;
use crate::services::write;

/// Once every song was asked about, the ones whose service gave no length are asked again after this long.
const AGAIN_MS: i64 = 7 * 24 * 3600 * 1000;

/// How far the songs have been asked about.
#[derive(Debug, Clone, Copy, Default)]
pub struct Asked {
    /// The last copy asked about.
    after: i64,
    /// Every song was: nothing is asked before this.
    rest_until: Option<UnixMs>,
    /// The copy the last pass broke off at. When it does so twice, it is that page and not the service.
    broke_at: Option<i64>,
}

/// Ask for the length of up to `budget` songs, `pause` apart. Returns how many learned theirs. A service that
/// doesn't answer ends the pass: the song is asked about again in the next.
pub async fn fill(
    store: &Store,
    discover: &Discover,
    asked: &mut Asked,
    budget: u32,
    pause: Duration,
    now: UnixMs,
) -> Result<u32> {
    if asked.rest_until.is_some_and(|until| now < until) {
        return Ok(0);
    }
    let todo = store.streams_without_length(asked.after, budget).await?;
    if todo.len() < budget as usize {
        (asked.after, asked.rest_until) = (0, Some(UnixMs(now.0 + AGAIN_MS)));
    } else {
        asked.rest_until = None;
    }
    let whole = asked.rest_until.is_some();
    let mut learned = 0;
    for (i, (copy, stream)) in todo.into_iter().enumerate() {
        if i > 0 {
            tokio::time::sleep(pause).await;
        }
        match discover.audio(&stream).await {
            Ok(audio) => {
                song_page_says(store, &stream, audio.resolved()).await;
                if let Some(ms) = audio.resolved().duration_ms {
                    let new = write(store, async |tx| tx.learn_stream_length(copy, DurationMs(ms)).await).await?;
                    learned += u32::from(new);
                }
            }
            Err(
                e @ (StreamError::NotFound
                | StreamError::Withheld(..)
                | StreamError::Unsupported(..)
                | StreamError::BadRequest(_)),
            ) => {
                debug!(%stream, error = %e, "no length for a stream");
            }
            Err(e) if asked.broke_at == Some(copy.raw()) => {
                debug!(%stream, error = %e, "a stream's page can't be read");
            }
            Err(e) => {
                debug!(%stream, error = %e, "lengths: the service doesn't answer now");
                *asked = Asked { after: copy.raw() - 1, rest_until: None, broke_at: Some(copy.raw()) };
                return Ok(learned);
            }
        }
        if !whole {
            asked.after = copy.raw();
        }
    }
    Ok(learned)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chorus_domain::stream::{ProviderId, RemoteRef, StreamRef, TrackKind};
    use chorus_store::testutil::{artist, store};
    use chorus_store::{NewStream, TrackPlace};

    use super::super::Canned;
    use super::*;

    #[tokio::test]
    async fn a_song_gets_its_length_from_its_page_and_a_page_that_is_gone_is_left_a_while() {
        let (store, _dir) = store().await;
        let stream =
            |song: &str| -> StreamRef { format!("bandcamp:https://burial.bandcamp.com/track/{song}").parse().unwrap() };
        let mut songs = Vec::new();
        for song in ["raver", "etched"] {
            let mut tx = store.write().await.unwrap();
            let made = tx
                .materialise_stream(&NewStream {
                    stream: stream(song),
                    title: song.into(),
                    artists: vec![artist("Burial")],
                    album: None,
                    year: None,
                    duration: None,
                    place: TrackPlace::default(),
                    explicit: false,
                })
                .await
                .unwrap();
            tx.commit().await.unwrap();
            songs.push(made.recording);
        }
        let mut page = Canned::ytmusic(&[("4IJI6soiQhI", "Raver", "Burial", 240)]);
        page.id = ProviderId::Bandcamp;
        page.rows[0].target = RemoteRef::Track { stream: stream("raver"), kind: TrackKind::Upload };
        let page = page.playing("http://127.0.0.1:1/raver.mp3".into(), "mp3", Vec::new());
        let discover = Discover::new(vec![Arc::new(page)], None);

        let mut asked = Asked::default();
        let pass = async |asked: &mut Asked, now: i64| {
            fill(&store, &discover, asked, 5, Duration::ZERO, UnixMs(now)).await.unwrap()
        };
        assert_eq!(pass(&mut asked, 0).await, 1);
        assert_eq!(store.recording_duration(songs[0]).await.unwrap(), Some(DurationMs(240_000)));
        assert_eq!(store.recording_duration(songs[1]).await.unwrap(), None, "its page says none");
        assert_eq!(asked.rest_until, Some(UnixMs(AGAIN_MS)));
        assert_eq!(pass(&mut asked, AGAIN_MS).await, 0, "asked again a week later");
        assert_eq!(asked.rest_until, Some(UnixMs(2 * AGAIN_MS)));

        // A service that can't be reached says nothing about the song.
        let mut asked = Asked::default();
        assert_eq!(fill(&store, &Discover::none(), &mut asked, 5, Duration::ZERO, UnixMs(0)).await.unwrap(), 0);
        assert_eq!((asked.rest_until, asked.broke_at.is_some()), (None, true), "tried again next time");
        assert_eq!(fill(&store, &Discover::none(), &mut asked, 5, Duration::ZERO, UnixMs(0)).await.unwrap(), 0);
        assert!(asked.rest_until.is_some(), "one page can't hold up the others");

        // Played, it tells its length at once; one that is known stays.
        for ms in [100_000, 90_000] {
            store.note_stream_length(&stream("etched"), DurationMs(ms)).await.unwrap();
            assert_eq!(store.recording_duration(songs[1]).await.unwrap(), Some(DurationMs(100_000)));
        }
    }
}
