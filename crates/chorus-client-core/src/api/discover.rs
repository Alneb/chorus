//! Music the library does not have (`/api/discover`): searching the stream providers, whole albums and artists, and
//! giving what was found a place here. Online only.

use reqwest::Method;

use super::{Api, Failure};

impl Api {
    /// Search the stream providers through the server (YouTube Music, YouTube; online only).
    /// `wait_ms` is how long the server waits for slow providers (it reports the rest `late`);
    /// with `answered`, how many of them the caller has heard already, only until one more has answered.
    pub async fn discover_search(
        &self,
        query: &str,
        limit: u8,
        wait_ms: u32,
        answered: Option<u32>,
    ) -> Result<chorus_wire::discover::DiscoverSearch, Failure> {
        let mut params = vec![("q", query.to_owned()), ("limit", limit.to_string()), ("wait_ms", wait_ms.to_string())];
        params.extend(answered.map(|n| ("answered", n.to_string())));
        self.with_query::<(), _>(Method::GET, "api/discover/search", &params, None).await
    }

    /// The Discover home: shelves made from the user's own listens and marks, with why [G-314].
    pub async fn discover_home(&self) -> Result<chorus_wire::discover::DiscoverHome, Failure> {
        self.get("api/discover/home").await
    }

    /// The user's music as a map [G-486].
    pub async fn taste_map(&self) -> Result<chorus_wire::taste_map::TasteMapDto, Failure> {
        self.get("api/discover/map").await
    }

    /// Each stream provider's state and the extractor's health (online only) [G-189].
    pub async fn discover_providers(&self) -> Result<chorus_wire::discover::ProvidersStatus, Failure> {
        self.get("api/discover/providers").await
    }

    /// Who is near an artist of the library, most of them not in it [G-181].
    pub async fn related_artists(
        &self,
        id: chorus_domain::id::ArtistUid,
    ) -> Result<Vec<chorus_wire::discover::RelatedArtistDto>, Failure> {
        self.get(&format!("api/discover/artists/{id}/related")).await
    }

    /// "Not interested" in a suggested artist, or (`false`) take that back.
    pub async fn dismiss_artist(
        &self,
        mbid: chorus_domain::id::Mbid<chorus_domain::entity::Artist>,
        dismissed: bool,
    ) -> Result<(), Failure> {
        let body = chorus_wire::discover::DismissArtist { mbid, dismissed };
        self.send_empty(Method::POST, "api/discover/dismiss", Some(&body)).await
    }

    /// An album with every track, whatever part of it is here. `at` as the server names pages:
    /// `chorus:<id>`, `ytmusic:<id>`, `catalogue:<id>`, `musicbrainz:<id>`. Online only.
    pub async fn full_album(&self, at: &str) -> Result<chorus_wire::whole::FullAlbumDto, Failure> {
        self.with_query::<(), _>(Method::GET, "api/discover/album", &[("at", at.to_owned())], None).await
    }

    /// An artist with every album, the missing ones too. Online only.
    pub async fn full_artist(&self, at: &str) -> Result<chorus_wire::whole::FullArtistDto, Failure> {
        self.with_query::<(), _>(Method::GET, "api/discover/artist", &[("at", at.to_owned())], None).await
    }

    /// The songs an artist is known for, at most ten. Online only.
    pub async fn artist_songs(&self, at: &str) -> Result<chorus_wire::whole::ArtistSongsDto, Failure> {
        self.with_query::<(), _>(Method::GET, "api/discover/artist/songs", &[("at", at.to_owned())], None).await
    }

    /// The whole concerts of an artist on YouTube, each as one long song. Online only.
    pub async fn concerts(&self, name: &str) -> Result<chorus_wire::whole::ArtistSongsDto, Failure> {
        self.with_query::<(), _>(Method::GET, "api/discover/concerts", &[("name", name.to_owned())], None).await
    }

    /// A text about an artist and links, wherever their page is (`at` as in [`Self::full_artist`]). Online only.
    pub async fn found_artist_info(&self, at: &str) -> Result<chorus_wire::info::InfoDto, Failure> {
        self.with_query::<(), _>(Method::GET, "api/discover/artist/info", &[("at", at.to_owned())], None).await
    }

    /// [`Self::found_artist_info`] of an album (`at` as in [`Self::full_album`]). Online only.
    pub async fn found_album_info(&self, at: &str) -> Result<chorus_wire::info::InfoDto, Failure> {
        self.with_query::<(), _>(Method::GET, "api/discover/album/info", &[("at", at.to_owned())], None).await
    }

