//! What else a wanted song is called [G-170]: the catalogue file's title, artists and album for its ISRC. A
//! playlist may name a song in one script or spelling and the services in another.

use std::sync::Arc;

use chorus_domain::playlist::EntryHints;
use chorus_domain::stream_evidence::Reading;
use chorus_domain::stream_match::{Aliases, same_artist_with, same_title, text_key};
use chorus_providers::stream::BoxFuture;

use super::Discover;

/// Who can tell other names of a song. Asked on the way to an answer somebody may wait for: a local file, no
/// service.
pub trait SongNames: Send + Sync + std::fmt::Debug {
    fn by_isrc<'a>(&'a self, isrc: &'a str) -> BoxFuture<'a, Vec<Reading>>;
}

/// Whether `r` may be of the song `hints` name. An ISRC is now and then on two songs: with neither the title nor
/// the artist in common only the length can tell, which the matcher compares.
fn fits(hints: &EntryHints, names: &Aliases, r: &Reading) -> bool {
    let title = hints.title.as_deref().is_some_and(|t| same_title(t, &r.title, &[]));
    let artist = || {
        let theirs = [r.artist.clone()];
        hints.artist.as_deref().is_some_and(|a| same_artist_with(a, &theirs, names))
    };
    title || artist() || (hints.duration_ms.is_some() && r.duration_ms.is_some())
}

/// The words to look for in place of the hints' own: the first reading that says something else.
pub(super) fn other_words(hints: &EntryHints, readings: &[Reading]) -> Option<String> {
    let key = |title: &str, artist: &str| (text_key(title), text_key(artist));
    let ours = key(hints.title.as_deref()?, hints.artist.as_deref()?);
    let other = readings.iter().find(|r| key(&r.title, &r.artist) != ours)?;
    Some(format!("{} {}", other.artist, other.title))
}

impl Discover {
    /// Ask `names` what else a song is called, from now on.
    pub fn know_names(&self, names: Arc<dyn SongNames>) {
        // Set once, when the server starts.
        let _ = self.inner.names.set(names);
    }

    pub(super) async fn readings(&self, hints: &EntryHints, names: &Aliases) -> Vec<Reading> {
        let (Some(book), Some(isrc)) = (self.inner.names.get(), hints.isrc.as_deref()) else { return Vec::new() };
        let mut all = book.by_isrc(isrc).await;
        all.retain(|r| fits(hints, names, r));
        all
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::stream::ProviderId;

    use super::super::Canned;
    use super::super::identify::Identified;
    use super::*;

    #[derive(Debug)]
    struct Book(Vec<Reading>);
    impl SongNames for Book {
        fn by_isrc<'a>(&'a self, isrc: &'a str) -> BoxFuture<'a, Vec<Reading>> {
            let all = if isrc == "JPAB02300001" { self.0.clone() } else { Vec::new() };
            Box::pin(async move { all })
        }
    }

    fn reading(title: &str, artist: &str, secs: u64) -> Reading {
        Reading { title: title.into(), artist: artist.into(), album: None, duration_ms: Some(secs * 1000) }
    }

    fn wanted(secs: Option<u64>, isrc: Option<&str>) -> EntryHints {
        EntryHints {
            title: Some("少年の朝の歌".into()),
            artist: Some("平野義久".into()),
            duration_ms: secs.map(|s| s * 1000),
            isrc: isrc.map(str::to_owned),
            ..EntryHints::default()
        }
    }

    async fn found(book: Vec<Reading>, hints: EntryHints) -> Option<ProviderId> {
        let rows = [("4IJI6soiQhI", "Morning Song of a Boy", "Yoshihisa Hirano", 121)];
        let d = Discover::new(vec![Arc::new(Canned::ytmusic(&rows))], None);
        d.know_names(Arc::new(Book(book)));
        match d.identify_as(&hints, &Aliases::default()).await.unwrap() {
            Identified::Sure(hit) => Some(hit.target.provider()),
            _ => None,
        }
    }

    #[tokio::test]
    async fn a_song_is_found_by_the_names_its_isrc_has_in_the_catalogue() {
        let isrc = Some("JPAB02300001");
        let same = || vec![reading("Morning Song of a Boy", "Yoshihisa Hirano", 120)];
        assert_eq!(found(same(), wanted(Some(120), isrc)).await, Some(ProviderId::YtMusic));
        assert_eq!(found(same(), wanted(Some(120), None)).await, None, "nothing tells what else it is called");
        assert_eq!(found(Vec::new(), wanted(Some(120), isrc)).await, None);
        assert_eq!(found(same(), wanted(Some(200), isrc)).await, None, "another length is another recording");
        assert_eq!(found(same(), wanted(None, isrc)).await, None, "nothing in common, and no length to tell by");
    }
}
