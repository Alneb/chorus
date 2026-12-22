//! Genre, composer [G-119] and year [G-120] browsing for clients; genres are [G-245] (docs/design/GENRES.md). Online only: the counts and the
//! songs of a genre come from the server, whose sources keep changing them; the mirror holds no
//! genres. Composers it does hold, in every song's credits: [`Client::composers`] needs no server.

use chorus_domain::id::{ArtistUid, GenreUid};
use chorus_wire::genres::{ComposerDto, GenreDto, YearDto};
use chorus_wire::library::{AlbumDto, Page, TrackDto};

use crate::api::{Api, Failure};
use crate::client::Client;
use crate::flat;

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

    /// Everyone who wrote a song of the library, by name.
    pub async fn composers(&self) -> Result<Vec<ComposerDto>, Failure> {
        self.get("api/composers").await
    }

    /// One page of the songs a composer wrote, album by album.
    pub async fn composer_tracks(
        &self,
        composer: ArtistUid,
        offset: u32,
        limit: u32,
    ) -> Result<Page<TrackDto>, Failure> {
        self.get(&format!("api/composers/{composer}/tracks?offset={offset}&limit={limit}")).await
    }

    /// The years the library's albums are from. (Their albums: the mirror has every album's year.)
    pub async fn album_years(&self) -> Result<Vec<YearDto>, Failure> {
        self.get("api/library/years").await
    }
}

impl Client {
    /// [`Api::composers`]; without the server, those the mirror knows.
    pub async fn composers(&self) -> Result<Vec<ComposerDto>, Failure> {
        match self.api().composers().await {
            Err(e @ (Failure::Unreachable(_) | Failure::Away(_))) => flat::composers(self.reads()).await.map_err(|_| e),
            answer => answer,
        }
    }

    /// [`Api::composer_tracks`]; without the server, those the mirror knows.
    pub async fn composer_tracks(
        &self,
        composer: ArtistUid,
        offset: u32,
        limit: u32,
    ) -> Result<Page<TrackDto>, Failure> {
        match self.api().composer_tracks(composer, offset, limit).await {
            Err(e @ (Failure::Unreachable(_) | Failure::Away(_))) => {
                flat::composer_tracks(self.reads(), composer, offset, Some(limit)).await.map_err(|_| e)
            }
            answer => answer,
        }
    }
}

/// A genre as a list line: "dubstep · 34 songs · 5 albums".
pub fn genre_line(g: &GenreDto) -> String {
    group_line(&g.name, g.songs, g.albums)
}

/// [`genre_line`] for a composer.
pub fn composer_line(c: &ComposerDto) -> String {
    group_line(&c.name, c.songs, c.albums)
}

fn group_line(name: &str, songs: u32, albums: u32) -> String {
    let counted = |n: u32, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    format!("{name} · {} · {}", counted(songs, "song"), counted(albums, "album"))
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
