//! Stream links of playlist entries [G-317]: an entry the library can't match, whose location in
//! the playlist file is a stream's URL (YouTube, SoundCloud, Bandcamp), plays that stream.
//! [`play_links`] gives the stream its place in the library (DISCOVERY.md §6), named as the
//! playlist names the song. No network: the stream is resolved when it plays. Runs on every import, so a
//! playlist imported before gets its links too.

use std::collections::HashMap;

use chorus_domain::id::PlaylistId;
use chorus_domain::playlist::{EntryHints, EntryMatch};
use chorus_domain::split::split_credit;
use chorus_domain::stream::StreamRef;
use chorus_domain::time::DurationMs;
use chorus_store::{NewStream, Store, StoreError, TagArtist, TrackPlace};

use super::Doc;
use super::sync::SyncError;

/// Links by the [`EntryHints::identity`] of the song they are for.
pub(super) type Links = HashMap<String, StreamRef>;

/// The links a file gives its entries.
pub(super) fn links_of(doc: &Doc) -> Links {
    let stream = |h: &EntryHints| h.location.as_deref().and_then(StreamRef::from_url);
    doc.entries
        .iter()
        .filter_map(|e| Some((e.hints.identity()?, e.remote.clone().or_else(|| stream(&e.hints))?)))
        .collect()
}

/// The stream as a song, named by the playlist; `None` without a title and an artist.
fn song(h: &EntryHints, stream: StreamRef) -> Option<NewStream> {
    let title = h.title.as_deref().map(str::trim).filter(|t| !t.is_empty())?;
    let artist = h.artist.as_deref().map(str::trim).filter(|a| !a.is_empty())?;
    let artists = split_credit(artist, |_| false)
        .parts
        .into_iter()
        .filter(|p| !p.name.is_empty())
        .map(|p| TagArtist { name: p.name, join: p.join, mbid: None })
        .collect();
    Some(NewStream {
        stream,
        title: title.to_owned(),
        artists,
        album: h.album.clone().filter(|a| !a.trim().is_empty()),
        year: None,
        duration: h.duration_ms.map(DurationMs),
        place: TrackPlace::default(),
        explicit: false,
    })
}

/// Match the playlist's unmatched entries to their links' streams. Returns how many now play.
/// Ambiguous entries are left for a person. A song only another library has a file of plays its link too.
pub(super) async fn play_links(store: &Store, playlist: PlaylistId, links: &Links) -> Result<u32, SyncError> {
    let place = store.playlist_place(playlist).await?.ok_or(StoreError::NotFound("playlist"))?;
    let mut found = Vec::new();
    for e in store.playlist_entries(place.owner, playlist).await? {
        let silent = match e.matched {
            EntryMatch::Unresolved => None,
            EntryMatch::Resolved(song) if store.is_silent_here(song).await? => Some(song),
            _ => continue,
        };
        let own = e.hints.location.as_deref().and_then(StreamRef::from_url);
        let stream = own.or_else(|| links.get(&e.hints.identity()?).cloned());
        if let Some(s) = stream.and_then(|s| song(&e.hints, s)) {
            found.push((e.id, s, silent));
        }
    }
    if found.is_empty() {
        return Ok(0);
    }
    // One transaction: the library is settled once, with every stream already kept by its entry.
    let mut tx = store.write().await?;
    let mut playing = 0;
    for (entry, s, silent) in found {
        let placed = match silent {
            Some(song) => tx.stream_known(&s, song).await?,
            None => tx.materialise_stream(&s).await?,
        };
        playing += u32::from(tx.set_entry_match(entry, EntryMatch::Resolved(placed.recording)).await?);
    }
    tx.commit().await?;
    tracing::info!(playlist = playlist.raw(), playing, "playlist entries play their links");
    Ok(playing)
}
