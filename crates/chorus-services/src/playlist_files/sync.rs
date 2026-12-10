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

use chorus_domain::id::{Id, PlaylistId};
use chorus_domain::listen::ListenText;
use chorus_domain::name::SafeName;
use chorus_domain::path::{LibPath, PathError, Tree};
use chorus_domain::playlist::{EntryHints, EntryMatch};
use chorus_domain::time::DurationMs;
use chorus_store::{Desired, NewEntry, PlaylistFileRow, Store, StoreError};

use super::{Doc, DocEntry, Format};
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
static SYNCING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Sync every playlist (after a scan, and at startup). A call made while another runs waits for
/// it, then syncs again (the edits made meanwhile are seen).
pub async fn sync_all(store: &Store, root: &Path) -> Result<SyncReport, SyncError> {
    let _one_at_a_time = SYNCING.lock().await;
    let mut report = SyncReport::default();
    let mut cache = FindCache::default();
    for p in store.all_playlist_ids().await? {
        report.add(sync_playlist(store, root, p, &mut cache).await?);
    }
    tracing::info!(?report, "playlist files synced");
    Ok(report)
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
    root: &Path,
    playlist: PlaylistId,
    cache: &mut FindCache,
) -> Result<SyncReport, SyncError> {
    let mut report = SyncReport::default();
    let Some(place) = store.playlist_place(playlist).await? else { return Ok(report) };
    let mirrored = mirror_paths(store, playlist, &place).await?;

    // 1. Read back outside edits (only files chorus writes: an imported source is read on import).
    let mut edited_away = HashSet::new();
    for row in store.playlist_files(playlist).await? {
        if !row.path.starts_with(Tree::Playlists.dir()) {
            continue;
        }
        let abs = root.join(&row.path);
        let Some(bytes) = read_if_exists(&abs).await? else { continue };
        if *blake3::hash(&bytes).as_bytes() == row.hash {
            continue;
        }
        let Some(doc) = super::read(row.format, &bytes) else {
            tracing::warn!(path = %row.path, "a playlist file no longer parses; left as it is, rewritten from the DB");
            continue;
        };
        let conflict = row.revision != place.revision;
        let edit =
            read_edit(store, FileAt { format: row.format, file: &abs, root }, playlist, &doc, conflict, true, cache)
                .await?;
        let mut tx = store.write().await?;
        let r = tx.apply_file_edit(playlist, &edit).await?;
        tx.commit().await?;
        tracing::info!(path = %row.path, conflict, added = r.added, removed = r.removed, reordered = r.reordered, "playlist file edited outside chorus: read back");
        report.edits_read += 1;
        report.conflicts += u32::from(conflict);
        report.entries_added += r.added;
        report.entries_removed += r.removed;
        edited_away.insert(row.path);
    }

    // 2. Write the current entries.
    let place = store.playlist_place(playlist).await?.ok_or(StoreError::NotFound("playlist"))?;
    let entries = store.playlist_entries(place.owner, playlist).await?;
    let recs: Vec<_> = entries.iter().filter_map(|e| e.matched.recording()).collect();
    let facts = store.entry_facts(&recs).await?;
    let wanted: HashSet<String> = mirrored.iter().map(|(_, p)| lib_str(p)).collect();
    for (format, path) in &mirrored {
        let depth = path.as_path().parent().map_or(0, |d| d.components().count());
        let doc = Doc {
            title: Some(place.name.clone()),
            identifier: place.source_uri.clone(),
            entries: entries
                .iter()
                .map(|e| {
                    let mut hints = e.hints.clone();
                    hints.location = hints.location.as_deref().and_then(|l| written_location(*format, depth, l));
                    let f = e.matched.recording().and_then(|r| facts.get(&r));
                    if let Some(f) = f {
                        // The library's names win for a matched entry: the file shows what plays.
                        hints.title = f.title.clone().or(hints.title);
                        hints.artist = f.artist.clone().or(hints.artist);
                        hints.album = f.album.clone().or(hints.album);
                        hints.duration_ms = f.duration_ms.or(hints.duration_ms);
                        hints.recording_mbid = hints.recording_mbid.or_else(|| f.mbid.clone());
                        hints.isrc = hints.isrc.or_else(|| f.isrc.clone());
                        if let Some(p) = &f.path {
                            hints.location = Some(relative_location(*format, depth, p));
                        }
                    }
                    DocEntry { hints, entry_uuid: Some(e.uid.to_string()), recording_uuid: f.map(|f| f.uuid.clone()) }
                })
                .collect(),
        };
        let text = super::write(*format, &doc);
        let hash = *blake3::hash(text.as_bytes()).as_bytes();
        let rel = lib_str(path);
        let abs = root.join(path.as_path());
        if read_if_exists(&abs).await?.is_some_and(|b| *blake3::hash(&b).as_bytes() == hash) {
            report.unchanged += 1;
        } else {
            write_atomic(&abs, text.as_bytes()).await?;
            report.written += 1;
        }
        let mut tx = store.write().await?;
        tx.record_playlist_file(&rel, playlist, *format, &hash, place.revision).await?;
        tx.commit().await?;
    }

    // 3. Files at paths the playlist no longer has.
    for row in store.playlist_files(playlist).await? {
        if wanted.contains(&row.path) || !row.path.starts_with(Tree::Playlists.dir()) {
            continue;
        }
        if !edited_away.contains(&row.path) {
            remove_if_ours(root, &row).await?;
            report.removed += 1;
        }
        let mut tx = store.write().await?;
        tx.forget_playlist_file(&row.path).await?;
        tx.commit().await?;
    }
    Ok(report)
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
        if store.playlist_at_path_nocase(&lib_str(p)).await?.is_some_and(|other| other != playlist) {
            let short = place.uuid.split('-').next().unwrap_or(&place.uuid);
            return Ok(at(&format!("{} ({short})", place.name))?);
        }
    }
    Ok(plain)
}

