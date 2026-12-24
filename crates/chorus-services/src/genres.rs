//! Genres (docs/design/GENRES.md): the list, and the songs and albums of one. What a song's
//! genres are is decided in the store from every source's claims; a person's corrections of a genre are edits
//! (`edits.rs`) and merges (`curation.rs`) like any other.

use std::collections::HashMap;

use chorus_domain::entity::{Genre, Recording, ReleaseGroup};
use chorus_domain::id::{Id, ReleaseUid, TrackUid, Uid};
use chorus_store::{AlbumRow, GenreRow, StoreError, TrackRow};

crate::services::area!(
    /// Genre reads.
    Genres,
    genres
);

impl Genres<'_> {
    crate::services::pass! {
        /// Every genre some song has, by name, with its song and album counts.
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
        /// Every genre's albums.
        fn albums_by_genre() -> Vec<(Id<Genre>, ReleaseUid)>;
    }
}

/// A genre with what [`Genres::genre_tracks`] and [`Genres::genre_albums`] list of it, whole.
#[derive(Debug, Clone)]
pub struct GenreContents {
    pub genre: GenreRow,
    pub tracks: Vec<TrackUid>,
    pub albums: Vec<ReleaseUid>,
}

impl Genres<'_> {
    /// Every genre with its songs and albums, and a version that is another one when any of it is [G-332].
    ///
    /// # Errors
    /// A store error.
    pub async fn index(&self) -> Result<(String, Vec<GenreContents>), StoreError> {
        let mut all: Vec<GenreContents> = Vec::new();
        let mut at = HashMap::new();
        for genre in self.store.genres().await? {
            at.insert(genre.id, all.len());
            all.push(GenreContents { genre, tracks: Vec::new(), albums: Vec::new() });
        }
        // One read a moment later may know a genre the list doesn't: the next version has it.
        for (genre, track) in self.store.songs_by_genre().await? {
            if let Some(g) = at.get(&genre).and_then(|i| all.get_mut(*i)) {
                g.tracks.push(track);
            }
        }
        for (genre, album) in self.store.albums_by_genre().await? {
            if let Some(g) = at.get(&genre).and_then(|i| all.get_mut(*i)) {
                g.albums.push(album);
            }
        }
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
