//! What somebody bought at Bandcamp stands in their library and streams from there (DISCOVERY.md "Bandcamp purchases").

use chorus_domain::id::{ReleaseUid, UserId};
use chorus_domain::like::Feeling;
use chorus_domain::stream::{AlbumRef, BandcampItem, BandcampItemUrl};
use chorus_domain::time::UnixMs;
use chorus_store::{LikeKey, RowSource};
use tracing::info;

use super::{AlbumAt, PlayWith, Whole};
use crate::discover::hits::sign_hit;
use crate::discover::identify::Identified;
use crate::error::{Result, ServiceError};
use crate::metadata::albums::album_key;

impl Whole<'_> {
    /// Put what is at `page` into the library of `user`, seen as that person: an album is saved, a song that belongs to
    /// one is loved. The album here; `None`: a song.
    pub async fn own(&self, page: &BandcampItemUrl, user: UserId, now: UnixMs) -> Result<Option<ReleaseUid>> {
        match page.kind() {
            BandcampItem::Album => {
                let at = AlbumAt::Provider(AlbumRef::Bandcamp(page.clone()));
                let album = self.album(&at, now).await?;
                let filed = |play: &PlayWith| matches!(play, PlayWith::Ours(row) if matches!(row.source, RowSource::File { .. }));
                if !album.tracks.is_empty() && album.tracks.iter().all(|t| filed(&t.play)) {
                    return Ok(album.ours);
                }
                // None of its songs has its place yet: looked at again later.
                self.save(&at, user, now).await?.album.map(Some).ok_or(ServiceError::NotFound("album's songs"))
            }
            BandcampItem::Track => self.own_song(page, user, now).await,
        }
    }

    async fn own_song(&self, page: &BandcampItemUrl, user: UserId, now: UnixMs) -> Result<Option<ReleaseUid>> {
        let Identified::Sure(hit) = self.discover.song_at(page.as_str()).await? else {
            return Err(ServiceError::Refused("Bandcamp's page of the song can't be read".into()));
        };
        let id = sign_hit(self.key, &hit, now).ok_or(ServiceError::NotFound("stream"))?;
        let placed = self.discover.materialise(self.store, self.key, &id, now, None).await?;
        let mut tx = self.store.write().await?;
        let (release, name) = tx.release_of_track(placed.track).await?;
        // A single is an album of its own; a song off an album doesn't make the whole of it theirs.
        let single = album_key(&name) == album_key(&hit.title);
        if single {
            tx.star_album(user, release, true).await?;
        } else {
            let song = LikeKey { recording: Some(placed.recording), text: None, recording_mbid: None };
            tx.set_like_here_only(user, &song, Some(Feeling::Love)).await?;
        }
        tx.commit().await?;
        info!("a song bought at Bandcamp is in the library");
        if single { Ok(self.store.uid_of(release).await?) } else { Ok(None) }
    }
}
