//! Genres (`/api/genres*`, docs/design/GENRES.md). A genre's songs and albums are the usual
//! `Page<TrackDto>` and `Page<AlbumDto>`.

use chorus_domain::id::GenreUid;
use serde::{Deserialize, Serialize};

/// A genre of the library's list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct GenreDto {
    pub id: GenreUid,
    /// MusicBrainz's spelling when it names the genre, else the first one a file used.
    pub name: String,
    pub songs: u32,
    /// Editions with at least one song of it.
    pub albums: u32,
}
