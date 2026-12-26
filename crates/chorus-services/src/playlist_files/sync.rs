//! Two-way sync between the playlists in the DB and their files under `Playlists/<owner>/`.
//!
//! For each playlist, [`sync_playlist`]:
//!
//! 1. **Reads back** every file it wrote before. A file whose bytes no longer hash to what was
//!    recorded was edited outside chorus: its entries are matched ([`match_entry`]) and applied.
//!    If chorus also changed the playlist since that write (the revisions differ), the file can't
//!    tell "added in chorus" from "removed in the file", so only the file's **additions** are
//!    taken; nothing is removed or reordered (no entry is ever lost to a conflict).
//!    A playlist chorus fills by itself takes no edits: its file is written again.
//! 2. **Writes** the current entries as `.m3u8` and `.xspf`: to a temporary file beside the
//!    target, then a rename, so a reader never sees half a playlist. A file whose bytes are
//!    already right is left alone (its mtime too, so device sync doesn't recopy it).
//! 3. **Removes** a file it wrote at a path the playlist no longer has (renamed, moved to another
//!    folder), unless it was edited since (then it was read in step 1 and is left for the user).
//!
//! Paths are FAT-safe ([`SafeName`]): the tree is synced to phones. Names no file system takes are cut
//! short, and a playlist whose files fail anyway keeps no other from its own.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use chorus_domain::id::{Id, PlaylistEntryId, PlaylistId};
use chorus_domain::listen::ListenText;
use chorus_domain::name::SafeName;
use chorus_domain::path::{LibPath, PathError, Tree};
use chorus_domain::playlist::{EntryHints, EntryMatch, FileLocation};
use chorus_domain::stream::StreamRef;
use chorus_domain::time::DurationMs;
use chorus_store::{Desired, NewEntry, PlaylistFileRow, Store, StoreError};

use super::location::{FileAt, location_of, stored_hints, written_location};
use super::places::Places;
use super::{Doc, DocEntry, Format};
use crate::library_writes::{self, LibraryWrite, permit};
use crate::scrobble::ScrobbleError;
use crate::scrobble::resolve::FindCache;

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Scrobble(#[from] ScrobbleError),
    #[error(transparent)]
    Path(#[from] PathError),
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    /// Read-only library mode: the playlist files are not written (design/SETTINGS.md).
    #[error("the library is read-only (setting library_read_only): playlist files are not written")]
    ReadOnlyLibrary,
    #[error("playlist files are off (setting playlist_files)")]
    Off,
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> SyncError + '_ {
    move |source| SyncError::Io { path: path.to_owned(), source }
}

/// What one sync did, for the log.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub written: u32,
    pub unchanged: u32,
    pub removed: u32,
    /// Files edited outside chorus whose changes were taken.
    pub edits_read: u32,
    /// Of those, edits made while chorus had also changed the playlist (additions only).
    pub conflicts: u32,
    pub entries_added: u32,
    pub entries_removed: u32,
}

impl SyncReport {
    fn add(&mut self, o: Self) {
        self.written += o.written;
        self.unchanged += o.unchanged;
        self.removed += o.removed;
        self.edits_read += o.edits_read;
        self.conflicts += o.conflicts;
        self.entries_added += o.entries_added;
        self.entries_removed += o.entries_removed;
    }
}

/// One whole-library sync at a time in this process: the mirror task's timer and an admin's
/// "sync now" (`POST /api/admin/playlist-files/sync`) would otherwise race on the same files.
pub(super) static SYNCING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Sync every playlist (after a scan, and at startup). A call made while another runs waits for
/// it, then syncs again (the edits made meanwhile are seen).
pub async fn sync_all(store: &Store, places: &Places, w: &LibraryWrite) -> Result<SyncReport, SyncError> {
    let _one_at_a_time = SYNCING.lock().await;
    sync_all_held(store, places, w).await
}

/// [`sync_all`] for a caller already holding [`SYNCING`].
pub(super) async fn sync_all_held(store: &Store, places: &Places, w: &LibraryWrite) -> Result<SyncReport, SyncError> {
    let report = sync_each(store, places, &store.all_playlist_ids().await?, w).await?;
    tracing::info!(?report, "playlist files synced");
    Ok(report)
}

/// A playlist whose files can't be read or written doesn't keep the others from theirs: the first such
/// error is the answer once every playlist had its turn.
async fn sync_each(
    store: &Store,
    places: &Places,
    playlists: &[PlaylistId],
    w: &LibraryWrite,
) -> Result<SyncReport, SyncError> {
    let (mut report, mut cache, mut failed) = (SyncReport::default(), FindCache::default(), None);
    for p in playlists {
        // Each is whole; the next start goes through all of them.
        if crate::background::server_stops() {
            tracing::info!("the server stops: the other playlists' files wait for the next start");
            break;
        }
        match sync_playlist(store, places, *p, &mut cache, w).await {
            Ok(r) => report.add(r),
            Err(e @ (SyncError::Io { .. } | SyncError::Path(_))) => {
                tracing::warn!(playlist = p.raw(), error = %e, "a playlist's files couldn't be synced; the others go on");
                failed.get_or_insert(e);
            }
            // Deleted while its files were being written: nothing is left to sync.
            Err(_) if store.playlist_place(*p).await?.is_none() => {
                tracing::debug!(playlist = p.raw(), "a playlist was deleted while its files were synced");
            }
            Err(e) => return Err(e),
        }
    }
    failed.map_or(Ok(report), Err)
}

/// Sync `playlists` only: the ones that changed.
pub async fn sync_some(
    store: &Store,
    places: &Places,
    playlists: &[PlaylistId],
    w: &LibraryWrite,
) -> Result<SyncReport, SyncError> {
    let _one_at_a_time = SYNCING.lock().await;
    let report = sync_each(store, places, playlists, w).await?;
    tracing::debug!(?report, playlists = playlists.len(), "changed playlists written to their files");
    Ok(report)
}

