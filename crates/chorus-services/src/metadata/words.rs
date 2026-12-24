//! Genres from people's words (docs/design/GENRES.md) [G-330]: what Last.fm's listeners tag music with, asked for what
//! nobody else has a genre for; and the tags of the Bandcamp pages chorus reads anyway, noted for what of ours the
//! page is. The store tells which words are genres.

use std::sync::Arc;

use chorus_domain::entity::Release;
use chorus_domain::id::Id;
use chorus_domain::retry::RetryClass;
use chorus_domain::stream::{AlbumRef, ProviderId, StreamRef};
use chorus_domain::time::UnixMs;
use chorus_metadata::model::{RecordKind, Source};
use chorus_metadata::words::{PeoplesWords, Standing};
use chorus_store::{Store, StoreError, WordsAbout};
use tracing::{info, warn};

use super::{Metadata, MetadataError};
use crate::discover::{Discover, Resolved};

const DAY_MS: i64 = 24 * 3600 * 1000;
/// What Last.fm said is kept this long and then asked anew: its terms allow no lasting copy.
const KEPT_MS: i64 = 30 * DAY_MS;
/// The other sources have this long to say something of new music first.
const OTHERS_FIRST_MS: i64 = DAY_MS;
/// One answer serves the most songs first: an album's, then the artist's, then the song's own.
const KINDS: [RecordKind; 3] = [RecordKind::ReleaseGroup, RecordKind::Artist, RecordKind::Recording];

impl Metadata {
    /// With a service of people's words, which [`Self::genres_pass`] then asks.
    #[must_use]
    pub fn with_words(mut self, words: Arc<dyn PeoplesWords>) -> Self {
        self.words = Some(words);
        self
    }

    /// Forget the answers that are too old, or all of them once the server has no key any more, `limit` at a time.
    pub(super) async fn forget_words(&self, now: UnixMs, limit: u32) -> Result<(), MetadataError> {
        let Some(service) = &self.words else { return Ok(()) };
        let before = if service.standing() == Standing::NoKey { UnixMs(i64::MAX) } else { UnixMs(now.0 - KEPT_MS) };
        loop {
            let mut tx = self.store.write().await?;
            let gone = tx.forget_words(service.source(), before, limit).await?;
            tx.commit().await?;
            if gone > 0 {
                info!(source = %service.source(), gone, "old words for genres forgotten");
            }
            if gone < limit as usize {
                return Ok(());
            }
        }
    }

    /// Ask about up to `limit` albums, artists or songs without a genre. Artists wait for the albums to be through,
    /// and songs for the artists. Without a key nothing is asked.
    pub(super) async fn ask_for_words(&self, now: UnixMs, limit: u32) -> Result<(), MetadataError> {
        let Some(service) = &self.words else { return Ok(()) };
        let source = service.source();
        for kind in KINDS {
            if service.standing() != Standing::Ready {
                return Ok(());
            }
            let due = self.store.unplaced(source, kind, now, UnixMs(now.0 - OTHERS_FIRST_MS), limit).await?;
            let mut named = 0;
            for thing in &due {
                let words = match service.words(&thing.named).await {
                    Ok(words) => words,
                    // The question itself: it counts as one it knows nothing about.
                    Err(e) if e.class == RetryClass::Permanent => Vec::new(),
                    // The key was refused: a person has to see to it, the next pass can't.
                    Err(e) if e.class == RetryClass::Auth => {
                        warn!(error = %e, "no genres from people's words");
                        return Ok(());
                    }
                    Err(e) => return Err(e.into()),
                };
                named += u32::from(keep(&self.store, source, thing.about, &words).await? > 0);
            }
            if !due.is_empty() {
                info!(%source, kind = kind.as_str(), asked = due.len(), named, "genres from people's words");
            }
            if due.len() == limit as usize {
                return Ok(());
            }
        }
        Ok(())
    }
}

async fn keep(store: &Store, source: Source, about: WordsAbout, words: &[(String, u32)]) -> Result<usize, StoreError> {
    let mut tx = store.write().await?;
    let kept = tx.put_words(source, about, words).await?;
    tx.commit().await?;
    Ok(kept)
}

/// Note what the page of a song that was just read is tagged with, when the song is here.
pub(crate) async fn song_page_says(store: &Store, stream: &StreamRef, page: &Resolved) {
    if stream.provider() != ProviderId::Bandcamp || page.tags.is_empty() {
        return;
    }
    match store.recording_of_stream(stream).await {
        Ok(Some(song)) => page_says(store, WordsAbout::Song(song), &page.tags).await,
        Ok(None) => {}
        Err(e) => warn!(error = %e, "a page's tags weren't noted"),
    }
}

/// [`song_page_says`] beside what is going on: nobody waits for it.
pub(crate) fn song_page_says_soon(store: &Store, stream: &StreamRef, page: &Resolved) {
    if stream.provider() != ProviderId::Bandcamp || page.tags.is_empty() {
        return;
    }
    let (store, stream, page) = (store.clone(), stream.clone(), page.clone());
    tokio::spawn(async move { song_page_says(&store, &stream, &page).await });
}

/// Note what an album's page is tagged with, when it was read a moment ago. `album` is the one of ours it is.
pub(crate) async fn album_page_says(store: &Store, discover: &Discover, album: Id<Release>, at: &AlbumRef) {
    if at.provider() != ProviderId::Bandcamp {
        return;
    }
    if let Some(page) = discover.seen_album(at).filter(|p| !p.tags.is_empty()) {
        page_says(store, WordsAbout::Album(album), &page.tags).await;
    }
}

/// The artist's own tags count alike. Noted once a day at most; what fails is only logged: the page is there.
async fn page_says(store: &Store, about: WordsAbout, tags: &[String]) {
    const SOURCE: Source = Source::Bandcamp;
    let noted = async {
        let since = UnixMs(crate::scrobble::now().0 - DAY_MS);
        if !store.words_kept_since(SOURCE, about, since).await? {
            let words: Vec<(String, u32)> = tags.iter().map(|t| (t.clone(), 1)).collect();
            keep(store, SOURCE, about, &words).await?;
        }
        Ok::<_, StoreError>(())
    };
    if let Err(e) = noted.await {
        warn!(error = %e, "a page's tags weren't noted");
    }
}