fn lib_str(p: &LibPath) -> String {
    p.as_path().to_string_lossy().into_owned()
}

async fn read_if_exists(abs: &Path) -> Result<Option<Vec<u8>>, SyncError> {
    match tokio::fs::read(abs).await {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io(abs)(e)),
    }
}

/// Write beside the target and rename over it: a reader sees the old file or the new one.
async fn write_atomic(abs: &Path, bytes: &[u8]) -> Result<(), SyncError> {
    let dir = abs.parent().unwrap_or(Path::new("."));
    tokio::fs::create_dir_all(dir).await.map_err(io(dir))?;
    let name = abs.file_name().map_or_else(Default::default, |n| n.to_string_lossy().into_owned());
    let tmp = dir.join(format!(".{name}.chorus-tmp"));
    tokio::fs::write(&tmp, bytes).await.map_err(io(&tmp))?;
    tokio::fs::rename(&tmp, abs).await.map_err(io(abs))?;
    Ok(())
}

/// Delete a file chorus wrote, only if it still holds what chorus wrote.
async fn remove_if_ours(root: &Path, row: &PlaylistFileRow) -> Result<(), SyncError> {
    let abs = root.join(&row.path);
    if let Some(b) = read_if_exists(&abs).await?
        && *blake3::hash(&b).as_bytes() == row.hash
    {
        tokio::fs::remove_file(&abs).await.map_err(io(&abs))?;
    }
    Ok(())
}

