//! Public ids: where a uuid leads today (its row, the survivor of a
//! merge, or nothing), and the uuids of rows. Every area that takes ids from a client uses these.

use std::collections::HashMap;

use chorus_domain::entity::{Artist, Recording, ReleaseGroup};
use chorus_domain::id::{ArtistId, Id, Mbid, RecordingId, ReleaseId, Uid};
use chorus_store::{AlbumIds, AlbumOfMbid, ArtistOfMbid, HasUid, Named, Resolved, SongIds};
use uuid::Uuid;

use crate::error::Result;
use crate::services::{area, pass};

area!(
    /// Uuid ↔ row id.
    Ids,
    ids
);

impl Ids<'_> {
    pass! {
        /// What the library knows of MusicBrainz's ids: of songs, with the releases they are on.
        fn song_ids(songs: &[RecordingId]) -> HashMap<RecordingId, SongIds>;
        fn album_ids(albums: &[ReleaseId]) -> HashMap<ReleaseId, AlbumIds>;
        fn artist_ids(artists: &[ArtistId]) -> HashMap<ArtistId, Mbid<Artist>>;
        /// And the other way round: what the library has of them.
        fn recordings_by_mbid(ids: &[Mbid<Recording>]) -> HashMap<Mbid<Recording>, RecordingId>;
        fn genres_of_songs(songs: &[RecordingId]) -> HashMap<RecordingId, Vec<String>>;
        fn artists_by_mbid(ids: &[Mbid<Artist>]) -> HashMap<Mbid<Artist>, ArtistOfMbid>;
        fn albums_by_mbid(ids: &[Mbid<ReleaseGroup>]) -> HashMap<Mbid<ReleaseGroup>, AlbumOfMbid>;
    }

    /// Where `uid` leads: its own row, a merge survivor, or unknown.
    pub async fn resolve<T: HasUid>(&self, uid: Uid<T>) -> Result<Resolved<T>> {
        Ok(self.store.resolve_uid(uid).await?)
    }

    /// The live row `uid` leads to, following a merge silently; `None` if unknown.
    pub async fn live<T: HasUid>(&self, uid: Uid<T>) -> Result<Option<Id<T>>> {
        Ok(self.resolve(uid).await?.id())
    }

    /// The public ids of these rows (one query).
    pub async fn uids_of<T: HasUid>(&self, ids: &[Id<T>]) -> Result<HashMap<Id<T>, Uid<T>>> {
        Ok(self.store.uids_of(ids).await?)
    }

    /// What each of these ids names, whatever its kind; unknown ones are left out (one query).
    pub async fn named(&self, ids: &[Uuid]) -> Result<HashMap<Uuid, Named>> {
        Ok(self.store.named(ids).await?)
    }

    /// One row's public id.
    pub async fn uid_of<T: HasUid>(&self, id: Id<T>) -> Result<Option<Uid<T>>> {
        Ok(self.store.uid_of(id).await?)
    }
}
