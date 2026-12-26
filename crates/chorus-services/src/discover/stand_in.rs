//! Another service's row of the same song, when the one it plays from refuses (YouTube's bot check,
//! a video taken down). Only a sure match plays, which a stranger's upload never is (nobody would see that it is a guess), in its place, and it keeps the place for a while:
//! a player asks for a song's bytes in parts, and all must come from one recording.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use chorus_domain::id::Isrc;
use chorus_domain::playlist::EntryHints;
use chorus_domain::stream::{ProviderId, RemoteRef, StreamRef};
use chorus_domain::stream_match::Aliases;
use chorus_providers::stream::{Kinds, RemoteHit, StreamError};

use super::Discover;
use super::identify::{Identified, judge_read, wanted_of};
use super::search::SearchStatus;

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
    /// Tells what else the song is called.
    pub isrc: Option<&'a Isrc>,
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

    /// YouTube may answer again: every stream is asked for itself.
    pub(super) fn forget_all(&self) {
        self.found.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.nobody.lock().unwrap_or_else(PoisonError::into_inner).clear();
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
    pub fn stand_in_failed(&self, stream: &StreamRef, duration_ms: Option<u64>) {
        self.forget_stand_in(stream);
        if let Some(ms) = duration_ms {
            self.inner.stand_ins.put_nobody((stream.clone(), ms));
        }
    }

    /// Look for `song` at the services other than the one that refused `stream`. `names`: what else its artist is
    /// called. They are asked once, by the song's own names; the others count for what they answer.
    pub async fn find_stand_in(&self, stream: &StreamRef, song: Song<'_>, names: &Aliases) -> Option<StreamRef> {
        let wanted = EntryHints {
            title: Some(song.title.to_owned()),
            artist: Some(song.artist.to_owned()),
            duration_ms: song.duration_ms,
            isrc: song.isrc.map(|i| i.as_str().to_owned()),
            ..EntryHints::default()
        };
        // Without its length another recording of it can't be told apart.
        let asked = (stream.clone(), wanted.duration_ms?);
        if self.inner.stand_ins.nobody_has(&asked) {
            return None;
        }
        let words = format!("{} {}", song.artist, song.title);
        // Not the one that refused: it was told to be left alone.
        let other = |p| house(p) != house(stream.provider());
        let answer = self.search_at(other, &words, Kinds::TRACKS, ROWS, DEADLINE).await.ok()?;
        let mut others: Vec<RemoteHit> = answer.hits.into_iter().filter(|h| other(h.target.provider())).collect();
        let readings = self.readings(&wanted, names).await;
        let mut found = judge_read(&wanted, &readings, names, &others);
        if !matches!(found, Identified::Sure(_))
            && let Some(song) = wanted_of(&wanted)
        {
            self.learn_length(&song, names, &mut others).await;
            found = judge_read(&wanted, &readings, names, &others);
        }
        let Identified::Sure(hit) = found else {
            // One that was late or failed may have it: the next try asks it again.
            if answer.providers.iter().all(|p| matches!(p.status, SearchStatus::Ok { .. })) {
                self.inner.stand_ins.put_nobody(asked);
            }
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
    use std::sync::atomic::{AtomicU32, Ordering};

    use chorus_domain::stream::{AlbumRef, ArtistRef, TrackKind};
    use chorus_domain::stream_evidence::Reading;
    use chorus_providers::stream::canned::Canned;
    use chorus_providers::stream::{
        BoxFuture, ProviderHealth, ProviderState, RemoteAlbum, RemoteArtist, Resolved, SearchQuery, StreamProvider,
    };

    use super::super::readings::SongNames;
    use super::*;

    const fn song(ms: u64) -> Song<'static> {
        Song { title: "Karma Police", artist: "Radiohead", duration_ms: Some(ms), isrc: None }
    }

    /// A service that failed may have the song: it is asked again, and the one that refused never is.
    #[tokio::test]
    async fn a_service_that_failed_is_asked_again() {
        #[derive(Debug, Default)]
        struct Down(AtomicU32);
        impl StreamProvider for Down {
            fn id(&self) -> ProviderId {
                ProviderId::SoundCloud
            }
            fn search<'a>(
                &'a self,
                _: &'a SearchQuery,
                _: Kinds,
            ) -> BoxFuture<'a, Result<Vec<RemoteHit>, StreamError>> {
                self.0.fetch_add(1, Ordering::Relaxed);
                Box::pin(async { Err(StreamError::Unavailable(ProviderId::SoundCloud, "down".into())) })
            }
            fn resolve<'a>(&'a self, _: &'a StreamRef) -> BoxFuture<'a, Result<Resolved, StreamError>> {
                Box::pin(async { Err(StreamError::NotFound) })
            }
            fn album<'a>(&'a self, _: &'a AlbumRef) -> BoxFuture<'a, Result<RemoteAlbum, StreamError>> {
                Box::pin(async { Err(StreamError::NotFound) })
            }
            fn artist<'a>(&'a self, _: &'a ArtistRef) -> BoxFuture<'a, Result<RemoteArtist, StreamError>> {
                Box::pin(async { Err(StreamError::NotFound) })
            }
            fn health(&self) -> BoxFuture<'_, ProviderHealth> {
                let health = ProviderHealth { provider: self.id(), state: ProviderState::Ok, extractor: None };
                Box::pin(async { health })
            }
        }
        let down = Arc::new(Down::default());
        let refused = StreamRef::parse(ProviderId::YouTube, "tIOBLlehkpA").unwrap();
        let d = Discover::new(vec![down.clone()], None);
        for times in 1..=2 {
            assert_eq!(d.find_stand_in(&refused, song(264_000), &Aliases::default()).await, None);
            assert_eq!(down.0.load(Ordering::Relaxed), times);
        }
        // Its own refusal: nobody is left to ask.
        let cloud = StreamRef::parse(ProviderId::SoundCloud, "12345").unwrap();
        assert_eq!(d.find_stand_in(&cloud, song(264_000), &Aliases::default()).await, None);
        assert_eq!(down.0.load(Ordering::Relaxed), 2);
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
        assert_eq!(
            alone.find_stand_in(&refused, song(264_000), &Aliases::default()).await,
            None,
            "YouTube Music is YouTube"
        );
        let both = Discover::new(vec![Arc::new(youtube), Arc::new(cloud)], None);
        assert_eq!(both.find_stand_in(&refused, song(400_000), &Aliases::default()).await, None, "another recording");
        assert_eq!(both.stand_in(&refused), None);
        assert_eq!(both.find_stand_in(&refused, song(264_500), &Aliases::default()).await, Some(by.clone()));
        assert_eq!(both.stand_in(&refused), Some(by));
        // It doesn't play either: the stream itself is tried again, and nobody else looked for.
        both.stand_in_failed(&refused, Some(264_500));
        assert_eq!(both.stand_in(&refused), None);
        assert_eq!(both.find_stand_in(&refused, song(264_500), &Aliases::default()).await, None);
    }

    /// The other service writes the names in another script; the library and the catalogue know both.
    #[tokio::test]
    async fn a_stand_in_is_known_by_the_songs_other_names() {
        #[derive(Debug)]
        struct Book;
        impl SongNames for Book {
            fn by_isrc<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Vec<Reading>> {
                let other = Reading {
                    title: "Morning Song of a Boy".into(),
                    artist: "Yoshihisa Hirano".into(),
                    album: None,
                    duration_ms: Some(121_000),
                };
                Box::pin(async { vec![other] })
            }
            fn by_spotify<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Option<EntryHints>> {
                Box::pin(async { None })
            }
        }
        // It answers with these rows whatever the words are.
        #[derive(Debug)]
        struct Cloud(Canned, AtomicU32);
        impl StreamProvider for Cloud {
            fn id(&self) -> ProviderId {
                ProviderId::SoundCloud
            }
            fn search<'a>(
                &'a self,
                _: &'a SearchQuery,
                _: Kinds,
            ) -> BoxFuture<'a, Result<Vec<RemoteHit>, StreamError>> {
                self.1.fetch_add(1, Ordering::Relaxed);
                Box::pin(async { Ok(self.0.rows.clone()) })
            }
            fn resolve<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, Result<Resolved, StreamError>> {
                self.0.resolve(r)
            }
            fn album<'a>(&'a self, r: &'a AlbumRef) -> BoxFuture<'a, Result<RemoteAlbum, StreamError>> {
                self.0.album(r)
            }
            fn artist<'a>(&'a self, r: &'a ArtistRef) -> BoxFuture<'a, Result<RemoteArtist, StreamError>> {
                self.0.artist(r)
            }
            fn health(&self) -> BoxFuture<'_, ProviderHealth> {
                self.0.health()
            }
        }
        let by = StreamRef::parse(ProviderId::SoundCloud, "12345").unwrap();
        let mut rows = Canned::ytmusic(&[("4IJI6soiQhI", "Morning Song of a Boy", "Yoshihisa Hirano", 121)]);
        rows.rows[0].target = RemoteRef::Track { stream: by.clone(), kind: TrackKind::Song };
        let refused = StreamRef::parse(ProviderId::YouTube, "tIOBLlehkpA").unwrap();
        let isrc = Isrc::parse("JPAB02300001").unwrap();
        let song =
            Song { title: "少年の朝の歌", artist: "平野義久", duration_ms: Some(121_000), isrc: Some(&isrc) };
        let find = async |song: Song<'_>| {
            let cloud = Arc::new(Cloud(rows.clone(), AtomicU32::new(0)));
            let d = Discover::new(vec![cloud.clone()], None);
            d.know_names(Arc::new(Book));
            let found = d.find_stand_in(&refused, song, &Aliases::default()).await;
            assert_eq!(cloud.1.load(Ordering::Relaxed), 1, "asked once");
            found
        };
        assert_eq!(find(song).await, Some(by));
        assert_eq!(find(Song { isrc: None, ..song }).await, None, "nothing tells that it is the same song");
        assert_eq!(find(Song { duration_ms: Some(200_000), ..song }).await, None, "another recording");
    }
}
