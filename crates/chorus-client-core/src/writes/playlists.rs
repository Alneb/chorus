//! What a waiting change to a playlist shows in the mirror until the server has it.

use chorus_domain::id::{PlaylistEntryUid, PlaylistUid};
use chorus_domain::playlist::{Access, EntryHints, PlaylistKind, Resolution};
use chorus_domain::time::UnixMs;
use chorus_wire::catalog::RecordingPage;
use chorus_wire::playlists::{EntryDto, PlaylistDetail, PlaylistDto, PlaylistList};
use chorus_wire::song::SongIs;

use super::{Op, credit_text};
use crate::mirror::{Doc, DocKey, MirrorError, MirrorTx};

/// The playlist half of [`super::apply`]; the other ops change nothing here.
pub(super) async fn apply(tx: &mut MirrorTx, op: &Op, at: UnixMs) -> Result<(), MirrorError> {
    match op {
        Op::AddEntries { playlist, recordings, ids } => {
            let Some(mut p) = tx.get::<PlaylistDetail>(DocKey::Playlist(*playlist)).await? else { return Ok(()) };
            let mut added = 0_u32;
            for (rec, id) in recordings.iter().zip(ids) {
                if p.entries.iter().any(|e| e.id == *id) {
                    continue;
                }
                let page = tx.get::<RecordingPage>(DocKey::Recording(*rec)).await?;
                let hints = EntryHints {
                    title: page.as_ref().map(|r| r.title.clone()),
                    artist: page.as_ref().map(credit_text),
                    duration_ms: page.as_ref().and_then(|r| r.duration_ms),
                    ..EntryHints::default()
                };
                p.entries.push(EntryDto {
                    id: *id,
                    resolution: Resolution::Resolved,
                    recording: Some(*rec),
                    track: None,
                    hints,
                    added_at: at,
                    added_by: None,
                    // As for a like: the track comes with the next sync.
                    song: SongIs::Silent { recording: *rec },
                });
                added += 1;
            }
            p.playlist.entries += added;
            count_in_list(tx, *playlist, p.playlist.entries).await?;
            if added > 0 {
                tx.put(&Doc::Playlist(p)).await?;
            }
            Ok(())
        }
        Op::RemoveEntries { playlist, entries } => {
            let Some(mut p) = tx.get::<PlaylistDetail>(DocKey::Playlist(*playlist)).await? else { return Ok(()) };
            let before = p.entries.len();
            p.entries.retain(|e| !entries.contains(&e.id));
            let gone = u32::try_from(before - p.entries.len()).unwrap_or(u32::MAX);
            p.playlist.entries = p.playlist.entries.saturating_sub(gone);
            // Also when only the list was written anew, which doesn't know of it.
            count_in_list(tx, *playlist, p.playlist.entries).await?;
            if gone > 0 {
                tx.put(&Doc::Playlist(p)).await?;
            }
            Ok(())
        }
        Op::CreatePlaylist { playlist, name } => create(tx, *playlist, name, at).await,
        Op::RenamePlaylist { playlist, name } => in_both(tx, *playlist, |p| p.name.clone_from(name)).await,
        Op::PinPlaylist { playlist, on } => in_both(tx, *playlist, |p| p.pinned = *on).await,
        Op::MoveEntries { playlist, entries, before } => {
            let Some(mut p) = tx.get::<PlaylistDetail>(DocKey::Playlist(*playlist)).await? else { return Ok(()) };
            // One that goes along itself is no place to go to: the next that stays is.
            let mut before = *before;
            if let Some(b) = before.filter(|b| entries.len() > 1 && entries.contains(b)) {
                let mut after = p.entries.iter().skip_while(|e| e.id != b);
                before = after.find(|e| !entries.contains(&e.id)).map(|e| e.id);
            }
            for id in entries {
                move_entry(&mut p.entries, *id, before);
            }
            tx.put(&Doc::Playlist(p)).await
        }
        Op::Like { .. } | Op::Star { .. } | Op::Rate { .. } | Op::Exclude { .. } => Ok(()),
    }
}