/// A library file as the playlist file names it: relative to the playlist's folder (so the
/// tree can move, and a phone with the same layout plays it). XSPF locations are URIs, so
/// they are percent-encoded; M3U8 lines are plain paths.
fn relative_location(format: Format, depth: usize, target: &LibPath) -> String {
    let mut s = "../".repeat(depth);
    let p = lib_str(target);
    match format {
        Format::Xspf | Format::Jspf => s.push_str(&encode_uri_path(&p)),
        Format::M3u8 => s.push_str(&p),
    }
    s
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

/// The library path a file's location points at, if it points inside the library. XSPF and
/// JSPF locations are URIs (percent-decoded); an M3U line is a plain path unless it says `file://`.
pub fn library_path_of(location: &str, format: Format, playlist_file: &Path, root: &Path) -> Option<String> {
    let abs = absolute_location(location, format, playlist_file)?;
    let rel = abs.strip_prefix(root).ok()?;
    Some(rel.to_string_lossy().into_owned())
}

/// Where a file's location points, as a clean absolute path; `None` for a URL.
fn absolute_location(location: &str, format: Format, playlist_file: &Path) -> Option<PathBuf> {
    let loc = match (location.strip_prefix("file://"), format) {
        (Some(rest), _) => decode_uri_path(rest),
        (None, Format::Xspf | Format::Jspf) => decode_uri_path(location),
        (None, Format::M3u8) => location.to_owned(),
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

/// A playlist file being read: its format, where it is, and the library root its locations
/// are relative to.
#[derive(Debug, Clone, Copy)]
pub struct FileAt<'a> {
    pub format: Format,
    pub file: &'a Path,
    pub root: &'a Path,
}

impl FileAt<'_> {
    fn library_path(&self, location: &str) -> Option<String> {
        library_path_of(location, self.format, self.file, self.root)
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
/// the file is, so it is stored without one: relative to the library root when inside it, else
/// absolute. URLs are kept as written. ([`written_location`] turns it back for another file.)
pub(super) fn stored_hints(e: &DocEntry, at: FileAt<'_>) -> EntryHints {
    let mut h = e.hints.clone();
    if let Some(loc) = &h.location
        && let Some(abs) = absolute_location(loc, at.format, at.file)
    {
        h.location = Some(match abs.strip_prefix(at.root) {
            Ok(rel) => rel.to_string_lossy().into_owned(),
            Err(_) => abs.to_string_lossy().into_owned(),
        });
    }
    h
}

/// A stored location as a file at `depth` folders below the root writes it: a library path
/// relative to that file, an absolute path or a URL as it is (percent-encoded in XSPF/JSPF).
fn written_location(format: Format, depth: usize, stored: &str) -> Option<String> {
    if stored.contains("://") {
        return Some(stored.to_owned());
    }
    if Path::new(stored).is_absolute() {
        return Some(match format {
            Format::Xspf | Format::Jspf => format!("file://{}", encode_uri_path(stored)),
            Format::M3u8 => stored.to_owned(),
        });
    }
    LibPath::existing(stored).ok().map(|p| relative_location(format, depth, &p))
}

/// Match one entry of a file: our recording uuid, then the library file it names, then the
/// scrobble resolver (MBID → a unique ISRC → text). Several recordings for an ISRC and nothing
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
    if let Some(loc) = &e.hints.location
        && let Some(lib) = at.library_path(loc)
        && let Some(r) = store.recording_at_path(&lib).await?
    {
        return Ok(EntryMatch::Resolved(r));
    }
    match_hints(store, &e.hints, cache).await
}

/// Match by what an entry says of its song (MBID → a unique ISRC → text), without its file
/// location: [`match_entry`]'s last steps, and the re-match sweep's whole work (a stored
/// entry's location is relative to a playlist file the sweep doesn't have).
pub async fn match_hints(store: &Store, h: &EntryHints, cache: &mut FindCache) -> Result<EntryMatch, SyncError> {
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
/// entries changed. Run by `chorusd`'s housekeeping; idempotent.
pub async fn rematch_unmatched(store: &Store) -> Result<u32, SyncError> {
    const PAGE: u32 = 500;
    let (mut after, mut changed, mut cache) = (None, 0, FindCache::default());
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
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locations_point_back_into_the_library() {
        let root = Path::new("/lib");
        let file = Path::new("/lib/Playlists/owner/Moods/Late.m3u8");
        let target = LibPath::existing("Sync/Burial/Untrue/02 Archangel #1.opus").unwrap();
        let m3u = relative_location(Format::M3u8, 3, &target);
        assert_eq!(m3u, "../../../Sync/Burial/Untrue/02 Archangel #1.opus");
        let xspf = relative_location(Format::Xspf, 3, &target);
        assert_eq!(xspf, "../../../Sync/Burial/Untrue/02%20Archangel%20%231.opus");
        for (loc, f) in [(m3u, Format::M3u8), (xspf, Format::Xspf)] {
            assert_eq!(
                library_path_of(&loc, f, file, root).as_deref(),
                Some("Sync/Burial/Untrue/02 Archangel #1.opus")
            );
        }
        assert_eq!(
            library_path_of("../../../Sync/100%25.opus", Format::M3u8, file, root).as_deref(),
            Some("Sync/100%25.opus")
        );
        assert_eq!(library_path_of("https://www.youtube.com/watch?v=x", Format::M3u8, file, root), None);
        assert_eq!(library_path_of("../../../../etc/passwd", Format::M3u8, file, root), None, "outside the library");
        assert_eq!(
            library_path_of("file:///lib/Sync/a%C3%A9.opus", Format::M3u8, file, root).as_deref(),
            Some("Sync/aé.opus")
        );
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

    async fn order(store: &Store, owner: UserId, p: PlaylistId) -> Vec<Option<RecordingId>> {
        store.playlist_entries(owner, p).await.unwrap().iter().map(|e| e.matched.recording()).collect()
    }

    /// The re-match sweep: an entry for a song the library lacks stays unmatched, and matches
    /// once a scan brings the song; a second pass changes nothing.
    #[tokio::test]
    async fn the_sweep_matches_entries_whose_song_arrived() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user("owner", true).await.unwrap();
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
        assert_eq!(rematch_unmatched(&store).await.unwrap(), 0, "nothing to match yet");
        let rec = add_file(&store, &file("Sync/Burial/Untrue/02.opus", "Near Dark", 2, Codec::Opus)).await.0;
        assert_eq!(rematch_unmatched(&store).await.unwrap(), 1);
        assert_eq!(order(&store, owner, p).await, [Some(rec)]);
        assert_eq!(rematch_unmatched(&store).await.unwrap(), 0, "idempotent");
    }

    /// A5's exit test: DB → files → an edit outside chorus → a sync keeps every entry and the
    /// order; then a conflicting edit loses nothing, and a rename moves the files.
    #[tokio::test]
    async fn files_mirror_the_db_and_outside_edits_come_back() {
        let (store, dir) = store().await;
        let root = dir.path();
        let mut r = Vec::new();
        for (i, t) in ["Archangel", "Ghost Hardware", "Raver"].iter().enumerate() {
            r.push(
                add_file(&store, &file(&format!("Sync/{i}.opus"), t, u32::try_from(i).unwrap() + 1, Codec::Opus))
                    .await
                    .0,
            );
        }
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user("owner", true).await.unwrap();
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

        let first = sync_playlist(&store, root, p, &mut cache).await.unwrap();
        assert_eq!((first.written, first.unchanged), (2, 0));
        let m3u = root.join("Playlists/owner/Night bus.m3u8");
        let text = std::fs::read_to_string(&m3u).unwrap();
        assert!(text.contains("\n../../Sync/0.opus\n"), "{text}");
        assert!(root.join("Playlists/owner/Night bus.xspf").exists());
        let again = sync_playlist(&store, root, p, &mut cache).await.unwrap();
        assert_eq!((again.written, again.unchanged), (0, 2), "nothing changed, nothing written");

        // Outside: reverse the order, drop "Ghost Hardware", add a bare line for a library file.
        let (head, mut b) = blocks(&text);
        b.reverse();
        b.retain(|x| !x.contains("Ghost Hardware"));
        b.push("../../Sync/1.opus\n".into());
        std::fs::write(&m3u, format!("{head}{}", b.concat())).unwrap();
        let edited = sync_playlist(&store, root, p, &mut cache).await.unwrap();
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
        let jf = sync_playlist(&store, root, p, &mut cache).await.unwrap();
        assert_eq!((jf.entries_added, jf.entries_removed), (0, 1), "{jf:?}");
        assert_eq!(order(&store, owner, p).await, [Some(r[2]), None, Some(r[0])], "the wish keeps its place");
        let mut tx = store.write().await.unwrap();
        tx.add_playlist_entries(owner, p, Place::End, &[new(EntryMatch::Resolved(r[1]))]).await.unwrap();
        tx.commit().await.unwrap();
        sync_playlist(&store, root, p, &mut cache).await.unwrap();

        // Conflict: chorus adds an entry, and the file (written before that) drops one.
        let text = std::fs::read_to_string(&m3u).unwrap();
        let mut tx = store.write().await.unwrap();
        tx.add_playlist_entries(owner, p, Place::End, &[new(EntryMatch::Resolved(r[0]))]).await.unwrap();
        tx.commit().await.unwrap();
        let (head, mut b) = blocks(&text);
        b.remove(0);
        std::fs::write(&m3u, format!("{head}{}", b.concat())).unwrap();
        let conflict = sync_playlist(&store, root, p, &mut cache).await.unwrap();
        assert_eq!((conflict.conflicts, conflict.entries_removed), (1, 0));
        assert_eq!(order(&store, owner, p).await.len(), 5, "a conflict loses nothing");

        // A rename moves the files; the old ones go.
        let mut tx = store.write().await.unwrap();
        tx.rename_playlist(owner, p, "Night bus 2").await.unwrap();
        tx.commit().await.unwrap();
        let renamed = sync_playlist(&store, root, p, &mut cache).await.unwrap();
        assert_eq!((renamed.written, renamed.removed), (2, 2));
        assert!(!m3u.exists() && root.join("Playlists/owner/Night bus 2.m3u8").exists());
    }
}

#[cfg(test)]
mod location_tests {
    use super::*;

    /// research/12: an unmatched entry's location is re-based for the file it is written to.
    #[test]
    fn stored_locations_are_rebased_per_file() {
        let root = Path::new("/lib");
        let src = Path::new("/lib/Sync/Spotify/M3U/a.m3u8");
        let at = FileAt { format: Format::M3u8, file: src, root };
        let mut e = DocEntry::default();
        e.hints.location = Some("../Tracks/X/Gone.ogg".into());
        assert_eq!(stored_hints(&e, at).location.as_deref(), Some("Sync/Spotify/Tracks/X/Gone.ogg"));
        e.hints.location = Some("../../../../elsewhere/b.ogg".into());
        assert_eq!(stored_hints(&e, at).location.as_deref(), Some("/elsewhere/b.ogg"), "outside: absolute");
        assert_eq!(
            written_location(Format::M3u8, 2, "Sync/Spotify/Tracks/X/Gone.ogg").as_deref(),
            Some("../../Sync/Spotify/Tracks/X/Gone.ogg")
        );
        assert_eq!(
            written_location(Format::Xspf, 2, "/elsewhere/b c.ogg").as_deref(),
            Some("file:///elsewhere/b%20c.ogg")
        );
        assert_eq!(written_location(Format::M3u8, 2, "https://y.t/x").as_deref(), Some("https://y.t/x"));
    }
}
