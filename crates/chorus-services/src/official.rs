//! The artist's own stream for a song that plays from somebody's upload. The first sure row stayed for good, so a song
//! found while YouTube Music was silent kept a stranger's recording: a mashup, or a cover nobody marked as one (owner,
//! 2026-12-26).
//!
//! Listens, loves and playlists are of the song and stay with it; only the copy it plays from changes. What a person
//! chose is left alone. What was looked for is remembered in the database, so a restart goes on where it was.

use std::time::Duration;

use chorus_domain::id::RecordingId;
use chorus_domain::playlist::EntryHints;
use chorus_domain::stream::TrackKind;
use chorus_domain::stream_match::{Aliases, OfferKind, Thing, Wanted, kind_of, poster_of, says_it_is_other};
use chorus_store::{LookupAnswer, Store, Uploaded};
use tracing::{info, warn};

use crate::discover::RemoteHit;
use crate::discover::hits::sign_found;
use crate::discover::identify::{names_of, wanted_of};
use crate::error::Result;
use crate::guess::{keep_picture, wished};
use crate::playlists::{EntryLookups, Finder, Looked};
use crate::services::write;

/// A song that strangers' uploads play: which, what it is looked for by, and what an upload of it says it is instead.
struct Due {
    song: RecordingId,
    uploads: Vec<Uploaded>,
    hints: EntryHints,
    other: Option<Thing>,
}

/// One pass over the songs only strangers' uploads play: those whose upload says that it is something else first, then
/// the most played. `pause` between two keeps YouTube Music's limits.
pub async fn replace_uploads(store: &Store, with: Finder<'_>, budget: u32, pause: Duration) -> Result<EntryLookups> {
    know_posters(store).await?;
    for gone in write(store, async |tx| tx.retire_uploads(None).await).await? {
        info!(
            song = gone.recording.raw(),
            stream = gone.stream,
            "an upload beside a service's own stream plays no more"
        );
    }
    let mended = write(store, async |tx| tx.take_own_lengths(None).await).await?;
    if mended > 0 {
        info!(songs = mended, "songs are as long as their own stream, no more as an upload that is gone");
    }
    let mut due = songs_due(store).await?;
    due.truncate(usize::try_from(budget).unwrap_or(usize::MAX));
    EntryLookups::pass(due, budget, pause, |one| async move {
        let song = one.song;
        let looked = replace(store, with, one).await;
        if let Err(e) = &looked {
            warn!(song = song.raw(), error = %e, "looking for the artist's own stream failed");
        }
        // One that fails every time waits its turn like one that no service has.
        let answer = match looked.unwrap_or(Looked::Nothing) {
            Looked::NoProvider => return Ok(Looked::NoProvider),
            Looked::Found => return Ok(Looked::Found),
            Looked::Nothing => Looked::Nothing,
        };
        write(store, async |tx| tx.note_upload_lookup(song, LookupAnswer::NotFound).await).await?;
        Ok(answer)
    })
    .await
}

/// Work out who posted the uploads that were found before chorus kept it.
async fn know_posters(store: &Store) -> Result<()> {
    let unknown = store.uploads_of_nobody().await?;
    if unknown.is_empty() {
        return Ok(());
    }
    write(store, async |tx| {
        for (stream, channel, artist) in &unknown {
            let kind = kind_of(stream.provider(), TrackKind::Video, false);
            let poster = poster_of(kind, std::slice::from_ref(channel), artist, &Aliases::default());
            tx.keep_poster(stream, poster, None).await?;
        }
        Ok(())
    })
    .await?;
    info!(uploads = unknown.len(), "who posted the old uploads is known");
    Ok(())
}

