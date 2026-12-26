//! Albums and artists in full: every track and every album, whatever part of them is here.

use chorus_domain::download::DownloadFormat;
use chorus_domain::id::ReleaseUid;
use serde::{Deserialize, Serialize};

use crate::discover::{DiscoverArtist, RemoteHitDto};
use crate::library::TrackDto;
use crate::playlists::EntryLookup;

/// How a listed song plays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PlayWithDto {
    /// It is here.
    Ours { track: Box<TrackDto> },
    /// A stream to give a place first (`/api/discover/materialise`). Good for a day.
    Hit { id: String },
    /// No stream is known: ask `/api/discover/find` when somebody wants to hear it.
    Find { id: String },
}

/// One song of an album's list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FullTrackDto {
    pub disc: Option<u32>,
    pub number: Option<u32>,
    pub title: String,
    pub artists: Vec<String>,
    pub duration_ms: Option<u64>,
    /// As a song's own `explicit`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub explicit: bool,
    pub play: PlayWithDto,
    /// Its own cover, where the list is of songs of many albums.
    #[serde(default)]
    pub cover_url: Option<String>,
    /// In a list of songs to try: the song the caller plays that speaks most for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub because: Option<BecauseSongDto>,
}

/// A song the caller plays, by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct BecauseSongDto {
    pub title: String,
    pub artist: String,
}

/// A credited artist, with their page where one is known.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreditedArtistDto {
    pub name: String,
    /// For `/api/discover/artist`.
    pub at: Option<String>,
}

/// `GET /api/discover/album`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FullAlbumDto {
    /// Where this page is: `chorus:<id>`, `ytmusic:<id>`, `catalogue:<id>`, `musicbrainz:<id>`.
    pub at: String,
    pub title: String,
    pub artists: Vec<CreditedArtistDto>,
    /// `1997`, `1997-05` or `1997-05-21`.
    pub date: Option<String>,
    /// `album`, `single`, `ep`…
    pub album_type: Option<String>,
    pub label: Option<String>,
    /// Its cover, served by chorusd.
    pub cover_url: Option<String>,
    pub tracks: Vec<FullTrackDto>,
    /// Who the list comes from: `ours`, a stream provider or a metadata source.
    pub list_from: String,
    /// `false`: there may be more songs than these.
    pub complete: bool,
    /// The same album in the library, or streamed before.
    pub ours: Option<ReleaseUid>,
    /// The caller saved it, and its songs without a known stream are looked for.
    pub saving: Option<AlbumSavingDto>,
}

/// The search for a saved album's songs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum AlbumSavingDto {
    /// Going on in the background.
    Looking,
    /// No song was sure, so nothing was saved: a person can choose them one by one.
    Nothing,
}

/// An album on an artist's page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AlbumCardDto {
    /// For `/api/discover/album`.
    pub at: String,
    pub title: String,
    pub date: Option<String>,
    pub album_type: Option<String>,
    pub tracks: Option<u32>,
    /// The album in the library.
    pub ours: Option<ReleaseUid>,
    /// How many of its songs are here as files.
    pub held: u32,
    /// Its cover, served by chorusd.
    pub cover_url: Option<String>,
}

/// `GET /api/discover/artist`: their albums, the latest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FullArtistDto {
    pub at: String,
    pub name: String,
    /// Their picture, served by chorusd: the library's, else their record's (Wikidata, fanart.tv,
    /// the catalogue file).
    #[serde(default)]
    pub picture_url: Option<String>,
    /// The library's artists near one it doesn't have, the nearest first. Empty for the library's own
    /// (`/api/discover/artists/{id}/related`), and where nobody has said.
    #[serde(default)]
    pub near: Vec<DiscoverArtist>,
    pub albums: Vec<AlbumCardDto>,
    pub list_from: String,
    pub complete: bool,
    /// Why there may be more albums: who gave no answer and why, a sentence without its end.
    #[serde(default)]
    pub why: Option<String>,
}

/// `GET /api/discover/artist/songs`: what people know an artist by, the best known first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ArtistSongsDto {
    /// At most ten. Empty: nobody can tell.
    pub songs: Vec<FullTrackDto>,
    /// As [`FullAlbumDto::list_from`].
    pub list_from: String,
}

/// `POST /api/discover/find`: the `id` of a song that plays with `find`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FindSong {
    pub id: String,
}

/// What the providers have for it. Nothing is stored or chosen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SongFound {
    /// `found`: the one offer is the song. `unsure`: a person has to choose.
    pub outcome: EntryLookup,
    /// The likeliest first; play one through `/api/discover/materialise`.
    pub offers: Vec<RemoteHitDto>,
    /// `no_provider` only: who gave no answer and why, a sentence without its end.
    #[serde(default)]
    pub why: Option<String>,
}

/// `POST /api/discover/save`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SaveAlbum {
    pub at: String,
    /// Download it whole: its songs with a stream now, and each other one once it is found. Takes the right to add
    /// files.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own: bool,
    /// What those files are made as; left out: the server's setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<DownloadFormat>,
    /// Its songs get their place here without the album being loved: to keep it on a phone, for example.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unloved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AlbumSaved {
    /// The album here, now loved; `null`: no song has its place yet, and the album is loved when one has.
    pub album: Option<ReleaseUid>,
    /// Songs that have their place here now through a stream.
    pub songs: u32,
    /// Songs without a known stream: the server looks for them now, and takes only the sure ones.
    pub left: u32,
    /// With `own`: the songs that are downloaded now because of this.
    #[serde(default)]
    pub asked: u32,
}
