//! Information about artists and albums (`…/info`, docs/design/ARTIST-INFO.md).

use chorus_domain::source::Source;
use serde::{Deserialize, Serialize};

use crate::library::AlbumDto;
use crate::whole::CreditedArtistDto;

/// What the metadata sources say about an artist or album beyond its facts. Every part may be
/// missing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct InfoDto {
    /// Its MusicBrainz id (an album's: the release group's).
    pub mbid: Option<String>,
    pub text: Option<InfoTextDto>,
    /// The home page first, then Wikipedia, then the rest by kind.
    pub links: Vec<WebLinkDto>,
    /// Its page at Discogs (`GET /api/discogs/{kind}/{id}`): `master/7`, `artist/1`. `search`: nobody says which it
    /// is, so its name can be searched for there. Missing: this server doesn't show Discogs.
    #[serde(default)]
    pub discogs: Option<String>,
    /// An artist's portrait. Of an album only a picture a person chose, without `url`: it is the album's cover.
    pub picture: Option<PictureDto>,
    /// The labels an album of the library came out on.
    #[serde(default)]
    pub labels: Vec<String>,
    /// The series an album of the library belongs to.
    #[serde(default)]
    pub series: Vec<SeriesPlaceDto>,
    /// The members of a band the library doesn't have, each with their page. Empty for the library's own
    /// (its profile has them).
    #[serde(default)]
    pub members: Vec<CreditedArtistDto>,
    /// The bands of an artist the library doesn't have.
    #[serde(default)]
    pub member_of: Vec<CreditedArtistDto>,
}

/// An album's place in a series.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SeriesPlaceDto {
    /// Its MusicBrainz id, for `GET /api/series/{id}`.
    pub id: String,
    pub name: String,
    /// The album's number in it, as the source writes it ("5", "Vol. 3").
    pub number: Option<String>,
}

/// A series and the albums of it that the library has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SeriesDto {
    pub name: String,
    /// By their numbers; those without one last, by year.
    pub albums: Vec<SeriesAlbumDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SeriesAlbumDto {
    pub number: Option<String>,
    pub album: AlbumDto,
}

/// A text to show with its source, page and licence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct InfoTextDto {
    /// Plain text; paragraphs are separated by newlines.
    pub text: String,
    pub source: Source,
    pub page: Option<String>,
    /// "en", "es"…
    pub language: Option<String>,
    pub licence: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct WebLinkDto {
    /// The relation as its source names it ("official homepage", "discogs", "wikipedia").
    pub kind: String,
    pub url: String,
}

/// A fetched picture, to show with its author and licence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PictureDto {
    /// Signed like a cover's; `None` without scope `stream`.
    pub url: Option<String>,
    pub source: Source,
    /// Where it was found.
    pub page: Option<String>,
    pub credit: Option<String>,
    pub licence: Option<String>,
}