async fn songs_due(store: &Store) -> Result<Vec<Due>> {
    let mut due: Vec<Due> = Vec::new();
    for upload in store.songs_on_uploads().await? {
        if let Some(one) = due.last_mut().filter(|d| d.song == upload.recording) {
            one.uploads.push(upload);
        } else if let Some(hints) = store.song_hints(upload.recording).await? {
            // An album called like the song is the single chorus made for it, and says nothing.
            let album = hints.album.clone().filter(|a| hints.title.as_ref() != Some(a));
            let hints = EntryHints { album, ..hints };
            due.push(Due { song: upload.recording, uploads: vec![upload], hints, other: None });
        }
    }
    for one in &mut due {
        one.other = wanted_of(&one.hints).and_then(|w| one.uploads.iter().find_map(|u| instead(&w, u)));
    }
    // A stable sort: the most played stay first in each half.
    due.sort_by_key(|d| d.other.is_none());
    Ok(due)
}

/// What an upload says it is instead of the song.
fn instead(wanted: &Wanted<'_>, upload: &Uploaded) -> Option<Thing> {
    let (title, channel) = upload.said.as_ref()?;
    says_it_is_other(wanted, title, std::slice::from_ref(channel), OfferKind::Upload)
}

/// Whether the album of `hit` says that the song was made again for it, with other instruments: only the length told
/// the two apart.
fn is_arranged(hints: &EntryHints, hit: &RemoteHit) -> bool {
    let (Some(wanted), Some(album)) = (wanted_of(hints), hit.album.as_deref()) else { return false };
    matches!(says_it_is_other(&wanted, album, &[], OfferKind::Song), Some(Thing::Arranged | Thing::Karaoke))
}

async fn replace(store: &Store, with: Finder<'_>, due: Due) -> Result<Looked> {
    // The length kept is the upload's own: what other players and people's lists say comes first.
    let told = store.length_told(due.song).await?;
    let hints = EntryHints { duration_ms: told.or(due.hints.duration_ms), ..due.hints.clone() };
    let names = names_of(store, &hints).await?;
    let Some(mut official) = with.discover.official_row(&hints, &names).await? else {
        return Ok(Looked::NoProvider);
    };
    if official.hit.is_none() && (due.other.is_some() || told.is_none()) {
        // Nothing but the upload says how long the song is. The same search, so nobody is asked twice.
        let hints = EntryHints { duration_ms: None, ..hints };
        if let Some(any_length) = with.discover.official_row(&hints, &names).await? {
            official.hit = any_length.hit.filter(|hit| !is_arranged(&hints, hit));
        }
    }
    if let Some(hit) = &official.hit
        && put_in_place(store, with, &due, hit).await?
    {
        return Ok(Looked::Found);
    }
    // Silence is better than another song under its name. Not while a service that may have it was silent.
    if official.whole
        && let Some(wanted) = wanted_of(&due.hints)
    {
        for upload in due.uploads.iter().filter(|u| instead(&wanted, u).is_some()) {
            if write(store, async |tx| tx.retire_upload(upload.copy).await).await? {
                info!(song = due.song.raw(), stream = upload.stream, is = ?due.other, "an upload of something else plays no more");
            }
        }
    }
    Ok(Looked::Nothing)
}

/// Let the song play from `hit` and no more from the uploads. `false`: that stream is another song here.
async fn put_in_place(store: &Store, with: Finder<'_>, due: &Due, hit: &RemoteHit) -> Result<bool> {
    let Some(signed) = sign_found(with.key, hit, wished(&due.hints), with.now) else { return Ok(false) };
    let placed = with.discover.materialise(store, with.key, &signed, with.now, Some(due.song)).await?;
    let own = placed.recording;
    let gone = write(store, async |tx| {
        // The stream may be here already, as a song of its own.
        if own != due.song && !tx.same_as_official(due.song, own).await? {
            return Ok(None);
        }
        tx.drop_upload_pictures(own).await?;
        let gone = tx.retire_uploads(Some(own)).await?;
        tx.take_own_lengths(Some(own)).await?;
        Ok(Some(gone))
    })
    .await?;
    let Some(gone) = gone else { return Ok(false) };
    keep_picture(store, with, &signed, placed.track).await?;
    let gone: Vec<String> = gone.into_iter().map(|u| u.stream).collect();
    info!(song = own.raw(), was = due.song.raw(), by = %hit.target.provider(), ?gone, "the artist's own stream plays in an upload's place");
    Ok(true)
}

#[cfg(test)]
#[path = "official_tests.rs"]
mod tests;
