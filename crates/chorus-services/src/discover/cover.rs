//! The cover of a song that is only a stream: its provider's picture, fetched once when the song
//! gets its place in the library and kept with the fetched pictures (COVER-ART.md §Streams).

use chorus_domain::entity::Release;
use chorus_domain::id::Id;
use chorus_domain::source::Source;
use chorus_domain::stream::ProviderId;
use chorus_providers::stream::cover::CoverUrl;
use chorus_store::{NewPicture, PictureOf, Store};
use tracing::debug;

use crate::art::{self, ArtCache};

const fn source(p: ProviderId) -> Source {
    match p {
        ProviderId::YtMusic => Source::YouTubeMusic,
        ProviderId::YouTube => Source::YouTube,
        ProviderId::SoundCloud => Source::SoundCloud,
        ProviderId::Bandcamp => Source::BandcampStream,
    }
}

/// Give `release` this picture, unless it has a cover. A picture that can't be had is no failure
/// of the song: it plays without one, and the next time it is asked for tries again.
pub async fn keep_cover(store: &Store, art: &ArtCache, release: Id<Release>, cover: &CoverUrl) {
    if let Err(why) = fetch(store, art, release, cover).await {
        debug!(%why, release = release.raw(), "no cover for a stream");
    }
}

async fn fetch(store: &Store, art: &ArtCache, release: Id<Release>, cover: &CoverUrl) -> Result<(), String> {
    if art::cover(store, art, release, None).await.map_err(|e| e.to_string())?.is_some() {
        return Ok(());
    }
    let bytes = cover.fetch().await.map_err(|e| e.message)?;
    let kept = art.keep(&bytes).await.ok_or("not a picture")?;
    let picture =
        NewPicture { hash: kept.hash, mime: kept.mime, size: kept.size, page: None, credit: None, licence: None };
    crate::services::write(store, async |tx| {
        tx.put_picture(PictureOf::Release(release), source(cover.from), &picture).await
    })
    .await
    .map_err(|e| e.to_string())
}
