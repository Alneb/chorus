//! Genres (docs/design/GENRES.md): the list, and the songs and albums of one. What a song's
//! genres are is decided in the store from every source's claims; nothing here writes.

use chorus_domain::entity::Genre;
use chorus_domain::id::{Id, Uid};
use chorus_store::{AlbumRow, GenreRow, TrackRow};

crate::services::area!(
    /// Genre reads.
    Genres,
    genres
);

impl Genres<'_> {
    crate::services::pass! {
        /// Every genre some song has, by name, with its song and album counts.
        fn genres() -> Vec<GenreRow>;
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
