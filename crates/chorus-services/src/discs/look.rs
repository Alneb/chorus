//! A disc in a computer's own drive [G-485]: which album it is, and rows for its songs.

use chorus_domain::entity::Track;
use chorus_domain::id::Id;
use chorus_domain::path::LibPath;
use chorus_store::{DiscSong, DiscState, Store};
use chorus_wire::discs::DiscContents;
use lofty::tag::TagType;

use super::album::Album;
use super::toc::Toc;
use crate::metadata::{Metadata, MetadataError};

/// A disc whose songs have their places.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Looked {
    pub disc_id: String,
    /// MusicBrainz doesn't know it: the page to tell it there.
    pub tell_url: Option<String>,
    /// It was copied into the library already.
    pub copied: bool,
    /// By the disc's own numbers.
    pub songs: Vec<(u32, Id<Track>)>,
}

#[derive(Debug, thiserror::Error)]
pub enum LookError {
    #[error("this is no audio CD")]
    NoDisc,
    #[error(transparent)]
    Store(#[from] chorus_store::StoreError),
}

/// A name for a disc nobody knows, which nothing else here has.
pub(super) async fn new_name(store: &Store) -> Result<String, chorus_store::StoreError> {
    let day = chrono::DateTime::from_timestamp_millis(crate::scrobble::now().0).unwrap_or_default();
    let title = format!("Audio CD {}", day.format("%Y-%m-%d"));
    Ok(match store.albums_named_like(&title).await? {
        0 => title,
        n => format!("{title} ({})", n + 1),
    })
}

/// Which album a disc is, and its songs. The same disc keeps its songs; one nobody knew is asked for again.
pub(super) async fn look(
    store: &Store,
    metadata: Option<&Metadata>,
    contents: &DiscContents,
) -> Result<Looked, LookError> {
    let toc = Toc::read(contents).ok_or(LookError::NoDisc)?;
    let disc_id = toc.id();
    let here = store.disc_songs(&disc_id).await?;
    let copied = store.disc(&disc_id).await?.is_some_and(|d| d.state == DiscState::Done);
    let is_whole = here.songs.len() == toc.songs().len();
    if is_whole && here.named {
        return Ok(Looked { disc_id, tell_url: None, copied, songs: here.songs });
    }
    let asked = match metadata {
        Some(m) => m.album_of_disc(&disc_id, None).await,
        None => Ok(None),
    };
    // Only what MusicBrainz truly doesn't know is worth telling it.
    let is_unknown = matches!(asked, Ok(None) | Err(MetadataError::Off(_)));
    let tell_url = is_unknown.then(|| toc.link());
    // Without an answer the disc plays all the same, and is asked for again the next time.
    let found = asked.unwrap_or_else(|e| {
        tracing::warn!(error = %e, "MusicBrainz can't be asked which album a disc is");
        None
    });
    let album = match found {
        Some((record, disc)) => Album::of(&record, disc, None),
        None if is_whole => return Ok(Looked { disc_id, tell_url, copied, songs: here.songs }),
        None => Album::unknown(new_name(store).await?, None),
    };
    let songs = toc.songs();
    let tracks = u32::try_from(songs.len()).unwrap_or(u32::MAX);
    let nowhere = LibPath::existing("CDs/disc.flac").map_err(|e| chorus_store::StoreError::Refused(e.to_string()))?;
    let songs: Vec<DiscSong> = songs
        .into_iter()
        .map(|(track, length)| {
            let tag = album.tags(track, tracks, TagType::VorbisComments);
            DiscSong { track, length, tags: crate::scanner::facts_from_tag(Some(&tag), &nowhere) }
        })
        .collect();
    let mut tx = store.write().await?;
    tx.place_disc(&disc_id, &songs).await?;
    tx.commit().await?;
    Ok(Looked { songs: store.disc_songs(&disc_id).await?.songs, disc_id, tell_url, copied })
}
