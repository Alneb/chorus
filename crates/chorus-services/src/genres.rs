//! Genres (docs/design/GENRES.md): the list, and the songs and albums of one. What a song's
//! genres are is decided in the store from every source's claims; a person's corrections of a genre are edits
//! (`edits.rs`) and merges (`curation.rs`) like any other.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use chorus_domain::entity::{Genre, Recording, ReleaseGroup};
use chorus_domain::id::{Id, Uid};
pub use chorus_store::GenreContents;
use chorus_store::{AlbumRow, GenreRow, GenreStamp, StoreError, TrackRow};

use crate::services::Services;

crate::services::area!(
    /// Genre reads.
    Genres,
    genres
);

impl Genres<'_> {
    crate::services::pass! {
        /// The same with only how many there are.
        fn genres() -> Vec<GenreRow>;
        /// The genres somebody hid, that some song has.
        fn hidden_genres() -> Vec<GenreRow>;
        /// The genres of a song, and whether a person set them.
        fn genres_of_song(song: Id<Recording>) -> (Vec<String>, bool);
        /// The genres of an album, and whether a person set them.
        fn genres_of_album(album: Id<ReleaseGroup>) -> (Vec<String>, bool);
        /// The public id and name of every shown genre.
        fn genre_ids() -> Vec<(Uid<Genre>, String)>;
        /// The genre a person means by `name`, in any spelling.
        fn genre_named(name: &str) -> Option<Id<Genre>>;
        /// One page of a genre's songs, album by album.
        fn genre_tracks(genre: Id<Genre>, limit: u32, offset: u32) -> Vec<TrackRow>;
        /// One page of the albums with a song of it, by title.
        fn genre_albums(genre: Id<Genre>, limit: u32, offset: u32) -> Vec<AlbumRow>;
    }
}

/// Every genre with its songs and albums, and a version that is another one when any of it is [G-332].
#[derive(Debug)]
pub struct GenreList {
    pub version: String,
    pub genres: Vec<GenreContents>,
}

/// The [`GenreList`] of each library, for as long as nothing it rests on changed: gathering it takes seconds of a large
/// library on a busy server (2026-12-26).
#[derive(Debug, Default)]
pub struct GenreMemory(Mutex<HashMap<u32, (GenreStamp, Arc<GenreList>)>>);

impl Genres<'_> {
    /// Every genre some song here has, by name, with its songs and albums.
    ///
    /// # Errors
    /// A store error.
    pub async fn list(&self, memory: &GenreMemory) -> Result<Arc<GenreList>, StoreError> {
        // The stamp first: what changes while the list is gathered makes it an old one, never the other way round.
        let stamp = self.store.genre_stamp().await?;
        let library = Services::new(self.store).library_here();
        let kept = || memory.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, list)) = kept().get(&library).filter(|(at, _)| *at == stamp) {
            return Ok(list.clone());
        }
        let genres = self.store.genre_contents().await?;
        let list = Arc::new(GenreList { version: version_of(&genres), genres });
        kept().insert(library, (stamp, list.clone()));
        Ok(list)
    }
}

fn version_of(all: &[GenreContents]) -> String {
    let mut hash = blake3::Hasher::new();
    for g in all {
        hash.update(format!("{} {} {} {}\n", g.genre.uid, g.genre.name, g.genre.songs, g.genre.albums).as_bytes());
        for id in g.tracks.iter().map(ToString::to_string).chain(g.albums.iter().map(ToString::to_string)) {
            hash.update(id.as_bytes());
        }
    }
    hash.finalize().to_hex().chars().take(32).collect()
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_store::testutil;

    use super::*;

    #[tokio::test]
    async fn the_list_is_kept_until_the_library_changes() {
        let (store, _dir) = testutil::store().await;
        let (svc, memory) = (Services::new(&store), GenreMemory::default());
        let mut song = testutil::file("Sync/Burial/Untrue/1.opus", "Archangel", 1, Codec::Opus);
        song.tags.genres = vec!["Dubstep".to_owned()];
        testutil::add_file(&store, &song).await;
        let first = svc.genres().list(&memory).await.unwrap();
        assert_eq!(first.genres.len(), 1);
        assert!(Arc::ptr_eq(&first, &svc.genres().list(&memory).await.unwrap()), "nothing changed");
        let mut other = testutil::file("Sync/Burial/Untrue/2.opus", "Near Dark", 2, Codec::Opus);
        other.tags.genres = vec!["Ambient".to_owned()];
        testutil::add_file(&store, &other).await;
        let now = svc.genres().list(&memory).await.unwrap();
        assert_eq!(now.genres.len(), 2);
        assert_ne!(now.version, first.version);
    }
}