/// Change what is said of a playlist, on its page and in the list of them.
async fn in_both(tx: &mut MirrorTx, id: PlaylistUid, change: impl Fn(&mut PlaylistDto)) -> Result<(), MirrorError> {
    if let Some(mut p) = tx.get::<PlaylistDetail>(DocKey::Playlist(id)).await? {
        change(&mut p.playlist);
        tx.put(&Doc::Playlist(p)).await?;
    }
    in_list(tx, id, change).await
}

/// As the server does it: `id` goes just before `before`; with either of them gone nothing moves.
fn move_entry(entries: &mut Vec<EntryDto>, id: PlaylistEntryUid, before: Option<PlaylistEntryUid>) {
    let at = |entries: &[EntryDto], id| entries.iter().position(|e| e.id == id);
    if before == Some(id) || before.is_some_and(|b| at(entries, b).is_none()) {
        return;
    }
    let Some(from) = at(entries, id) else { return };
    let entry = entries.remove(from);
    let to = before.and_then(|b| at(entries, b)).unwrap_or(entries.len());
    entries.insert(to, entry);
}

/// A playlist of the person's own that the server doesn't have yet.
async fn create(tx: &mut MirrorTx, id: PlaylistUid, name: &str, at: UnixMs) -> Result<(), MirrorError> {
    let detail = tx.get::<PlaylistDetail>(DocKey::Playlist(id)).await?;
    let playlist = match &detail {
        Some(d) => d.playlist.clone(),
        None => PlaylistDto {
            id,
            name: name.to_owned(),
            owner: tx.user().await?,
            folder: None,
            kind: PlaylistKind::Static,
            access: Access::Owner,
            pinned: false,
            entries: 0,
            unresolved: 0,
            revision: 0,
            updated_at: at,
            created_at: Some(at),
            last_added_at: None,
            cover_url: None,
            follows: None,
        },
    };
    if detail.is_none() {
        let (members, entries) = (Vec::new(), Vec::new());
        tx.put(&Doc::Playlist(PlaylistDetail {
            playlist: playlist.clone(),
            members,
            entries,
            rules: None,
            on_listenbrainz: None,
        }))
        .await?;
    }
    // Before the first copy there is no list yet.
    let mut list = tx.get::<PlaylistList>(DocKey::Playlists).await?.unwrap_or_default();
    if list.playlists.iter().all(|p| p.id != id) {
        list.playlists.push(playlist);
        tx.put(&Doc::Playlists(list)).await?;
    }
    Ok(())
}

/// Take a playlist off the mirror.
pub(super) async fn forget(tx: &mut MirrorTx, id: PlaylistUid) -> Result<(), MirrorError> {
    tx.delete(DocKey::Playlist(id)).await?;
    let Some(mut list) = tx.get::<PlaylistList>(DocKey::Playlists).await? else { return Ok(()) };
    list.playlists.retain(|p| p.id != id);
    tx.put(&Doc::Playlists(list)).await
}

/// Keep the playlists list's entry count in step with an optimistic edit.
async fn count_in_list(tx: &mut MirrorTx, playlist: PlaylistUid, entries: u32) -> Result<(), MirrorError> {
    in_list(tx, playlist, |p| p.entries = entries).await
}

/// Change a playlist's line in the list, when it has one.
async fn in_list(
    tx: &mut MirrorTx,
    playlist: PlaylistUid,
    change: impl FnOnce(&mut PlaylistDto),
) -> Result<(), MirrorError> {
    let Some(mut list) = tx.get::<PlaylistList>(DocKey::Playlists).await? else { return Ok(()) };
    if let Some(p) = list.playlists.iter_mut().find(|p| p.id == playlist) {
        change(p);
        tx.put(&Doc::Playlists(list)).await?;
    }
    Ok(())
}
