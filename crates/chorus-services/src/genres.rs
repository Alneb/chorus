//! Genres (docs/design/GENRES.md): the list, and the songs and albums of one. What a song's
//! genres are is decided in the store from every source's claims; a person's corrections of a genre are edits
//! (`edits.rs`) and merges (`curation.rs`) like any other.

use chorus_domain::entity::{Genre, Recording, ReleaseGroup};
use chorus_domain::id::{Id, Uid};
pub use chorus_store::GenreContents;
use chorus_store::{AlbumRow, GenreRow, StoreError, TrackRow};

crate::services::area!(
    /// Genre reads.
    Genres,
    genres
);

impl Genres<'_> {
    crate::services::pass! {
        /// Every genre some song has, by name, with its songs and albums.
        fn genre_contents() -> Vec<GenreContents>;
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

impl Genres<'_> {
    /// Every genre with its songs and albums, and a version that is another one when any of it is [G-332].
    ///
    /// # Errors
    /// A store error.
    pub async fn index(&self) -> Result<(String, Vec<GenreContents>), StoreError> {
        let all = self.store.genre_contents().await?;
        let mut hash = blake3::Hasher::new();
        for g in &all {
            hash.update(format!("{} {} {} {}\n", g.genre.uid, g.genre.name, g.genre.songs, g.genre.albums).as_bytes());
            for id in g.tracks.iter().map(ToString::to_string).chain(g.albums.iter().map(ToString::to_string)) {
                hash.update(id.as_bytes());
            }
        }
        Ok((hash.finalize().to_hex().chars().take(32).collect(), all))
    }
}
