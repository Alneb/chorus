//! Genre browsing for clients [G-245] (docs/design/GENRES.md). Online only: the counts and the
//! songs of a genre come from the server, whose sources keep changing them; the mirror holds no
//! genres.

use chorus_domain::id::GenreUid;
use chorus_wire::genres::GenreDto;
use chorus_wire::library::{AlbumDto, Page, TrackDto};

use crate::api::{Api, Failure};

/// Songs asked for per genre (the server's page limit).
pub const PAGE: u32 = 500;

impl Api {
    /// Every genre of the library, by name.
    pub async fn genres(&self) -> Result<Vec<GenreDto>, Failure> {
        self.get("api/genres").await
    }

    /// One page of a genre's songs, album by album.
    pub async fn genre_tracks(&self, genre: GenreUid, offset: u32, limit: u32) -> Result<Page<TrackDto>, Failure> {
        self.get(&format!("api/genres/{genre}/tracks?offset={offset}&limit={limit}")).await
    }

    /// One page of the albums with a song of a genre, by title.
    pub async fn genre_albums(&self, genre: GenreUid, offset: u32, limit: u32) -> Result<Page<AlbumDto>, Failure> {
        self.get(&format!("api/genres/{genre}/albums?offset={offset}&limit={limit}")).await
    }
}

/// A genre as a list line: "dubstep · 34 songs · 5 albums".
pub fn genre_line(g: &GenreDto) -> String {
    let counted = |n: u32, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    format!("{} · {} · {}", g.name, counted(g.songs, "song"), counted(g.albums, "album"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_genre_line_counts_in_words() {
        let g = GenreDto { id: GenreUid::from_u128(0x7e57_0001), name: "dubstep".into(), songs: 34, albums: 1 };
        assert_eq!(genre_line(&g), "dubstep · 34 songs · 1 album");
    }
}
