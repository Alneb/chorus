//! A song known only by name, given its place from a provider's row:
//! the one sure row, or the best guess with the rows it was chosen from. Either way the row is
//! materialised and its cover kept, so the next view shows the song (cover, album, length) at once.
//! Shared by playlist entries and listen texts.

use chorus_domain::id::{RecordingId, TrackId};
use chorus_domain::playlist::EntryHints;
use chorus_domain::stream_match::Aliases;
use chorus_providers::stream::RemoteHit;
use chorus_store::{KeptGuess, Store};

use crate::discover::cover::keep_cover_soon;
use crate::discover::hits::{Wished, hit_cover, keep_hits, sign_found, sign_hit};
use crate::discover::identify::{Identified, NotFound, best_guessed};
use crate::discover::on_album::OnAlbum;
use crate::error::{Result, ServiceError};
use crate::playlists::{Finder, FoundEntry};

/// Give `hit`, found for the song `wanted`, its place: the recording it now is, its cover kept. `None`: the row is no song.
pub(crate) async fn place(
    store: &Store,
    with: Finder<'_>,
    hit: &RemoteHit,
    wanted: Wished<'_>,
) -> Result<Option<RecordingId>> {
    place_as(store, with, hit, wanted, None).await
}

/// As [`place`]; `known`: the song it was found for, when chorus knows it.
async fn place_as(
    store: &Store,
    with: Finder<'_>,
    hit: &RemoteHit,
    wanted: Wished<'_>,
    known: Option<RecordingId>,
) -> Result<Option<RecordingId>> {
    let Some(signed) = sign_found(with.key, hit, wanted, with.now) else { return Ok(None) };
    let placed = with.discover.materialise(store, with.key, &signed, with.now, known).await?;
    keep_picture(store, with, &signed, placed.track).await?;
    Ok(Some(placed.recording))
}

/// Give `hit` its place under its own names: it is the very song, looked for by nobody.
pub(crate) async fn place_as_it_is(store: &Store, with: Finder<'_>, hit: &RemoteHit) -> Result<RecordingId> {
    let signed = sign_hit(with.key, hit, with.now).ok_or(ServiceError::NotFound("stream"))?;
    let placed = with.discover.materialise(store, with.key, &signed, with.now, None).await?;
    keep_picture(store, with, &signed, placed.track).await?;
    Ok(placed.recording)
}

/// Keep the picture `signed` came with for the album of `track`, unless it has one.
pub(crate) async fn keep_picture(store: &Store, with: Finder<'_>, signed: &str, track: TrackId) -> Result<()> {
    if let Some(cover) = hit_cover(with.key, signed, with.now)
        && let Some(track) = store.track(track).await?
    {
        keep_cover_soon(store, with.art, track.album_id, cover).await;
    }
    Ok(())
}

/// Look for a stream of `recording`, a song that is known and that nothing plays for whoever asks. A sure one becomes a
/// copy of it, and plays for everybody.
pub(crate) async fn voice(store: &Store, with: Finder<'_>, recording: RecordingId) -> Result<FoundEntry> {
    let Some(hints) = store.song_hints(recording).await? else { return Ok(FoundEntry::NotFound(NotFound::NoName)) };
    let on = OnAlbum { disc: None, number: None, albums: 1 };
    let hit = match with.discover.identify_on_album(store, &hints, on).await? {
        Identified::Sure(hit) => hit,
        Identified::Unsure { hits, partly } => return Ok(FoundEntry::Unsure { hits, partly }),
        Identified::NotFound(why) => return Ok(FoundEntry::NotFound(why)),
    };
    let wanted = wished(&hints);
    Ok(match place_as(store, with, &hit, wanted, Some(recording)).await? {
        Some(placed) if placed == recording => FoundEntry::Plays { recording, kept: true },
        // The stream was here as another song.
        Some(_) => FoundEntry::Unsure { hits: vec![*hit], partly: false },
        None => FoundEntry::NotFound(NotFound::NoResult),
    })
}

/// The song `hints` name.
pub(crate) fn wished(hints: &EntryHints) -> Wished<'_> {
    Wished { title: hints.title.as_deref().unwrap_or_default(), artist: hints.artist.as_deref().unwrap_or_default() }
}

/// The best guess among `hits` (the likeliest first), placed, with every row kept to choose from. `asked`: the names
/// and lengths it was looked for by; `names`: what else its artist is called. `None` when no row may stand for it.
pub(crate) async fn best_guess(
    store: &Store,
    with: Finder<'_>,
    hits: &[RemoteHit],
    asked: &[EntryHints],
    names: &Aliases,
) -> Result<Option<KeptGuess>> {
    let (Some(first), Some(hit)) = (asked.first(), best_guessed(asked, names, hits)) else { return Ok(None) };
    let placed = place(store, with, hit, wished(first)).await?;
    Ok(placed.map(|recording| KeptGuess { recording, others: keep_hits(hits) }))
}
