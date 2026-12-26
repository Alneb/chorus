//! The artist's own stream for a song that plays from somebody's upload. The first sure row stayed for good, so a song
//! found while YouTube Music was silent kept a stranger's recording: a mashup, or a cover nobody marked as one (owner,
//! 2026-12-26).

use std::time::Duration;

use chorus_domain::id::RecordingId;
use chorus_domain::playlist::EntryHints;
use chorus_store::Store;
use tracing::{info, warn};

use crate::discover::cover::keep_cover_soon;
use crate::discover::hits::{hit_cover, sign_found};
use crate::discover::identify::add_library_names;
use crate::error::Result;
use crate::guess::wished;
use crate::playlists::{EntryLookups, Finder, Looked};
use crate::services::write;

/// One pass over the songs only an upload plays, the most played first. `tried`: what was asked for since the server
/// started. `pause` between two keeps YouTube Music's limits.
pub async fn replace_uploads(
    store: &Store,
    with: Finder<'_>,
    tried: &mut Vec<RecordingId>,
    budget: u32,
    pause: Duration,
) -> Result<EntryLookups> {
    let beside = write(store, async |tx| tx.retire_uploads(None).await).await?;
    if beside > 0 {
        info!(beside, "uploads beside the artist's own stream play no more");
    }
    let due = store.songs_on_uploads(tried, budget).await?;
    let songs = due.clone();
    let done = EntryLookups::pass(due, budget, pause, move |song| async move {
        match replace(store, with, song).await {
            Ok(looked) => Ok(looked),
            Err(e) => {
                warn!(song = song.raw(), error = %e, "looking for the artist's own stream failed");
                Ok(Looked::Nothing)
            }
        }
    })
    .await?;
    // What the pass didn't come to is asked for by the next.
    tried.extend(songs.into_iter().take(usize::try_from(done.tried).unwrap_or(usize::MAX)));
    Ok(done)
}

async fn replace(store: &Store, with: Finder<'_>, song: RecordingId) -> Result<Looked> {
    let Some(hints) = store.song_hints(song).await? else { return Ok(Looked::Nothing) };
    // Only its length tells it from another take.
    let EntryHints { artist: Some(artist), duration_ms: Some(_), .. } = &hints else { return Ok(Looked::Nothing) };
    let mut names = chorus_domain::stream_match::Aliases::default();
    add_library_names(store, artist, &mut names).await?;
    let Some(answer) = with.discover.official_row(&hints, &names).await? else { return Ok(Looked::NoProvider) };
    let wanted = wished(&hints);
    let Some((hit, signed)) = answer.and_then(|hit| sign_found(with.key, &hit, wanted, with.now).map(|s| (hit, s)))
    else {
        return Ok(Looked::Nothing);
    };
    let placed = with.discover.materialise(store, with.key, &signed, with.now, Some(song)).await?;
    let own = placed.recording;
    let is_it = write(store, async |tx| {
        // The stream may be here already, as a song of its own.
        if own != song && !tx.same_as_official(song, own).await? {
            return Ok(false);
        }
        tx.drop_upload_pictures(own).await?;
        tx.retire_uploads(Some(own)).await?;
        Ok(true)
    })
    .await?;
    if !is_it {
        return Ok(Looked::Nothing);
    }
    if let Some(cover) = hit_cover(with.key, &signed, with.now)
        && let Some(track) = store.track(placed.track).await?
    {
        keep_cover_soon(store, with.art, track.album_id, cover).await;
    }
    info!(song = own.raw(), title = hit.title, "the artist's own stream plays in an upload's place");
    Ok(Looked::Found)
}
