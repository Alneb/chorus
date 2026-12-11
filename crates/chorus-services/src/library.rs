//! Library browsing (artists, albums, tracks: the shape Subsonic apps and the old `/api/library`
//! routes use) and delivering what they name (streams, covers). Shared by chorus-api and
//! chorus-subsonic.

use std::path::PathBuf;

use chorus_domain::entity::{Artist, Copy, Release, Track};
use chorus_domain::id::{Id, UserId};
use chorus_store::{AlbumOrder, AlbumRow, ArtistRow, Keyset, TrackRow};

use crate::art::{self, ArtCache};
use crate::error::Result;
use crate::playback::{self, Planned, PlaybackError, StreamWish};
use crate::services::{area, pass};
use crate::transcode::Transcoder;

area!(
    /// Browse reads and media delivery.
    Library,
    library
);

impl Library<'_> {
    pass! {
        fn artists_page(limit: u32, offset: u32) -> Vec<ArtistRow>;
        /// Keyset paging in id order (full copies).
        fn artists_after(after: i64, limit: u32) -> Keyset<ArtistRow>;
        fn artist(id: Id<Artist>) -> Option<ArtistRow>;
        fn albums_by_artist(id: Id<Artist>) -> Vec<AlbumRow>;
        fn albums(order: AlbumOrder, offset: u32, size: u32) -> Vec<AlbumRow>;
        fn albums_after(after: i64, limit: u32) -> Keyset<AlbumRow>;
        fn album(id: Id<Release>) -> Option<AlbumRow>;
        fn album_tracks(id: Id<Release>) -> Vec<TrackRow>;
        fn track(id: Id<Track>) -> Option<TrackRow>;
        fn tracks_page(limit: u32, offset: u32) -> Vec<TrackRow>;
        fn tracks_after(after: i64, limit: u32) -> Keyset<TrackRow>;
        /// Every artist (Subsonic's index).
        fn artists() -> Vec<ArtistRow>;
        /// These rows (by raw id), in id order; missing ones are skipped.
        fn artist_rows(ids: &[i64]) -> Vec<ArtistRow>;
        fn album_rows(ids: &[i64]) -> Vec<AlbumRow>;
        fn track_rows(ids: &[i64]) -> Vec<TrackRow>;
    }

    /// Plan the delivery of `track`: its best file for `user`, original or transcoded.
    pub async fn plan_stream(
        &self,
        transcoder: &Transcoder,
        track: Id<Track>,
        user: Option<UserId>,
        wish: StreamWish<'_>,
    ) -> Result<Planned, PlaybackError> {
        playback::plan(self.store, transcoder, track, user, wish).await
    }

    /// Plan the delivery of one chosen copy (the format selector).
    pub async fn plan_copy(
        &self,
        transcoder: &Transcoder,
        copy: Id<Copy>,
        user: Option<UserId>,
        wish: StreamWish<'_>,
    ) -> Result<Planned, PlaybackError> {
        playback::plan_copy(self.store, transcoder, copy, user, wish).await
    }

    /// `album`'s cover as a file in the art cache, if it has one: the embedded front cover, another
    /// embedded picture, then the folder image (`art`). `size`: a thumbnail's longest edge.
    pub async fn cover(&self, art: &ArtCache, album: Id<Release>, size: Option<u32>) -> Result<Option<PathBuf>> {
        Ok(art::cover(self.store, art, album, size).await?)
    }
}
