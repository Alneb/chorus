//! Genres (`/api/genres*`, docs/design/GENRES.md), composers and years: ways to browse a library. A genre's songs and albums are the usual
//! `Page<TrackDto>` and `Page<AlbumDto>`.

use chorus_domain::id::{ArtistUid, GenreUid, ReleaseUid, TrackUid};
use serde::{Deserialize, Serialize};

/// A genre of the library's list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct GenreDto {
    pub id: GenreUid,
    /// The name somebody gave it; else MusicBrainz's spelling when it names the genre, else the first one a file used.
    pub name: String,
    pub songs: u32,
    /// Editions with at least one song of it.
    pub albums: u32,
    /// The cover of one of them, signed: always the same one while they stay. Not in the index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_url: Option<String>,
}

/// What to correct of a genre; what is absent stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct GenreEdit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `true`: in no list, and no song shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
}

/// The genres of one song or album, to show and to correct.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct GenresOf {
    /// The strongest first.
    pub genres: Vec<String>,
    /// A person set them, on the song or the album itself.
    pub by_hand: bool,
}

/// Every genre with its songs, for a device that browses them without the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct GenreIndex {
    /// Another one when anything in `genres` is: ask with it, and only news is sent.
    pub version: String,
    /// `null`: as in the `version` asked with.
    pub genres: Option<Vec<GenreSongs>>,
}

/// A genre, and what `/api/genres/{id}/tracks` and `…/albums` list of it, in their order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct GenreSongs {
    pub genre: GenreDto,
    pub tracks: Vec<TrackUid>,
    pub albums: Vec<ReleaseUid>,
}

/// Someone who wrote songs of the library, as the files' tags say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ComposerDto {
    pub id: ArtistUid,
    pub name: String,
    pub songs: u32,
    /// Editions with at least one song of theirs.
    pub albums: u32,
    /// Their picture, signed, when one is kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture_url: Option<String>,
}

/// A year some albums of the library are from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct YearDto {
    pub year: i32,
    pub albums: u32,
}

/// The album whose cover stands for a genre, of all it has: by the genre's id, so that genres with the
/// same albums differ. The server and a device without it choose the same.
pub fn shown_album(genre: GenreUid, albums: &[ReleaseUid]) -> Option<ReleaseUid> {
    let n = u128::try_from(albums.len()).ok().filter(|n| *n > 0)?;
    albums.get(usize::try_from(genre.uuid().as_u128() % n).ok()?).copied()
}
