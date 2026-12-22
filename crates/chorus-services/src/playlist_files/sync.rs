//! Two-way sync between the playlists in the DB and their files under `Playlists/<owner>/`.
//!
//! For each playlist, [`sync_playlist`]:
//!
//! 1. **Reads back** every file it wrote before. A file whose bytes no longer hash to what was
//!    recorded was edited outside chorus: its entries are matched ([`match_entry`]) and applied.
//!    If chorus also changed the playlist since that write (the revisions differ), the file can't
//!    tell "added in chorus" from "removed in the file", so only the file's **additions** are
//!    taken; nothing is removed or reordered (no entry is ever lost to a conflict).
//! 2. **Writes** the current entries as `.m3u8` and `.xspf`: to a temporary file beside the
//!    target, then a rename, so a reader never sees half a playlist. A file whose bytes are
//!    already right is left alone (its mtime too, so device sync doesn't recopy it).
//! 3. **Removes** a file it wrote at a path the playlist no longer has (renamed, moved to another
//!    folder), unless it was edited since (then it was read in step 1 and is left for the user).
//!
//! Paths are FAT-safe ([`SafeName`]): the tree is synced to phones.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use chorus_domain::id::LibraryDirId;
use chorus_domain::id::{Id, PlaylistEntryId, PlaylistId};
use chorus_domain::listen::ListenText;
use chorus_domain::name::SafeName;
use chorus_domain::path::{LibPath, PathError, Tree};
use chorus_domain::playlist::{EntryHints, EntryMatch, FileLocation};
use chorus_domain::stream::StreamRef;
use chorus_domain::time::DurationMs;
use chorus_store::{Desired, NewEntry, PlaylistFileRow, Store, StoreError};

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
    let mut report = SyncReport::default();
    let mut cache = FindCache::default();
    for p in store.all_playlist_ids().await? {
        report.add(sync_playlist(store, places, p, &mut cache, w).await?);
    }
    tracing::info!(?report, "playlist files synced");
    Ok(report)
}