    /// Look for a listed song that has no stream yet (its `find` id). Changes nothing.
    pub async fn find_song(&self, id: &str) -> Result<chorus_wire::whole::SongFound, Failure> {
        let body = chorus_wire::whole::FindSong { id: id.to_owned() };
        self.send(Method::POST, "api/discover/find", Some(&body)).await
    }

    /// Save an album: love it, and give its songs with a known stream a place here.
    pub async fn save_album(&self, at: &str) -> Result<chorus_wire::whole::AlbumSaved, Failure> {
        self.save_album_as(at, false, false).await
    }

    /// [`Self::save_album`]. `own`: the server downloads each song of it, those found later too. `unloved`: its songs
    /// only get their place.
    pub async fn save_album_as(
        &self,
        at: &str,
        own: bool,
        unloved: bool,
    ) -> Result<chorus_wire::whole::AlbumSaved, Failure> {
        let body = chorus_wire::whole::SaveAlbum { at: at.to_owned(), own, format: None, unloved };
        self.send(Method::POST, "api/discover/save", Some(&body)).await
    }

    /// Give a discovery row (its `hit`) a place in the library, so it plays, is loved or is
    /// playlisted like any track [G-165]. Online only.
    pub async fn materialise(&self, hit: &str) -> Result<chorus_wire::discover::Materialised, Failure> {
        let body = chorus_wire::discover::Materialise { hit: hit.to_owned() };
        self.send(Method::POST, "api/discover/materialise", Some(&body)).await
    }

    /// Which album the disc in this computer's drive is; its songs get tracks [G-485]. Online only.
    pub async fn look_at_disc(
        &self,
        disc: &chorus_wire::discs::DiscContents,
    ) -> Result<chorus_wire::discs::DiscLooked, Failure> {
        self.send(Method::POST, "api/discs/look", Some(disc)).await
    }

    /// Tracks for songs that lie on this device as files, in the order asked. Online only.
    pub async fn own_songs(
        &self,
        songs: Vec<chorus_wire::own_songs::OwnSong>,
    ) -> Result<Vec<Option<chorus_wire::library::TrackDto>>, Failure> {
        let body = chorus_wire::own_songs::OwnSongs { songs };
        let known: chorus_wire::own_songs::OwnSongTracks =
            self.send(Method::POST, "api/own-songs", Some(&body)).await?;
        Ok(known.tracks)
    }

    /// Begin to copy that disc into the library; [`crate::disc_copy`] then sends its songs. Online only.
    pub async fn copy_disc(
        &self,
        of: &chorus_wire::discs::DiscCopyIn,
    ) -> Result<chorus_wire::discs::DiscCopyBegun, Failure> {
        self.send(Method::POST, "api/discs/copies", Some(of)).await
    }

    /// A piece of one of its songs: whole sectors from `from` on, `errors` of them silent.
    pub async fn copy_disc_song(
        &self,
        copy: i64,
        number: u32,
        from: u32,
        errors: u32,
        sound: Vec<u8>,
    ) -> Result<chorus_wire::discs::DiscSongHeard, Failure> {
        let path = format!("api/discs/copies/{copy}/songs/{number}?from={from}&errors={errors}");
        self.send_sound(&path, sound).await
    }

    /// Begin to send a file into the library; [`Self::send_upload`] sends its bytes. Online only.
    pub async fn begin_upload(
        &self,
        new: &chorus_wire::uploads::NewUpload,
    ) -> Result<chorus_wire::uploads::UploadDto, Failure> {
        self.send(Method::POST, "api/uploads", Some(new)).await
    }

    /// The next piece of it: at most [`PIECE`](chorus_wire::uploads::PIECE) bytes, `from` on.
    pub async fn send_upload(
        &self,
        id: i64,
        from: u64,
        bytes: Vec<u8>,
    ) -> Result<chorus_wire::uploads::UploadDto, Failure> {
        self.send_sound(&format!("api/uploads/{id}?from={from}"), bytes).await
    }

    /// Give it up; what is in the library already stays.
    pub async fn give_up_upload(&self, id: i64) -> Result<(), Failure> {
        self.send_empty::<()>(Method::DELETE, &format!("api/uploads/{id}"), None).await
    }
}