/// The playlists with a file somebody edited or took away: what a pass has left to do while nothing
/// changed here.
pub async fn edited_outside(store: &Store, places: &Places) -> Result<Vec<PlaylistId>, SyncError> {
    let mut edited = Vec::new();
    for row in store.mirror_files().await? {
        let Some(abs) = places.file(&row.location) else { continue };
        let as_written = read_if_exists(&abs).await?.is_some_and(|b| *blake3::hash(&b).as_bytes() == row.hash);
        if !as_written && edited.last() != Some(&row.playlist) {
            edited.push(row.playlist);
        }
    }
    Ok(edited)
}

/// [`sync_all`] with the directories and playlist folder configured now; nothing (logged) when
/// there is no library directory yet.
///
/// # Errors
/// [`SyncError::ReadOnlyLibrary`] in read-only library mode, [`SyncError::Off`] with the files turned off;
/// a store or file error.
pub async fn sync_configured(store: &Store) -> Result<SyncReport, SyncError> {
    let w = permit(store).await?.ok_or(SyncError::ReadOnlyLibrary)?;
    if !store.server_settings().await?.playlist_files {
        return Err(SyncError::Off);
    }
    let Some(places) = Places::configured(store).await? else {
        tracing::warn!("no library directory: playlist files not synced");
        return Ok(SyncReport::default());
    };
    sync_all(store, &places, &w).await
}

/// The longest a name may be, in bytes: what Linux file systems take (255), less what [`write_atomic`]
/// and the format put around it.
const LONGEST_NAME: usize = 255 - ".".len() - ".chorus-tmp".len() - ".m3u8".len();

/// The library path a playlist's file of this format goes to. `tag` tells two playlists of one name
/// apart. Names too long for a file system, or for the whole path, are cut short; the tag never is.
pub fn file_path(
    owner: &str,
    folders: &[String],
    name: &str,
    tag: Option<&str>,
    format: Format,
) -> Result<LibPath, PathError> {
    let tag = tag.map(|t| format!(" ({t})")).unwrap_or_default();
    let mut longest = LONGEST_NAME;
    loop {
        let short = |raw: &str, room: usize| SafeName::component(raw).truncate_utf8(room);
        let mut parts = vec![short(owner, longest)];
        parts.extend(folders.iter().map(|f| short(f, longest)));
        let stem = short(name, longest.saturating_sub(tag.len()));
        parts.push(SafeName::component(&format!("{}{tag}.{}", stem.as_str(), format.as_str())));
        match LibPath::build(Tree::Playlists, &parts) {
            Err(PathError::TooLong { .. }) if longest > 32 => longest /= 2,
            built => return built,
        }
    }
}

/// Sync one playlist (see the module docs for the three steps).
pub async fn sync_playlist(
    store: &Store,
    places: &Places,
    playlist: PlaylistId,
    cache: &mut FindCache,
    w: &LibraryWrite,
) -> Result<SyncReport, SyncError> {
    let mut report = SyncReport::default();
    let Some(place) = store.playlist_place(playlist).await? else { return Ok(report) };
    let mut mirrored = mirror_paths(store, playlist, &place).await?;
    mirrored.retain(|(_, p)| places.writes(mirror_location(p).path()));

    // 1. Read back outside edits.
    let recorded = store.playlist_files(playlist).await?;
    let edited_away = read_back(store, places, playlist, &recorded, cache, &mut report).await?;

    // 2. Write the current entries.
    let place = store.playlist_place(playlist).await?.ok_or(StoreError::NotFound("playlist"))?;
    let entries = store.playlist_entries(place.owner, playlist).await?;
    let recs: Vec<_> = entries.iter().filter_map(|e| e.matched.recording()).collect();
    let facts = store.entry_facts(&recs).await?;
    let wanted: HashSet<FileLocation> = mirrored.iter().map(|(_, p)| mirror_location(p)).collect();
    for (format, path) in &mirrored {
        let at = mirror_location(path);
        let abs = places.playlist_file(at.path());
        let doc = Doc {
            title: Some(place.name.clone()),
            identifier: place.source_uri.clone(),
            made_at: None,
            entries: entries
                .iter()
                .map(|e| doc_entry(e, e.matched.recording().and_then(|r| facts.get(&r)), *format, places, &abs))
                .collect(),
        };
        let text = super::write(*format, &doc);
        let hash = *blake3::hash(text.as_bytes()).as_bytes();
        if read_if_exists(&abs).await?.is_some_and(|b| *blake3::hash(&b).as_bytes() == hash) {
            report.unchanged += 1;
        } else {
            write_atomic(w, &abs, text.as_bytes()).await?;
            report.written += 1;
            // Written there before its owner had a folder of their own.
            if let Some(row) = recorded.iter().find(|r| r.location == at) {
                let old = places.playlists().join(at.path());
                if old != abs {
                    remove_written(&old, row).await?;
                }
            }
        }
        // Written down already: no transaction for what is known.
        let known = |r: &PlaylistFileRow| r.location == at && r.hash == hash && r.revision == place.revision;
        if recorded.iter().any(known) {
            continue;
        }
        let mut tx = store.write().await?;
        tx.record_playlist_file(&at, playlist, *format, &hash, place.revision).await?;
        tx.commit().await?;
    }

    // 3. Files at paths the playlist no longer has.
    for row in store.playlist_files(playlist).await? {
        if wanted.contains(&row.location) || !row.location.is_mirror() {
            continue;
        }
        if !edited_away.contains(&row.location) {
            remove_if_ours(w, places, &row).await?;
            report.removed += 1;
        }
        let mut tx = store.write().await?;
        tx.forget_playlist_file(&row.location).await?;
        tx.commit().await?;
    }
    Ok(report)
}