/// Sync `playlists` only: the ones that changed.
pub async fn sync_some(
    store: &Store,
    places: &Places,
    playlists: &[PlaylistId],
    w: &LibraryWrite,
) -> Result<SyncReport, SyncError> {
    let _one_at_a_time = SYNCING.lock().await;
    let mut report = SyncReport::default();
    let mut cache = FindCache::default();
    for p in playlists {
        report.add(sync_playlist(store, places, *p, &mut cache, w).await?);
    }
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

/// The library path a playlist's file of this format goes to.
pub fn file_path(owner: &str, folders: &[String], name: &str, format: Format) -> Result<LibPath, PathError> {
    let mut parts = vec![SafeName::component(owner)];
    parts.extend(folders.iter().map(|f| SafeName::component(f)));
    parts.push(SafeName::component(&format!("{name}.{}", format.as_str())));
    LibPath::build(Tree::Playlists, &parts)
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
    let mirrored = mirror_paths(store, playlist, &place).await?;

    // 1. Read back outside edits (only files chorus writes: an imported source is read on import).
    let mut edited_away = HashSet::new();
    let recorded = store.playlist_files(playlist).await?;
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
        let conflict = row.revision != place.revision;
        let edit =
            read_edit(store, FileAt { format: row.format, file: &abs, places }, playlist, &doc, conflict, true, cache)
                .await?;
        let mut tx = store.write().await?;
        let r = tx.apply_file_edit(playlist, &edit).await?;
        tx.commit().await?;
        tracing::info!(path = %row.location, conflict, added = r.added, removed = r.removed, reordered = r.reordered, "playlist file edited outside chorus: read back");
        report.edits_read += 1;
        report.conflicts += u32::from(conflict);
        report.entries_added += r.added;
        report.entries_removed += r.removed;
        edited_away.insert(row.location);
    }

    // 2. Write the current entries.
    let place = store.playlist_place(playlist).await?.ok_or(StoreError::NotFound("playlist"))?;
    let entries = store.playlist_entries(place.owner, playlist).await?;
    let recs: Vec<_> = entries.iter().filter_map(|e| e.matched.recording()).collect();
    let facts = store.entry_facts(&recs).await?;
    let wanted: HashSet<FileLocation> = mirrored.iter().map(|(_, p)| mirror_location(p)).collect();
    for (format, path) in &mirrored {
        let at = mirror_location(path);
        let abs = places.playlists().join(at.path());
        let doc = Doc {
            title: Some(place.name.clone()),
            identifier: place.source_uri.clone(),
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
    let at = |name: &str| -> Result<Vec<(Format, LibPath)>, PathError> {
        Format::MIRRORED.iter().map(|&f| Ok((f, file_path(&place.owner_name, &place.folders, name, f)?))).collect()
    };
    let plain = at(&place.name)?;
    for (_, p) in &plain {
        if store.mirror_at_path_nocase(mirror_location(p).path()).await?.is_some_and(|other| other != playlist) {
            let short = place.uuid.split('-').next().unwrap_or(&place.uuid);
            return Ok(at(&format!("{} ({short})", place.name))?);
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
async fn remove_if_ours(_: &LibraryWrite, places: &Places, row: &PlaylistFileRow) -> Result<(), SyncError> {
    let Some(abs) = places.file(&row.location) else { return Ok(()) };
    if let Some(b) = read_if_exists(&abs).await?
        && *blake3::hash(&b).as_bytes() == row.hash
    {
        tokio::fs::remove_file(&abs).await.map_err(io(&abs))?;
    }
    Ok(())
}

/// A song (absolute) as the playlist file at `file` names it: relative to the file's folder
/// when the song's library directory also holds the file (so the tree can move, and a phone
/// with the same layout plays it), else absolute (places.rs). XSPF locations are URIs, so they
/// are percent-encoded (an absolute one as `file://`); M3U8 lines are plain paths.
fn location_of(format: Format, file: &Path, song: &Path) -> String {
    let rel = file.parent().map_or_else(|| song.to_owned(), |from| relative_to(from, song));
    let p = rel.to_string_lossy();
    match format {
        Format::Xspf | Format::Jspf => encode_uri_path(&p),
        Format::M3u8 | Format::Nsp => p.into_owned(),
    }
}

/// `to` as seen from the directory `from`, both absolute and clean (`../` where they part).
/// Always relative (the owner, session 009): a playlist folder and the music can then move
/// together. Purely lexical; a dozen lines, so no crate (`pathdiff` does the same).
pub(super) fn relative_to(from: &Path, to: &Path) -> PathBuf {
    let (a, b): (Vec<_>, Vec<_>) = (from.components().collect(), to.components().collect());
    let shared = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut out = PathBuf::new();
    for _ in shared..a.len() {
        out.push("..");
    }
    for c in &b[shared..] {
        out.push(c);
    }
    out
}

fn encode_uri_path(p: &str) -> String {
    let mut out = String::with_capacity(p.len());
    for b in p.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/!$&'()*+,;=:@".contains(&b) {
            out.push(char::from(b));
        } else {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            out.extend(['%', char::from(HEX[usize::from(b >> 4)]), char::from(HEX[usize::from(b & 15)])]);
        }
    }
    out
}

fn decode_uri_path(p: &str) -> String {
    let bytes = p.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(h) = p.get(i + 1..i + 3)
            && let Ok(b) = u8::from_str_radix(h, 16)
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The library file a location points at (its directory and the path inside it), if it points
/// inside a library directory. XSPF and JSPF locations are URIs (percent-decoded); an M3U line
/// is a plain path unless it says `file://`.
pub fn library_path_of(
    location: &str,
    format: Format,
    playlist_file: &Path,
    places: &Places,
) -> Option<(LibraryDirId, String)> {
    places.locate(&absolute_location(location, format, playlist_file)?)
}

/// Where a file's location points, as a clean absolute path; `None` for a URL.
fn absolute_location(location: &str, format: Format, playlist_file: &Path) -> Option<PathBuf> {
    let loc = match (location.strip_prefix("file://"), format) {
        (Some(rest), _) => decode_uri_path(rest),
        (None, Format::Xspf | Format::Jspf) => decode_uri_path(location),
        (None, Format::M3u8 | Format::Nsp) => location.to_owned(),
    };
    if loc.contains("://") {
        return None;
    }
    let joined = playlist_file.parent()?.join(&loc);
    let mut clean = PathBuf::new();
    for c in joined.components() {
        match c {
            Component::ParentDir => {
                clean.pop();
            }
            Component::CurDir => {}
            other => clean.push(other),
        }
    }
    Some(clean)
}

/// A playlist file being read: its format, where it is (absolute), and the library
/// directories its locations may point into.
#[derive(Debug, Clone, Copy)]
pub struct FileAt<'a> {
    pub format: Format,
    pub file: &'a Path,
    pub places: &'a Places,
}

impl FileAt<'_> {
    fn library_path(&self, location: &str) -> Option<(LibraryDirId, String)> {
        library_path_of(location, self.format, self.file, self.places)
    }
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
/// of the file: Jellyfin, MusicBee and Poweramp drop them (research/12). Their absence is not a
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

/// The hints kept for an entry read from a file. A location's relative form depends on where
/// the file is, so it is stored without one ([`Places::portable`]). URLs are kept as written.
/// ([`written_location`] turns it back for another file.)
pub(super) fn stored_hints(e: &DocEntry, at: FileAt<'_>) -> EntryHints {
    let mut h = e.hints.clone();
    if let Some(loc) = &h.location
        && let Some(abs) = absolute_location(loc, at.format, at.file)
    {
        h.location = Some(at.places.portable(&abs));
    }
    h
}

/// A stored location as the file at `file` writes it ([`location_of`]); a URL as it is.
fn written_location(format: Format, places: &Places, file: &Path, stored: &str) -> String {
    if stored.contains("://") {
        return stored.to_owned();
    }
    // A song in a directory that is gone keeps its stored text.
    places.portable_file(stored).map_or_else(|| stored.to_owned(), |abs| location_of(format, file, &abs))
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
    Ok(EntryMatch::Unresolved)
}

/// The re-match sweep (API-FINISH.md): every playlist entry not matched to a recording is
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
    use super::super::places::test_support::dir;
    use super::*;

    fn lib_places(playlist_dir: Option<&str>) -> Places {
        let dirs = vec![dir(1, "/lib"), dir(2, "/more")];
        Places::new(dirs, playlist_dir.map(PathBuf::from)).unwrap()
    }

    #[test]
    fn locations_point_back_into_the_library() {
        let places = lib_places(None);
        let lib = |rel: &str| Some((Id::from_raw(1), rel.to_owned()));
        let file = Path::new("/lib/Playlists/owner/Moods/Late.m3u8");
        let song = Path::new("/lib/Sync/Burial/Untrue/02 Archangel #1.opus");
        let m3u = location_of(Format::M3u8, file, song);
        assert_eq!(m3u, "../../../Sync/Burial/Untrue/02 Archangel #1.opus");
        let xspf = location_of(Format::Xspf, file, song);
        assert_eq!(xspf, "../../../Sync/Burial/Untrue/02%20Archangel%20%231.opus");
        for (loc, f) in [(m3u, Format::M3u8), (xspf, Format::Xspf)] {
            assert_eq!(library_path_of(&loc, f, file, &places), lib("Sync/Burial/Untrue/02 Archangel #1.opus"));
        }
        assert_eq!(library_path_of("../../../Sync/100%25.opus", Format::M3u8, file, &places), lib("Sync/100%25.opus"));
        assert_eq!(library_path_of("https://www.youtube.com/watch?v=x", Format::M3u8, file, &places), None);
        assert_eq!(library_path_of("../../../../etc/passwd", Format::M3u8, file, &places), None, "outside the library");
        assert_eq!(library_path_of("file:///lib/Sync/a%C3%A9.opus", Format::M3u8, file, &places), lib("Sync/aé.opus"));
    }

    /// A song in another directory than the playlist file is still named relative (the owner,
    /// session 009), and read back into that directory, as is an absolute location another
    /// player wrote; so is a song seen from a playlist folder outside every directory.
    #[test]
    fn songs_in_another_directory_are_named_relative() {
        let places = lib_places(None);
        let file = Path::new("/lib/Playlists/owner/Late.m3u8");
        let song = Path::new("/more/Burial/1 a.opus");
        assert_eq!(location_of(Format::M3u8, file, song), "../../../more/Burial/1 a.opus");
        assert_eq!(location_of(Format::Xspf, file, song), "../../../more/Burial/1%20a.opus");
        for (loc, f) in
            [("../../../more/Burial/1%20a.opus", Format::Xspf), ("file:///more/Burial/1%20a.opus", Format::Xspf)]
        {
            assert_eq!(
                library_path_of(loc, f, file, &places),
                Some((Id::from_raw(2), "Burial/1 a.opus".into())),
                "{loc}"
            );
        }
        let file = Path::new("/srv/playlists/owner/Late.m3u8");
        assert_eq!(location_of(Format::M3u8, file, Path::new("/lib/A/1.flac")), "../../../lib/A/1.flac");
        // Stored song locations don't depend on the playlist file, nor on which directory is first.
        let (lib, more) = (dir(1, "/lib").uid, dir(2, "/more").uid);
        assert_eq!(places.portable(Path::new("/lib/A/1.flac")), format!("chorus-dir:{lib}/A/1.flac"));
        assert_eq!(places.portable(song), format!("chorus-dir:{more}/Burial/1 a.opus"));
        assert_eq!(places.portable_file(&format!("chorus-dir:{lib}/A/1.flac")).unwrap(), Path::new("/lib/A/1.flac"));
        assert_eq!(places.portable_file("/elsewhere/1 a.opus").unwrap(), Path::new("/elsewhere/1 a.opus"));
    }

    use chorus_domain::audio::Codec;
    use chorus_domain::id::{RecordingId, UserId};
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
        let (store, dir) = store().await;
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

    /// Several directories (REFACTOR-library-dirs.md): the same relative path in two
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

#[cfg(test)]
mod location_tests {
    use super::*;

    fn places_dir_uid() -> chorus_domain::id::LibraryDirUid {
        super::super::places::test_support::dir(1, "/lib").uid
    }

    /// research/12: an unmatched entry's location is re-based for the file it is written to.
    #[test]
    fn stored_locations_are_rebased_per_file() {
        let places = Places::new(vec![super::super::places::test_support::dir(1, "/lib")], None).unwrap();
        let src = Path::new("/lib/Sync/Spotify/M3U/a.m3u8");
        let at = FileAt { format: Format::M3u8, file: src, places: &places };
        let mut e = DocEntry::default();
        e.hints.location = Some("../Tracks/X/Gone.ogg".into());
        let stored = format!("chorus-dir:{}/Sync/Spotify/Tracks/X/Gone.ogg", places_dir_uid());
        assert_eq!(stored_hints(&e, at).location, Some(stored.clone()));
        e.hints.location = Some("../../../../elsewhere/b.ogg".into());
        assert_eq!(stored_hints(&e, at).location.as_deref(), Some("/elsewhere/b.ogg"), "outside: absolute");
        // Written into a file two folders down.
        let to = Path::new("/lib/Playlists/owner/b.m3u8");
        assert_eq!(written_location(Format::M3u8, &places, to, &stored), "../../Sync/Spotify/Tracks/X/Gone.ogg");
        // A song in a directory that is gone keeps its stored text.
        let gone = "chorus-dir:00000000-0000-7000-8000-000000000000/x.ogg";
        assert_eq!(written_location(Format::M3u8, &places, to, gone), gone);
        // Outside the library too: relative, always (the owner, session 009).
        assert_eq!(written_location(Format::Xspf, &places, to, "/elsewhere/b c.ogg"), "../../../elsewhere/b%20c.ogg");
        assert_eq!(written_location(Format::M3u8, &places, to, "https://y.t/x"), "https://y.t/x");
    }
}
