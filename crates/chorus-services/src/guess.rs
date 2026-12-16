//! A song known only by name, given its place from a provider's row (docs/REFACTOR-one-catalogue.md
//! §4): the one sure row, or the best guess with the rows it was chosen from. Either way the row is
//! materialised and its cover kept, so the next view shows the song (cover, album, length) at once.
//! Shared by playlist entries and listen texts.

use chorus_domain::id::RecordingId;
use chorus_providers::stream::RemoteHit;
use chorus_store::{KeptGuess, Store};

use crate::discover::cover::keep_cover_soon;
use crate::discover::hits::{Wished, hit_cover, keep_hits, sign_found};
use crate::error::Result;
use crate::playlists::Finder;

/// Give `hit`, found for the song `wanted`, its place: the recording it now is, its cover kept. `None`: the row is no song.
pub(crate) async fn place(
    store: &Store,
    with: Finder<'_>,
    hit: &RemoteHit,
    wanted: Wished<'_>,
) -> Result<Option<RecordingId>> {
    let Some(signed) = sign_found(with.key, hit, wanted, with.now) else { return Ok(None) };
    let placed = with.discover.materialise(store, with.key, &signed, with.now).await?;
    if let Some(cover) = hit_cover(with.key, &signed, with.now)
        && let Some(track) = store.track(placed.track).await?
    {
        keep_cover_soon(store, with.art, track.album_id, cover).await;
    }
    Ok(Some(placed.recording))
}

/// The best guess among `hits` (the likeliest first), placed, with every row kept to choose from.
/// `None` when there is no row that is a song.
pub(crate) async fn best_guess(
    store: &Store,
    with: Finder<'_>,
    hits: &[RemoteHit],
    wanted: Wished<'_>,
) -> Result<Option<KeptGuess>> {
    for hit in hits {
        if let Some(recording) = place(store, with, hit, wanted).await? {
            return Ok(Some(KeptGuess { recording, others: keep_hits(hits) }));
        }
    }
    Ok(None)
}
