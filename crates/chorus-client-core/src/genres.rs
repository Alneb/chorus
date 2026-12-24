//! Genre [G-245], composer [G-119], label [G-057] and year [G-120] browsing for clients
//! (docs/design/GENRES.md). The server
//! answers; without it, [`Client`]'s methods read the mirror: the composers from every song's credits, the
//! genres from the index the sync asks for now and then ([`Api::genre_index`]) [G-332].

use chorus_domain::id::{ArtistUid, GenreUid, RecordingUid, ReleaseGroupUid};
use chorus_wire::curation::EventDto;
use chorus_wire::genres::{ComposerDto, GenreDto, GenreEdit, GenreIndex, GenresOf, YearDto};
use chorus_wire::library::{AlbumDto, HoledAlbumDto, LossyAlbumDto, Page, SparesDto, TrackDto};
use reqwest::Method;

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

    /// Every genre with its songs and albums by id, unless it is the `version` held.
    pub async fn genre_index(&self, version: Option<&str>) -> Result<GenreIndex, Failure> {
        let held = version.map(|v| format!("?version={v}")).unwrap_or_default();
        self.get(&format!("api/genres/index{held}")).await
    }

    /// A song's genres, and whether a person set them (`edit_recording` does).
    pub async fn recording_genres(&self, song: RecordingUid) -> Result<GenresOf, Failure> {
        self.get(&format!("api/library/recordings/{song}/genres")).await
    }

    /// An album's genres, and whether a person set them (`edit_release_group` does).
    pub async fn release_group_genres(&self, album: ReleaseGroupUid) -> Result<GenresOf, Failure> {
        self.get(&format!("api/library/release-groups/{album}/genres")).await
    }

    /// The genres somebody hid (curators), to show one again.
    pub async fn hidden_genres(&self) -> Result<Vec<GenreDto>, Failure> {
        self.get("api/genres/hidden").await
    }

    /// Rename a genre, hide it or show it again (curators). The event of each change, to undo it by
    /// ([`Api::undo_event`]); two genres are made one with [`Api::merge`].
    pub async fn edit_genre(&self, genre: GenreUid, edit: &GenreEdit) -> Result<Vec<EventDto>, Failure> {
        self.send(Method::PATCH, &format!("api/genres/{genre}"), Some(edit)).await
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

    /// One page of the albums on a label, the latest first. (A mirror has every album's labels.)
    pub async fn label_albums(&self, name: &str, offset: u32, limit: u32) -> Result<Page<AlbumDto>, Failure> {
        let query = [("name", name.to_owned()), ("offset", offset.to_string()), ("limit", limit.to_string())];
        self.with_query::<(), _>(Method::GET, "api/labels/albums", &query, None).await
    }

    /// The years the library's albums are from. (Their albums: the mirror has every album's year.)
    pub async fn album_years(&self) -> Result<Vec<YearDto>, Failure> {
        self.get("api/library/years").await
    }

    /// The albums most of which is on the server as files, but not all.
    pub async fn holed_albums(&self) -> Result<Vec<HoledAlbumDto>, Failure> {
        self.get("api/library/holes").await
    }

    /// The albums that are here in lossy files alone, those one plays most first.
    pub async fn lossy_albums(&self, limit: u32) -> Result<Vec<LossyAlbumDto>, Failure> {
        self.get(&format!("api/library/lossy?limit={limit}")).await
    }

    /// The lossy files whose song is here in a lossless file too, `limit` folders of them.
    pub async fn spare_files(&self, limit: u32) -> Result<SparesDto, Failure> {
        self.get(&format!("api/library/spare?limit={limit}")).await
    }
}

impl Client {
    /// [`Api::genres`]; without the server, those it last told of.
    pub async fn genres(&self) -> Result<Vec<GenreDto>, Failure> {
        match self.api().genres().await {
            Err(e @ (Failure::Unreachable(_) | Failure::Away(_))) => flat::genres(self.reads()).await.map_err(|_| e),
            answer => answer,
        }
    }

    /// [`Api::genre_tracks`]; without the server, those it last told of.
    pub async fn genre_tracks(&self, genre: GenreUid, offset: u32, limit: u32) -> Result<Page<TrackDto>, Failure> {
        match self.api().genre_tracks(genre, offset, limit).await {
            Err(e @ (Failure::Unreachable(_) | Failure::Away(_))) => {
                flat::genre_tracks(self.reads(), genre, offset, Some(limit)).await.map_err(|_| e)
            }
            answer => answer,
        }
    }

    /// [`Api::genre_albums`]; without the server, those it last told of.
    pub async fn genre_albums(&self, genre: GenreUid, offset: u32, limit: u32) -> Result<Page<AlbumDto>, Failure> {
        match self.api().genre_albums(genre, offset, limit).await {
            Err(e @ (Failure::Unreachable(_) | Failure::Away(_))) => {
                flat::genre_albums(self.reads(), genre, offset, Some(limit)).await.map_err(|_| e)
            }
            answer => answer,
        }
    }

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
        let g = GenreDto {
            id: GenreUid::from_u128(0x7e57_0001),
            name: "dubstep".into(),
            songs: 34,
            albums: 1,
            cover_url: None,
        };
        assert_eq!(genre_line(&g), "dubstep · 34 songs · 1 album");
    }
}