/// Take over the edits made to the playlist's files outside chorus (only of files it writes: an imported source is
/// read on import). Which files were edited.
async fn read_back(
    store: &Store,
    places: &Places,
    playlist: PlaylistId,
    recorded: &[PlaylistFileRow],
    cache: &mut FindCache,
    report: &mut SyncReport,
) -> Result<HashSet<FileLocation>, SyncError> {
    let mut edited_away = HashSet::new();
    // Somebody else's list: what was changed in its file is written over.
    if store.playlist_follow(playlist).await?.is_some() {
        return Ok(edited_away);
    }
    for row in recorded.iter().cloned() {
        if !row.location.is_mirror() {
            continue;
        }
        let Some(abs) = places.file(&row.location) else { continue };
        let Some(bytes) = read_if_exists(&abs).await? else { continue };
        if *blake3::hash(&bytes).as_bytes() == row.hash {
            continue;
        }
        let Some(doc) = super::read(row.format, &bytes) else {
            tracing::warn!(path = %row.location, "a playlist file no longer parses; left as it is, rewritten from the DB");
            continue;
        };
        // As it is now: the other file's edit, read a moment ago, is a change this one doesn't know of.
        let now = store.playlist_place(playlist).await?.ok_or(StoreError::NotFound("playlist"))?;
        let conflict = row.revision != now.revision;
        let edit =
            read_edit(store, FileAt { format: row.format, file: &abs, places }, playlist, &doc, conflict, true, cache)
                .await?;
        let mut tx = store.write().await?;
        let r = match tx.apply_file_edit(playlist, &edit).await {
            Ok(r) => r,
            Err(StoreError::Forbidden(why)) => {
                tracing::warn!(path = %row.location, why, "an edited playlist file is written again: its songs aren't changed by hand");
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        tx.commit().await?;
        tracing::info!(path = %row.location, conflict, added = r.added, removed = r.removed, reordered = r.reordered, "playlist file edited outside chorus: read back");
        report.edits_read += 1;
        report.conflicts += u32::from(conflict);
        report.entries_added += r.added;
        report.entries_removed += r.removed;
        edited_away.insert(row.location);
    }
    Ok(edited_away)
}

/// A playlist entry as the file at `abs` says it: the library's names win for a matched entry (the
/// file shows what plays), its location is the song's file, else its stream's URL.
fn doc_entry(
    e: &chorus_store::EntryRow,
    facts: Option<&chorus_store::EntryFacts>,
    format: Format,
    places: &Places,
    abs: &Path,
) -> DocEntry {
    let mut hints = e.hints.clone();
    hints.location = hints.location.as_deref().map(|l| written_location(format, places, abs, l));
    // An entry nothing here matches may still be a stream's URL.
    let mut remote = hints.location.as_deref().and_then(StreamRef::from_url);
    if let Some(f) = facts {
        hints.title = f.title.clone().or(hints.title);
        hints.artist = f.artist.clone().or(hints.artist);
        hints.album = f.album.clone().or(hints.album);
        hints.duration_ms = f.duration_ms.or(hints.duration_ms);
        hints.recording_mbid = hints.recording_mbid.or_else(|| f.mbid.clone());
        hints.isrc = hints.isrc.or_else(|| f.isrc.clone());
        match (&f.file, &f.stream) {
            (Some(song), _) => {
                hints.location = Some(location_of(format, abs, song));
                remote = None;
            }
            (None, Some(stream)) => {
                hints.location = Some(stream.location());
                remote = Some(stream.clone());
            }
            (None, None) => {}
        }
    }
    DocEntry {
        hints,
        entry_uuid: Some(e.uid.to_string()),
        recording_uuid: facts.map(|f| f.uuid.clone()),
        remote,
        added_at: Some(e.added_at),
    }
}

/// The paths this playlist's files go to. Two playlists may share a name (or differ only in
/// case, which a FAT phone folds): the one that has the plain path keeps it, the other gets
/// its uuid's first block appended.
async fn mirror_paths(
    store: &Store,
    playlist: PlaylistId,
    place: &chorus_store::PlaylistPlace,
) -> Result<Vec<(Format, LibPath)>, SyncError> {
    let at = |tag: Option<&str>| -> Result<Vec<(Format, LibPath)>, PathError> {
        let path = |f| file_path(&place.owner_name, &place.folders, &place.name, tag, f);
        Format::MIRRORED.iter().map(|&f| Ok((f, path(f)?))).collect()
    };
    let plain = at(None)?;
    for (_, p) in &plain {
        if store.mirror_at_path_nocase(mirror_location(p).path()).await?.is_some_and(|other| other != playlist) {
            let short = place.uuid.split('-').next().unwrap_or(&place.uuid);
            return Ok(at(Some(short))?);
        }
    }
    Ok(plain)
}

/// Where a file chorus writes is stored: its path inside the playlist folder ([`file_path`]
/// builds it under `Playlists/`, which stands for that folder).
fn mirror_location(p: &LibPath) -> FileLocation {
    let path = p.as_path();
    let rel = path.strip_prefix(Tree::Playlists.dir()).unwrap_or(path);
    FileLocation::PlaylistDir(rel.to_string_lossy().into_owned())
}

async fn read_if_exists(abs: &Path) -> Result<Option<Vec<u8>>, SyncError> {
    match tokio::fs::read(abs).await {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io(abs)(e)),
    }
}

/// Write beside the target and rename over it: a reader sees the old file or the new one.
async fn write_atomic(permit: &LibraryWrite, abs: &Path, bytes: &[u8]) -> Result<(), SyncError> {
    let dir = abs.parent().unwrap_or(Path::new("."));
    tokio::fs::create_dir_all(dir).await.map_err(io(dir))?;
    let name = abs.file_name().map_or_else(Default::default, |n| n.to_string_lossy().into_owned());
    let tmp = dir.join(format!(".{name}.chorus-tmp"));
    tokio::fs::write(&tmp, bytes).await.map_err(io(&tmp))?;
    library_writes::replace(permit, &tmp, abs).await.map_err(io(abs))
}

/// Delete a file chorus wrote, only if it still holds what chorus wrote.
pub(super) async fn remove_if_ours(_: &LibraryWrite, places: &Places, row: &PlaylistFileRow) -> Result<(), SyncError> {
    match places.file(&row.location) {
        Some(abs) => remove_written(&abs, row).await,
        None => Ok(()),
    }
}

/// Delete the file at `abs`, only if it still holds what chorus wrote as `row`.
async fn remove_written(abs: &Path, row: &PlaylistFileRow) -> Result<(), SyncError> {
    if let Some(b) = read_if_exists(abs).await?
        && *blake3::hash(&b).as_bytes() == row.hash
    {
        tokio::fs::remove_file(abs).await.map_err(io(abs))?;
    }
    Ok(())
}

/// The entries a file now asks for, as edits to apply. A file entry is the playlist entry its
/// entry id names; without one (a file chorus didn't write, or another player rewrote), the
/// first unused entry with the same [`EntryHints::identity`], then the first unused entry of the
/// recording it matches; otherwise it is new.
///
/// `mirror`: the file is one of chorus' own mirrors. If it comes back with none of our ids,
/// another player rewrote it, and entries with nothing to play were dropped by that player,
/// not by the user: they are kept ([`keep_fileless`]). An imported file's omissions are real.
pub(super) async fn read_edit(
    store: &Store,
    at: FileAt<'_>,
    playlist: PlaylistId,
    doc: &Doc,
    conflict: bool,
    mirror: bool,
    cache: &mut FindCache,
) -> Result<Vec<Desired>, SyncError> {
    let place = store.playlist_place(playlist).await?.ok_or(StoreError::NotFound("playlist"))?;
    let current = store.playlist_entries(place.owner, playlist).await?;
    let by_uuid: HashMap<String, Id<_>> = current.iter().map(|e| (e.uid.to_string(), e.id)).collect();
    let mut by_identity: HashMap<String, std::collections::VecDeque<Id<_>>> = HashMap::new();
    let mut by_recording: HashMap<_, std::collections::VecDeque<Id<_>>> = HashMap::new();
    for e in &current {
        if let Some(k) = e.hints.identity() {
            by_identity.entry(k).or_default().push_back(e.id);
        }
        if let Some(r) = e.matched.recording() {
            by_recording.entry(r).or_default().push_back(e.id);
        }
    }
    // Entries the file names by id are theirs: identity pairing never takes them.
    let named_ids: HashSet<_> =
        doc.entries.iter().filter_map(|e| by_uuid.get(e.entry_uuid.as_deref()?).copied()).collect();
    let mut desired = Vec::with_capacity(doc.entries.len());
    let mut seen = HashSet::new();
    let mut added = Vec::new();
    for e in &doc.entries {
        let hints = stored_hints(e, at);
        let named = e.entry_uuid.as_deref().and_then(|u| by_uuid.get(u)).copied().filter(|id| !seen.contains(id));
        let free = |q: &mut std::collections::VecDeque<_>| {
            while let Some(id) = q.pop_front() {
                if !seen.contains(&id) && !named_ids.contains(&id) {
                    return Some(id);
                }
            }
            None
        };
        let mut paired = named.or_else(|| free(by_identity.get_mut(&hints.identity()?)?));
        let mut matched = None;
        if paired.is_none() {
            let m = match_entry(store, e, at, cache).await?;
            paired = m.recording().and_then(|r| free(by_recording.get_mut(&r)?));
            matched = Some(m);
        }
        if let Some(id) = paired {
            seen.insert(id);
            desired.push(Desired::Keep(id));
        } else {
            // A line copied within the file, or a new one: a new entry.
            let matched = matched.unwrap_or(EntryMatch::Unresolved);
            let new = NewEntry { matched, hints };
            desired.push(Desired::New(new.clone()));
            added.push(new);
        }
    }
    if conflict {
        // Keep everything chorus has, in its order; take only the additions.
        let mut keep: Vec<Desired> = current.iter().map(|e| Desired::Keep(e.id)).collect();
        keep.extend(added.into_iter().map(Desired::New));
        return Ok(keep);
    }
    let rewritten_by_another_player = mirror && doc.entries.iter().all(|e| e.entry_uuid.is_none());
    Ok(if rewritten_by_another_player { keep_fileless(&current, desired, &seen) } else { desired })
}

/// Entries with nothing to play (unmatched, no location) can't survive another player's rewrite
/// of the file: Jellyfin, MusicBee and Poweramp drop them. Their absence is not a
/// deletion, so each one the file doesn't name goes back after the entry it followed.
fn keep_fileless(
    current: &[chorus_store::EntryRow],
    mut desired: Vec<Desired>,
    seen: &HashSet<chorus_domain::id::PlaylistEntryId>,
) -> Vec<Desired> {
    let mut after: Option<chorus_domain::id::PlaylistEntryId> = None;
    for e in current {
        let fileless = e.matched.recording().is_none() && e.hints.location.is_none();
        if fileless && !seen.contains(&e.id) {
            let at = after
                .and_then(|a| desired.iter().position(|d| matches!(d, Desired::Keep(k) if *k == a)))
                .map_or(0, |i| i + 1);
            desired.insert(at, Desired::Keep(e.id));
        }
        if fileless || seen.contains(&e.id) {
            after = Some(e.id);
        }
    }
    desired
}

/// Match one entry of a file: our recording uuid, then the stream or the library file it names,
/// then the scrobble resolver (MBID → a unique ISRC → text). Several recordings for an ISRC and nothing
/// better is `Ambiguous`, for the owner to pick.
pub async fn match_entry(
    store: &Store,
    e: &DocEntry,
    at: FileAt<'_>,
    cache: &mut FindCache,
) -> Result<EntryMatch, SyncError> {
    if let Some(u) = &e.recording_uuid
        && let Some(r) = store.recording_by_uuid(u).await?
    {
        return Ok(EntryMatch::Resolved(r));
    }
    if let Some(stream) = &e.remote
        && let Some(r) = store.recording_of_stream(stream).await?
    {
        return Ok(EntryMatch::Resolved(r));
    }
    if let Some(loc) = &e.hints.location
        && let Some((dir, lib)) = at.library_path(loc)
        && let Some(r) = store.recording_at_path(dir, &lib).await?
    {
        return Ok(EntryMatch::Resolved(r));
    }
    match_hints(store, &e.hints, cache).await
}

/// Match by what an entry says of its song (a stream's URL → MBID → a unique ISRC → text), without
/// its file location: [`match_entry`]'s last steps, and the re-match sweep's whole work (a stored
/// entry's location is relative to a playlist file the sweep doesn't have).
pub async fn match_hints(store: &Store, h: &EntryHints, cache: &mut FindCache) -> Result<EntryMatch, SyncError> {
    if let Some(stream) = h.location.as_deref().and_then(StreamRef::from_url)
        && let Some(r) = store.recording_of_stream(&stream).await?
    {
        return Ok(EntryMatch::Resolved(r));
    }
    let text = match (&h.artist, &h.title) {
        (Some(a), Some(t)) => ListenText::new(a, t, h.album.as_deref()).ok(),
        _ => None,
    };
    let mbid = h.recording_mbid.as_deref().and_then(|m| chorus_domain::id::Mbid::parse(m).ok());
    let isrc = h.isrc.as_deref().and_then(|i| chorus_domain::id::Isrc::parse(i).ok());
    if let Some(mut text) = text {
        text.recording_mbid = mbid;
        text.isrc.clone_from(&isrc);
        text.duration = h.duration_ms.map(DurationMs);
        if let Some(link) = cache.find(store, &text).await? {
            return Ok(EntryMatch::Resolved(link.found.target));
        }
    } else if let Some(m) = mbid
        && let Some(r) = store.recording_by_mbid(m).await?
    {
        return Ok(EntryMatch::Resolved(r));
    }
    if let Some(i) = &isrc {
        match store.recordings_by_isrc(i).await?.as_slice() {
            [] => {}
            [r] => return Ok(EntryMatch::Resolved(*r)),
            _ => return Ok(EntryMatch::Ambiguous),
        }
    }
    if let Some(r) = super::otherwise::written_otherwise(store, h).await? {
        return Ok(EntryMatch::Resolved(r));
    }
    Ok(EntryMatch::Unresolved)
}

/// The re-match sweep: every playlist entry not matched to a recording is
/// matched again by its hints (a scan or a merge may have brought its song). Returns how many
/// entries changed. Run by `chorusd`'s housekeeping; idempotent. While the library stays as it was for
/// `tried`, only entries newer than those are looked at.
pub async fn rematch_unmatched(store: &Store, tried: &mut Tried) -> Result<u32, SyncError> {
    const PAGE: u32 = 500;
    let library = store.library_generation().await?;
    let mut after = tried.up_to.filter(|_| tried.library == Some(library));
    let (mut changed, mut cache) = (0, FindCache::default());
    *tried = Tried::default();
    loop {
        let page = store.unmatched_entries(after, PAGE).await?;
        let Some(last) = page.last().map(|(id, _)| *id) else { break };
        let mut found = Vec::new();
        for (id, hints) in &page {
            let m = match_hints(store, hints, &mut cache).await?;
            if m != EntryMatch::Unresolved {
                found.push((*id, m));
            }
        }
        if !found.is_empty() {
            let mut tx = store.write().await?;
            for (id, m) in found {
                changed += u32::from(tx.set_entry_match(id, m).await?);
            }
            tx.commit().await?;
        }
        after = Some(last);
    }
    *tried = Tried { library: Some(library), up_to: after };
    Ok(changed)
}

/// What [`rematch_unmatched`] has tried: the entries up to one, against the library as it was.
#[derive(Debug, Clone, Copy, Default)]
pub struct Tried {
    library: Option<i64>,
    up_to: Option<PlaylistEntryId>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playlist_files::location::relative_to;

    use chorus_domain::audio::Codec;
    use chorus_domain::id::{RecordingId, UserId};
    use chorus_domain::playlist::Generator;
    use chorus_store::Place;
    use chorus_store::testutil::{add_file, file, store};

    /// The blocks of an M3U8 we wrote: the header, then one block per entry (an entry ends at
    /// its location line, or at an `#EXTCHORUS:` line ending `nolocation`).
    fn blocks(text: &str) -> (String, Vec<String>) {
        let mut lines = text.lines().peekable();
        let mut head = String::new();
        while let Some(l) = lines.next_if(|l| l.starts_with("#EXTM3U") || l.starts_with("#PLAYLIST:")) {
            head.push_str(l);
            head.push('\n');
        }
        let (mut out, mut cur) = (Vec::new(), String::new());
        for l in lines {
            cur.push_str(l);
            cur.push('\n');
            if !l.starts_with('#') || (l.starts_with("#EXTCHORUS:") && l.ends_with("nolocation")) {
                out.push(std::mem::take(&mut cur));
            }
        }
        (head, out)
    }

    /// A pass while nothing changed here looks at the files only; one edited or gone names its playlist.
    #[tokio::test]
    async fn a_file_edited_or_gone_is_noticed_and_nothing_else() {
        let (store, _dir) = store().await;
        let places = Places::load(&store, None).await.unwrap().unwrap();
        let w = LibraryWrite::for_tests();
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let mut lists = Vec::new();
        for name in ["One", "Two", "Three"] {
            lists.push(tx.create_playlist(user, None, name).await.unwrap());
        }
        tx.commit().await.unwrap();
        sync_all(&store, &places, &w).await.unwrap();
        assert_eq!(edited_outside(&store, &places).await.unwrap(), []);
        let file = |name: &str| places.playlists().join("owner").join(name);
        std::fs::write(file("One.m3u8"), "#EXTM3U\n").unwrap();
        std::fs::remove_file(file("Three.xspf")).unwrap();
        assert_eq!(edited_outside(&store, &places).await.unwrap(), [lists[0], lists[2]]);
        sync_some(&store, &places, &[lists[0], lists[2]], &w).await.unwrap();
        assert_eq!(edited_outside(&store, &places).await.unwrap(), []);
    }

    /// A playlist chorus fills can't be changed through its file: the file is written again, and the
    /// playlists after it still get their edits.
    #[tokio::test]
    async fn an_edited_file_of_a_generated_playlist_is_written_again_and_stops_no_other() {
        let (store, _dir) = store().await;
        add_file(&store, &file("a.mp3", "One", 1, Codec::Mp3)).await;
        let song = store.tracks_page(1, 0).await.unwrap()[0].recording;
        let places = Places::load(&store, None).await.unwrap().unwrap();
        let w = LibraryWrite::for_tests();
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let radar = tx.create_generated_playlist(owner, Generator::ReleaseRadar, "Radar").await.unwrap();
        let entry = NewEntry { matched: EntryMatch::Resolved(song), hints: EntryHints::default() };
        tx.refresh_generated_playlist(radar, std::slice::from_ref(&entry)).await.unwrap();
        let mine = tx.create_playlist(owner, None, "Mine").await.unwrap();
        tx.add_playlist_entries(owner, mine, Place::End, &[entry]).await.unwrap();
        tx.commit().await.unwrap();
        sync_all(&store, &places, &w).await.unwrap();

        let at = |name: &str| places.playlists().join("owner").join(name);
        let written = std::fs::read_to_string(at("Radar.m3u8")).unwrap();
        let (_, songs) = blocks(&written);
        for name in ["Radar.m3u8", "Mine.m3u8"] {
            let text = std::fs::read_to_string(at(name)).unwrap();
            std::fs::write(at(name), format!("{text}{}", songs[0])).unwrap();
        }
        let r = sync_all(&store, &places, &w).await.unwrap();
        assert_eq!((r.edits_read, r.entries_added), (1, 1), "only the playlist of one's own");
        assert_eq!(store.playlist_entries(owner, radar).await.unwrap().len(), 1);
        assert_eq!(store.playlist_entries(owner, mine).await.unwrap().len(), 2);
        assert_eq!(std::fs::read_to_string(at("Radar.m3u8")).unwrap(), written);
        assert_eq!(edited_outside(&store, &places).await.unwrap(), []);
    }

    /// Two programs each edited one of a playlist's two files: the second edit doesn't undo the first. An
    /// emptied file (a full disk, a sync cut short) takes no song away.
    #[tokio::test]
    async fn both_files_edited_keep_both_edits_and_an_empty_one_removes_nothing() {
        let (store, dir) = store().await;
        let places = Places::load(&store, None).await.unwrap().unwrap();
        let w = LibraryWrite::for_tests();
        let mut songs = Vec::new();
        for (n, title) in [(0, "Archangel"), (1, "Raver"), (2, "Near Dark")] {
            songs.push(add_file(&store, &file(&format!("Sync/{n}.opus"), title, n + 1, Codec::Opus)).await.0);
        }
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let p = tx.create_playlist(owner, None, "Night bus").await.unwrap();
        let first = NewEntry { matched: EntryMatch::Resolved(songs[0]), hints: EntryHints::default() };
        tx.add_playlist_entries(owner, p, Place::End, &[first]).await.unwrap();
        tx.commit().await.unwrap();
        sync_all(&store, &places, &w).await.unwrap();

        let at = |ext: &str| dir.path().join(format!("Playlists/owner/Night bus.{ext}"));
        let m3u = std::fs::read_to_string(at("m3u8")).unwrap();
        std::fs::write(at("m3u8"), format!("{m3u}../../Sync/1.opus\n")).unwrap();
        let xspf = std::fs::read_to_string(at("xspf")).unwrap();
        let more = "<track><location>../../Sync/2.opus</location></track></trackList>";
        assert!(xspf.contains("</trackList>"));
        std::fs::write(at("xspf"), xspf.replace("</trackList>", more)).unwrap();
        let both = sync_all(&store, &places, &w).await.unwrap();
        assert_eq!((both.edits_read, both.entries_added, both.entries_removed), (2, 2, 0), "{both:?}");
        assert_eq!(order(&store, owner, p).await.len(), 3);

        std::fs::write(at("m3u8"), "").unwrap();
        let emptied = sync_all(&store, &places, &w).await.unwrap();
        assert_eq!((emptied.entries_removed, emptied.written), (0, 1), "written again: {emptied:?}");
        assert_eq!(order(&store, owner, p).await.len(), 3);
    }

    /// Names a file system wouldn't take are cut short, two of them that then meet stay two, and a
    /// playlist whose file can't be written keeps no other from its own.
    #[tokio::test]
    async fn long_names_fit_and_one_failure_stops_no_other() {
        let (store, dir) = store().await;
        let places = Places::load(&store, None).await.unwrap().unwrap();
        let w = LibraryWrite::for_tests();
        let long = "夜".repeat(120);
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        for name in [format!("{long}一"), format!("{long}二"), "Blocked".into(), "Last".into()] {
            tx.create_playlist(owner, None, &name).await.unwrap();
        }
        let deep: Vec<String> = (0..5).map(|n| format!("{n} {}", "folder ".repeat(12))).collect();
        let deep: Vec<&str> = deep.iter().map(String::as_str).collect();
        let folder = tx.ensure_playlist_folders(owner, &deep).await.unwrap();
        tx.create_playlist(owner, folder, "Deep").await.unwrap();
        tx.commit().await.unwrap();
        // A directory where a file should go.
        std::fs::create_dir_all(dir.path().join("Playlists/owner/Blocked.m3u8")).unwrap();
        assert!(matches!(sync_all(&store, &places, &w).await, Err(SyncError::Io { .. })), "it is still told");
        let files: Vec<_> = walkdir::WalkDir::new(dir.path().join("Playlists"))
            .into_iter()
            .map(Result::unwrap)
            .filter(|e| e.file_type().is_file())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(files.iter().filter(|f| f.starts_with('夜')).count(), 4, "{files:?}");
        assert!(["Last.m3u8", "Last.xspf", "Deep.m3u8"].iter().all(|f| files.iter().any(|x| x == f)), "{files:?}");
    }

    async fn order(store: &Store, owner: UserId, p: PlaylistId) -> Vec<Option<RecordingId>> {
        store.playlist_entries(owner, p).await.unwrap().iter().map(|e| e.matched.recording()).collect()
    }

    /// The re-match sweep: an entry for a song the library lacks stays unmatched, and matches
    /// once a scan brings the song; a second pass changes nothing.
    #[tokio::test]
    async fn the_sweep_matches_entries_whose_song_arrived() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let p = tx.create_playlist(owner, None, "Wishes").await.unwrap();
        let wish = NewEntry {
            matched: EntryMatch::Unresolved,
            hints: EntryHints {
                title: Some("Near Dark".into()),
                artist: Some("Burial".into()),
                ..EntryHints::default()
            },
        };
        tx.add_playlist_entries(owner, p, Place::End, &[wish]).await.unwrap();
        tx.commit().await.unwrap();
        let mut tried = Tried::default();
        assert_eq!(rematch_unmatched(&store, &mut tried).await.unwrap(), 0, "nothing to match yet");
        let rec = add_file(&store, &file("Sync/Burial/Untrue/02.opus", "Near Dark", 2, Codec::Opus)).await.0;
        assert_eq!(rematch_unmatched(&store, &mut tried).await.unwrap(), 1);
        assert_eq!(order(&store, owner, p).await, [Some(rec)]);
        assert_eq!(rematch_unmatched(&store, &mut tried).await.unwrap(), 0, "idempotent");
    }

    /// Several directories: the same relative path in two
    /// directories is two songs; one in another directory than the playlist file is written
    /// absolute and read back into its directory; with a playlist folder set, the files go
    /// there and name every song absolute.
    #[tokio::test]
    async fn songs_in_two_directories_and_a_playlist_folder_are_named_relative() {
        let (store, dir) = store().await;
        let other = tempfile::tempdir().unwrap();
        let second = store.seed_library_dir(&other.path().to_string_lossy()).await.unwrap();
        let here = add_file(&store, &file("Sync/1.opus", "Archangel", 1, Codec::Opus)).await.0;
        let scan = store.begin_scan(second).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let there = tx.upsert_local_file(&file("Sync/1.opus", "Near Dark", 1, Codec::Opus), scan).await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let p = tx.create_playlist(owner, None, "Both").await.unwrap();
        let new = |m| NewEntry { matched: EntryMatch::Resolved(m), hints: EntryHints::default() };
        tx.add_playlist_entries(owner, p, Place::End, &[new(here), new(there)]).await.unwrap();
        tx.commit().await.unwrap();
        assert_ne!(here, there, "same relative path, two directories: two songs");

        let places = Places::configured(&store).await.unwrap().unwrap();
        let mut cache = FindCache::default();
        sync_playlist(&store, &places, p, &mut cache, &LibraryWrite::for_tests()).await.unwrap();
        let m3u_path = dir.path().join("Playlists/owner/Both.m3u8");
        let m3u = std::fs::read_to_string(&m3u_path).unwrap();
        let far_abs = other.path().join("Sync/1.opus");
        let far = relative_to(m3u_path.parent().unwrap(), &far_abs).to_string_lossy().into_owned();
        assert!(far.starts_with("../../../"), "{far}");
        assert!(m3u.lines().any(|l| l == "../../Sync/1.opus"), "the first directory's song: {m3u}");
        assert!(m3u.lines().any(|l| l == far), "the other directory's song, relative too: {m3u}");
        let far_abs = far_abs.to_string_lossy().into_owned();

        // Read back: each location finds its own directory's song.
        let at = FileAt { format: Format::M3u8, file: &m3u_path, places: &places };
        let e = |loc: &str| DocEntry {
            hints: EntryHints { location: Some(loc.into()), ..EntryHints::default() },
            ..DocEntry::default()
        };
        assert_eq!(match_entry(&store, &e(&far), at, &mut cache).await.unwrap(), EntryMatch::Resolved(there));
        assert_eq!(
            match_entry(&store, &e(&far_abs), at, &mut cache).await.unwrap(),
            EntryMatch::Resolved(there),
            "an absolute location (another player's) is read too"
        );
        assert_eq!(
            match_entry(&store, &e("../../Sync/1.opus"), at, &mut cache).await.unwrap(),
            EntryMatch::Resolved(here)
        );

        // A playlist folder of its own: the files go there, every song still relative.
        let own = tempfile::tempdir().unwrap();
        let mut tx = store.write().await.unwrap();
        let patch = chorus_domain::settings::ServerSettingsPatch {
            playlist_dir: Some(Some(own.path().to_string_lossy().into_owned())),
            ..Default::default()
        };
        tx.set_server_settings(patch, &chorus_store::Actor::User(owner)).await.unwrap();
        tx.commit().await.unwrap();
        let places = Places::configured(&store).await.unwrap().unwrap();
        sync_playlist(&store, &places, p, &mut cache, &LibraryWrite::for_tests()).await.unwrap();
        let moved_path = own.path().join("owner/Both.m3u8");
        let moved = std::fs::read_to_string(&moved_path).unwrap();
        for song in [dir.path().join("Sync/1.opus"), other.path().join("Sync/1.opus")] {
            let rel = relative_to(moved_path.parent().unwrap(), &song).to_string_lossy().into_owned();
            assert!(rel.starts_with("../") && moved.lines().any(|l| l == rel), "{rel} in {moved}");
        }
    }

    /// A5's exit test: DB → files → an edit outside chorus → a sync keeps every entry and the
    /// order; then a conflicting edit loses nothing, and a rename moves the files.
    #[tokio::test]
    async fn files_mirror_the_db_and_outside_edits_come_back() {
        let (store, dir) = store().await;
        let root = dir.path();
        let places = Places::load(&store, None).await.unwrap().unwrap();
        let mut r = Vec::new();
        for (i, t) in ["Archangel", "Ghost Hardware", "Raver"].iter().enumerate() {
            r.push(
                add_file(&store, &file(&format!("Sync/{i}.opus"), t, u32::try_from(i).unwrap() + 1, Codec::Opus))
                    .await
                    .0,
            );
        }
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let p = tx.create_playlist(owner, None, "Night bus").await.unwrap();
        let new = |m| NewEntry { matched: m, hints: EntryHints::default() };
        let wish = NewEntry {
            matched: EntryMatch::Unresolved,
            hints: EntryHints { title: Some("Untrue".into()), artist: Some("Burial".into()), ..EntryHints::default() },
        };
        let entries =
            [new(EntryMatch::Resolved(r[0])), new(EntryMatch::Resolved(r[1])), wish, new(EntryMatch::Resolved(r[2]))];
        tx.add_playlist_entries(owner, p, Place::End, &entries).await.unwrap();
        tx.commit().await.unwrap();
        let mut cache = FindCache::default();

        let first = sync_playlist(&store, &places, p, &mut cache, &LibraryWrite::for_tests()).await.unwrap();
        assert_eq!((first.written, first.unchanged), (2, 0));
        let m3u = root.join("Playlists/owner/Night bus.m3u8");
        let text = std::fs::read_to_string(&m3u).unwrap();
        assert!(text.contains("\n../../Sync/0.opus\n"), "{text}");
        assert!(root.join("Playlists/owner/Night bus.xspf").exists());
        let again = sync_playlist(&store, &places, p, &mut cache, &LibraryWrite::for_tests()).await.unwrap();
        assert_eq!((again.written, again.unchanged), (0, 2), "nothing changed, nothing written");

        // Outside: reverse the order, drop "Ghost Hardware", add a bare line for a library file.
        let (head, mut b) = blocks(&text);
        b.reverse();
        b.retain(|x| !x.contains("Ghost Hardware"));
        b.push("../../Sync/1.opus\n".into());
        std::fs::write(&m3u, format!("{head}{}", b.concat())).unwrap();
        let edited = sync_playlist(&store, &places, p, &mut cache, &LibraryWrite::for_tests()).await.unwrap();
        // The bare line names the same recording as the dropped block: the same entry, moved.
        assert_eq!((edited.edits_read, edited.conflicts, edited.entries_added, edited.entries_removed), (1, 0, 0, 0));
        assert_eq!(order(&store, owner, p).await, [Some(r[2]), None, Some(r[0]), Some(r[1])]);
        let xspf = std::fs::read_to_string(root.join("Playlists/owner/Night bus.xspf")).unwrap();
        assert!(xspf.find("Sync/2.opus").unwrap() < xspf.find("Sync/0.opus").unwrap(), "the other file follows");
        let unresolved = &store.playlist_entries(owner, p).await.unwrap()[1];
        assert_eq!(unresolved.hints.title.as_deref(), Some("Untrue"), "an unmatched entry survives the round trip");

        // Jellyfin rewrites the file on an edit: paths only, no ids, no fileless entries. The
        // fileless wish is not deleted by that; the removal Jellyfin made is taken.
        let jelly =
            "#EXTM3U\n#EXTINF:1,Burial - Raver\n../../Sync/2.opus\n#EXTINF:1,Burial - Archangel\n../../Sync/0.opus\n";
        std::fs::write(&m3u, jelly).unwrap();
        let jf = sync_playlist(&store, &places, p, &mut cache, &LibraryWrite::for_tests()).await.unwrap();
        assert_eq!((jf.entries_added, jf.entries_removed), (0, 1), "{jf:?}");
        assert_eq!(order(&store, owner, p).await, [Some(r[2]), None, Some(r[0])], "the wish keeps its place");
        let mut tx = store.write().await.unwrap();
        tx.add_playlist_entries(owner, p, Place::End, &[new(EntryMatch::Resolved(r[1]))]).await.unwrap();
        tx.commit().await.unwrap();
        sync_playlist(&store, &places, p, &mut cache, &LibraryWrite::for_tests()).await.unwrap();

        // Conflict: chorus adds an entry, and the file (written before that) drops one.
        let text = std::fs::read_to_string(&m3u).unwrap();
        let mut tx = store.write().await.unwrap();
        tx.add_playlist_entries(owner, p, Place::End, &[new(EntryMatch::Resolved(r[0]))]).await.unwrap();
        tx.commit().await.unwrap();
        let (head, mut b) = blocks(&text);
        b.remove(0);
        std::fs::write(&m3u, format!("{head}{}", b.concat())).unwrap();
        let conflict = sync_playlist(&store, &places, p, &mut cache, &LibraryWrite::for_tests()).await.unwrap();
        assert_eq!((conflict.conflicts, conflict.entries_removed), (1, 0));
        assert_eq!(order(&store, owner, p).await.len(), 5, "a conflict loses nothing");

        // A rename moves the files; the old ones go.
        let mut tx = store.write().await.unwrap();
        tx.rename_playlist(owner, p, "Night bus 2").await.unwrap();
        tx.commit().await.unwrap();
        let renamed = sync_playlist(&store, &places, p, &mut cache, &LibraryWrite::for_tests()).await.unwrap();
        assert_eq!((renamed.written, renamed.removed), (2, 2));
        assert!(!m3u.exists() && root.join("Playlists/owner/Night bus 2.m3u8").exists());
    }
}
