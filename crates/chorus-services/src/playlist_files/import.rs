//! Import of playlists found in the library, where they are (ROADMAP A5).
//!
//! [`import_dir`] walks a folder for `.jspf`, `.xspf`, `.csv` and `.m3u8`/`.m3u` files and imports each
//! as a playlist of one user's:
//!
//! * **One playlist per name.** Files beside each other with the same stem are one playlist in
//!   several formats (ListenBrainz exports write `x.jspf` and an `x.m3u8` of YouTube links): the
//!   richest is read, JSPF before XSPF before CSV before M3U8.
//! * **Kind.** A file naming where the playlist comes from (a JSPF or XSPF `identifier` that is
//!   an http(s) URL, e.g. `https://listenbrainz.org/playlist/<uuid>`) becomes an `external`
//!   playlist with that `source_uri`; any other a `static` one.
//! * **Folders** follow the file's folders in the library, without a leading `Sync/` and without
//!   folders named for a format (`Spotify/M3U/x.m3u8` → folder `Spotify`) or for the import itself; all
//!   that came from ListenBrainz goes in one folder, without its years and weeks (owner). The web tidies
//!   folders made before by the same rule (`sensible` in `playlistFolders.ts`).
//! * **Idempotent.** The source file is recorded in `playlist_file` (path, blake3, revision):
//!   the same bytes again change nothing. Changed bytes refresh the playlist through the same
//!   edit as an outside edit of a mirror (sync.rs): entries are paired by identity, so a
//!   matched entry keeps its id; if the playlist was also changed in chorus since, only the
//!   file's additions are taken. An external playlist found again at another path (its file
//!   moved) is recognised by `source_uri`, not imported twice.
//! * **A `.nsp` file** is Navidrome's smart playlist: it becomes one here ([`super::rules`]).
//! * Files under `Playlists/` are chorus' own mirrors and are never imported.
//! * **Deleted stays deleted** (owner, session 006): deleting an imported playlist leaves a
//!   tombstone for its source path and `source_uri`; importing skips it until it is restored
//!   (`WriteTx::restore_deleted_import`).
//!
//! * **Links play** [G-317]: an entry the library can't match plays the stream its
//!   location links to ([`super::links`]).
//!
//! Every entry is matched like a mirror edit ([`super::sync::match_entry`]); what doesn't match
//! is kept with its hints, unresolved.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};

use chorus_domain::id::{PlaylistId, UserId};
use chorus_domain::name::looks_hidden;
use chorus_domain::path::Tree;
use chorus_domain::playlist::FileLocation;
use chorus_domain::time::UnixMs;
use chorus_store::{NewEntry, Place, Store, StoreError};

use super::links::{links_of, play_links};
use super::location::{FileAt, stored_hints};
use super::places::Places;
use super::sync::{SyncError, match_entry, read_edit};
use super::{Doc, Format};
use crate::scrobble::resolve::FindCache;

/// What an import did, for the log.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// Playlist files found (before same-name siblings were set aside).
    pub files: u32,
    /// Siblings of a richer file of the same name, not read.
    pub siblings_skipped: u32,
    pub created: u32,
    pub refreshed: u32,
    pub unchanged: u32,
    /// Files that can't be read or didn't parse as their format (logged one by one).
    pub unreadable: u32,
    /// Imports the owner deleted in chorus (tombstoned): not brought back.
    pub deleted: u32,
    /// Entries of created or refreshed playlists, and how many of them matched nothing.
    pub entries: u32,
    pub unresolved: u32,
    /// Entries that now play a link of their playlist (in unchanged playlists too).
    pub linked: u32,
}

impl ImportReport {
    /// Sum two imports (several library directories after one scan).
    pub const fn add(&mut self, o: &Self) {
        self.files += o.files;
        self.siblings_skipped += o.siblings_skipped;
        self.created += o.created;
        self.refreshed += o.refreshed;
        self.unchanged += o.unchanged;
        self.unreadable += o.unreadable;
        self.deleted += o.deleted;
        self.entries += o.entries;
        self.unresolved += o.unresolved;
        self.linked += o.linked;
    }
}

/// What became of one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Imported {
    Created(PlaylistId),
    Refreshed(PlaylistId),
    Unchanged(PlaylistId),
    Unreadable,
    /// The owner deleted this import; it stays deleted until restored.
    Deleted,
}

/// The playlist files under `dir`, of those with one name in a folder the richest. A folder that can't be
/// read (`lost+found`) is left out and logged: it says nothing about the others.
fn files_under(dir: &Path, places: &Places, report: &mut ImportReport) -> Result<Vec<(Format, PathBuf)>, SyncError> {
    // (folder, lower-case stem) → the best file of that name.
    let mut best: BTreeMap<(PathBuf, String), (Format, PathBuf)> = BTreeMap::new();
    // As the scanner: what a tool hides (`.Trash-1000`, `.stversions`) isn't the library's.
    let shown = |e: &walkdir::DirEntry| e.depth() == 0 || !e.file_name().to_str().is_some_and(looks_hidden);
    for e in walkdir::WalkDir::new(dir).sort_by_file_name().into_iter().filter_entry(shown) {
        let e = match e {
            Ok(e) => e,
            Err(e) if e.depth() > 0 => {
                tracing::warn!(error = %e, "a folder can't be read; its playlists are left out");
                continue;
            }
            Err(e) => return Err(SyncError::Io { path: dir.to_owned(), source: e.into() }),
        };
        let p = e.path();
        if !e.file_type().is_file() || places.playlist_folders().any(|f| p.starts_with(f)) {
            continue;
        }
        let Some(format) = Format::of_path(p) else { continue };
        report.files += 1;
        let stem = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        let key = (p.parent().unwrap_or(dir).to_owned(), stem);
        let have = best.get(&key).map(|(have, _)| richness(*have));
        report.siblings_skipped += u32::from(have.is_some());
        if have.is_none_or(|have| have > richness(format)) {
            best.insert(key, (format, p.to_owned()));
        }
    }
    Ok(best.into_values().collect())
}

/// Import every playlist file under `dir` (absolute, inside a library directory) as `owner`'s. A file that
/// can't be read is skipped and logged.
pub async fn import_dir(store: &Store, places: &Places, owner: UserId, dir: &Path) -> Result<ImportReport, SyncError> {
    let mut report = ImportReport::default();
    let files = files_under(dir, places, &mut report)?;
    let mut cache = FindCache::default();
    for (format, path) in files {
        let before = report;
        let done = import_file(store, FileAt { format, file: &path, places }, owner, &mut cache, &mut report).await;
        let done = match done {
            Err(e @ SyncError::Io { .. }) => {
                tracing::warn!(error = %e, "a playlist file can't be read; skipped");
                Imported::Unreadable
            }
            done => done?,
        };
        match done {
            Imported::Created(p) => {
                report.created += 1;
                let linked = link(store, p, format, &path).await?;
                report.linked += linked;
                report.unresolved = report.unresolved.saturating_sub(linked);
            }
            Imported::Refreshed(p) => {
                report.refreshed += 1;
                let linked = link(store, p, format, &path).await?;
                report.linked += linked;
                report.unresolved = report.unresolved.saturating_sub(linked);
            }
            Imported::Unchanged(p) => {
                report.unchanged += 1;
                // Its entries aren't counted in this report.
                report.linked += link(store, p, format, &path).await?;
            }
            Imported::Unreadable => report.unreadable += 1,
            Imported::Deleted => report.deleted += 1,
        }
        tracing::debug!(path = %path.display(), entries = report.entries - before.entries, "playlist imported");
    }
    tracing::info!(?report, dir = %dir.display(), "playlists imported");
    Ok(report)
}

/// What every import of a file does: its dates, and its links for unmatched entries.
async fn link(store: &Store, playlist: PlaylistId, format: Format, path: &Path) -> Result<u32, SyncError> {
    let bytes = tokio::fs::read(path).await.map_err(|source| SyncError::Io { path: path.to_owned(), source })?;
    match super::read(format, &bytes) {
        Some(doc) => {
            date_entries(store, playlist, &doc).await?;
            play_links(store, playlist, &links_of(&doc)).await
        }
        None => Ok(0),
    }
}

/// Entries keep the dates their file gives: an import is not when its songs were added. Where it says only when
/// the list was made, they were in it since then at the latest. Runs on every import, so a playlist imported before
/// gets its dates too. Songs named twice take their dates in order.
pub(super) async fn date_entries(store: &Store, playlist: PlaylistId, doc: &Doc) -> Result<(), SyncError> {
    let mut dates: HashMap<String, VecDeque<Option<UnixMs>>> = HashMap::new();
    for e in &doc.entries {
        if let Some(song) = e.hints.identity().filter(|_| e.added_at.or(doc.made_at).is_some()) {
            dates.entry(song).or_default().push_back(e.added_at);
        }
    }
    if dates.is_empty() && doc.made_at.is_none() {
        return Ok(());
    }
    let place = store.playlist_place(playlist).await?.ok_or(StoreError::NotFound("playlist"))?;
    let mut wrong = Vec::new();
    for e in store.playlist_entries(place.owner, playlist).await? {
        let Some(said) = e.hints.identity().and_then(|song| dates.get_mut(&song)?.pop_front()) else { continue };
        let at = said.or_else(|| doc.made_at.filter(|made| *made < e.added_at));
        wrong.extend(at.filter(|at| *at != e.added_at).map(|at| (e.id, at)));
    }
    let made = store.playlist(place.owner, playlist).await?.created_at;
    let older = doc.made_at.filter(|at| *at < made);
    if !wrong.is_empty() || older.is_some() {
        let mut tx = store.write().await?;
        tx.date_playlist_entries(playlist, &wrong, older).await?;
        tx.commit().await?;
    }
    Ok(())
}

/// Rules say more than the songs they gave; JSPF carries the most of those (MBIDs, the playlist's
/// origin), M3U8 the least; a CSV has at least the ISRCs.
fn richness(f: Format) -> u8 {
    match f {
        Format::Nsp => 0,
        Format::Jspf => 1,
        Format::Xspf => 2,
        Format::Csv => 3,
        Format::M3u8 => 4,
    }
}

/// The playlist folders a file's library folders give (see the module docs).
pub fn folders_of(rel_dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = rel_dir.iter().map(|c| c.to_string_lossy().into_owned()).collect();
    if names.first().is_some_and(|n| n == Tree::Sync.dir()) {
        names.remove(0);
    }
    names.retain(|n| {
        let l = n.to_lowercase();
        Format::of_path(Path::new(&format!("x.{l}"))).is_none() && l != "playlists" && l != "imports"
    });
    if names.first().is_some_and(|n| n.to_lowercase().starts_with("listenbrainz")) {
        return vec!["ListenBrainz".to_owned()];
    }
    names
}

/// The URL a file gives for where the playlist comes from, when it gives one.
fn source_of(doc: &Doc) -> Option<&str> {
    let id = doc.identifier.as_deref()?.trim();
    (id.starts_with("https://") || id.starts_with("http://")).then_some(id)
}

/// Import one file (`at.file` absolute, inside a library directory).
pub async fn import_file(
    store: &Store,
    at: FileAt<'_>,
    owner: UserId,
    cache: &mut FindCache,
    report: &mut ImportReport,
) -> Result<Imported, SyncError> {
    // Its path inside its directory names its playlist folders; it is stored as places.rs says.
    let (_, rel) = at.places.locate(at.file).ok_or_else(|| SyncError::Io {
        path: at.file.to_owned(),
        source: std::io::Error::other("a playlist to import must be inside a library directory"),
    })?;
    let rel = PathBuf::from(rel);
    let location = at.places.stored(at.file);
    let rel_str = location.to_string();
    let bytes = tokio::fs::read(at.file).await.map_err(|source| SyncError::Io { path: at.file.to_owned(), source })?;
    let hash = *blake3::hash(&bytes).as_bytes();
    let known = store.playlist_file_at(&location).await?;
    if let Some(row) = &known
        && row.hash == hash
    {
        return Ok(Imported::Unchanged(row.playlist));
    }
    if at.format == Format::Nsp {
        let done = import_rules(store, at, owner, known.map(|row| row.playlist), &bytes).await?;
        return remember(store, at, &hash, done, report).await;
    }
    let Some(doc) = super::read(at.format, &bytes) else {
        // Any table is a CSV: one that isn't Spotify's is no mistake.
        if at.format != Format::Csv {
            tracing::warn!(path = %rel_str, format = ?at.format, "a playlist file doesn't read as its format; skipped");
        }
        return Ok(Imported::Unreadable);
    };
    let source = source_of(&doc);
    let tombstone = at.places.portable(at.file);
    if known.is_none() && store.import_deleted(owner, &[tombstone.as_str(), source.unwrap_or_default()]).await? {
        return Ok(Imported::Deleted);
    }

    // Known (this path, or this origin at another path): refresh it.
    let again = match (&known, source) {
        (Some(row), _) => Some((row.playlist, Some(row.revision))),
        (None, Some(uri)) => store.playlist_by_source(owner, uri).await?.map(|p| (p, None)),
        (None, None) => None,
    };
    let done = match again {
        // Read from its source, not from a file.
        Some((playlist, _)) if store.playlist_follow(playlist).await?.is_some() => {
            return Ok(Imported::Unchanged(playlist));
        }
        Some((playlist, file_revision)) => {
            refresh(store, at, &doc, playlist, file_revision, cache).await?;
            Imported::Refreshed(playlist)
        }
        None => Imported::Created(create(store, at, owner, &doc, source, &rel, cache).await?),
    };
    remember(store, at, &hash, done, report).await
}

/// Count what the playlist of a file just read holds, and keep which file it came from.
async fn remember(
    store: &Store,
    at: FileAt<'_>,
    hash: &[u8; 32],
    done: Imported,
    report: &mut ImportReport,
) -> Result<Imported, SyncError> {
    if let Imported::Refreshed(p) | Imported::Created(p) = done {
        count_entries(store, p, report).await?;
        record(store, &at.places.stored(at.file), p, at.format, hash).await?;
    }
    Ok(done)
}

/// Bring the playlist a file was imported to up to what the file says now. `file_revision`: the playlist's
/// revision when this very file was last read; none for the same source at another path.
async fn refresh(
    store: &Store,
    at: FileAt<'_>,
    doc: &Doc,
    playlist: PlaylistId,
    file_revision: Option<u64>,
    cache: &mut FindCache,
) -> Result<(), SyncError> {
    let place = store.playlist_place(playlist).await?.ok_or(StoreError::NotFound("playlist"))?;
    // A moved external file is its source's latest word: no conflict.
    let conflict = file_revision.is_some_and(|r| r != place.revision);
    let edit = read_edit(store, at, playlist, doc, conflict, false, cache).await?;
    let mut tx = store.write().await?;
    let r = tx.apply_file_edit(playlist, &edit).await?;
    tx.commit().await?;
    tracing::info!(path = %at.places.stored(at.file), conflict, added = r.added, removed = r.removed, "imported playlist refreshed from its file");
    Ok(())
}

/// A new playlist of `owner` with what the file at `rel` lists, in the folders the file is in.
async fn create(
    store: &Store,
    at: FileAt<'_>,
    owner: UserId,
    doc: &Doc,
    source: Option<&str>,
    rel: &Path,
    cache: &mut FindCache,
) -> Result<PlaylistId, SyncError> {
    let entries = matched(store, doc, at, cache).await?;
    let name = name_of(doc.title.as_deref(), rel);
    let folders = folders_of(rel.parent().unwrap_or(Path::new("")));
    let folder_refs: Vec<&str> = folders.iter().map(String::as_str).collect();
    let mut tx = store.write().await?;
    let folder = tx.ensure_playlist_folders(owner, &folder_refs).await?;
    let playlist = match source {
        Some(uri) => tx.create_external_playlist(owner, folder, &name, uri).await?,
        None => tx.create_playlist(owner, folder, &name).await?,
    };
    tx.add_playlist_entries(owner, playlist, Place::End, &entries).await?;
    tx.commit().await?;
    Ok(playlist)
}

/// A file's songs, each with what this library has for it.
async fn matched(store: &Store, doc: &Doc, at: FileAt<'_>, cache: &mut FindCache) -> Result<Vec<NewEntry>, SyncError> {
    let mut entries = Vec::with_capacity(doc.entries.len());
    for e in &doc.entries {
        entries.push(NewEntry { matched: match_entry(store, e, at, cache).await?, hints: stored_hints(e, at) });
    }
    Ok(entries)
}

/// A `.nsp` file: the smart playlist it makes, or the one it made (`known`) with its new rules.
async fn import_rules(
    store: &Store,
    at: FileAt<'_>,
    owner: UserId,
    known: Option<PlaylistId>,
    bytes: &[u8],
) -> Result<Imported, SyncError> {
    let Some(said) = super::rules::read(at.file, bytes) else { return Ok(Imported::Unreadable) };
    if let Some(playlist) = known {
        super::rules::refresh(store, playlist, said).await?;
        return Ok(Imported::Refreshed(playlist));
    }
    if store.import_deleted(owner, &[at.places.portable(at.file).as_str()]).await? {
        return Ok(Imported::Deleted);
    }
    let rel = at.places.locate(at.file).map(|(_, rel)| PathBuf::from(rel)).unwrap_or_default();
    let folders = folders_of(rel.parent().unwrap_or(Path::new("")));
    let folders: Vec<&str> = folders.iter().map(String::as_str).collect();
    Ok(Imported::Created(super::rules::create(store, owner, &folders, &rel, said).await?))
}

/// A playlist's name: what its file says, else the file's own.
pub(super) fn name_of(said: Option<&str>, file: &Path) -> String {
    said.map(str::trim)
        .filter(|t| !t.is_empty())
        .map_or_else(|| file.file_stem().unwrap_or_default().to_string_lossy().into_owned(), str::to_owned)
        .replace('/', "∕")
}

async fn count_entries(store: &Store, playlist: PlaylistId, report: &mut ImportReport) -> Result<(), SyncError> {
    let place = store.playlist_place(playlist).await?.ok_or(StoreError::NotFound("playlist"))?;
    let entries = store.playlist_entries(place.owner, playlist).await?;
    report.entries += u32::try_from(entries.len()).unwrap_or(u32::MAX);
    report.unresolved +=
        u32::try_from(entries.iter().filter(|e| e.matched.recording().is_none()).count()).unwrap_or(u32::MAX);
    Ok(())
}

/// Note the source file at the playlist's current revision.
async fn record(
    store: &Store,
    rel: &FileLocation,
    playlist: PlaylistId,
    format: Format,
    hash: &[u8; 32],
) -> Result<(), SyncError> {
    let place = store.playlist_place(playlist).await?.ok_or(StoreError::NotFound("playlist"))?;
    let mut tx = store.write().await?;
    tx.record_playlist_file(rel, playlist, format, hash, place.revision).await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playlist_files::sync::sync_all;
    use chorus_domain::audio::Codec;
    use chorus_domain::id::Mbid;
    use chorus_domain::playlist::PlaylistKind;
    use chorus_store::testutil::{add_file, file, store};

    const MBID_A: &str = "3a3b1d4e-5f60-4a7b-8c9d-0e1f2a3b4c5d";
    const MBID_B: &str = "4a3b1d4e-5f60-4a7b-8c9d-0e1f2a3b4c5d";
    const LB_URL: &str = "https://listenbrainz.org/playlist/32eb8dad-da2e-4f70-bddf-be573556ae6c";

    fn jspf(tracks: &[(&str, &str)]) -> String {
        let t: Vec<String> = tracks
            .iter()
            .map(|(title, mbid)| {
                format!(
                    r#"{{"title":"{title}","creator":"Burial","identifier":["https://musicbrainz.org/recording/{mbid}"]}}"#
                )
            })
            .collect();
        format!(
            r#"{{"playlist":{{"title":"Weekly Jams for owner, week of 2026-06-22 Mon","identifier":"{LB_URL}","track":[{}]}}}}"#,
            t.join(",")
        )
    }

    /// One folder or file that can't be read used to stop the import of every playlist, and an old version
    /// in a hidden folder came in as a playlist of its own.
    #[tokio::test]
    async fn what_cannot_be_read_or_is_hidden_is_left_out() {
        use std::os::unix::fs::PermissionsExt;
        let (store, dir) = store().await;
        let root = dir.path();
        let places = Places::load(&store, None).await.unwrap().unwrap();
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        for at in ["Lists/open.m3u8", "Lists/shut.m3u8", "a-closed/in.m3u8", ".Trash-1000/files/old.m3u8"] {
            let at = root.join(at);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, "#EXTM3U\n#EXTINF:1,Burial - Archangel\nx.opus\n").unwrap();
        }
        let mode = |at: &str, mode| {
            std::fs::set_permissions(root.join(at), std::fs::Permissions::from_mode(mode)).unwrap();
        };
        mode("Lists/shut.m3u8", 0);
        mode("a-closed", 0);
        let shut = std::fs::read_dir(root.join("a-closed")).is_err(); // not for root
        let done = import_dir(&store, &places, owner, root).await;
        mode("a-closed", 0o755);
        let done = done.unwrap();
        if shut {
            assert_eq!((done.files, done.created, done.unreadable), (2, 1, 1));
        } else {
            assert_eq!((done.files, done.created), (3, 3));
        }
    }

    #[test]
    fn folders_drop_sync_and_format_names() {
        assert_eq!(folders_of(Path::new("Sync/Spotify/M3U")), ["Spotify"]);
        assert_eq!(folders_of(Path::new("ListenBrainz_recommendations/2026/W26")), ["ListenBrainz"]);
        assert_eq!(folders_of(Path::new("Imports/Spotify")), ["Spotify"]);
        assert_eq!(folders_of(Path::new("Trips/2024")), ["Trips", "2024"], "somebody's own years stay");
        assert_eq!(folders_of(Path::new("")), Vec::<String>::new());
    }

    /// The owner's ListenBrainz exports: a JSPF with a YouTube M3U8 beside it becomes one
    /// external playlist; importing again changes nothing; a changed file refreshes it, keeping
    /// the ids of entries still there; the same playlist moved elsewhere is not imported twice.
    #[tokio::test]
    async fn listenbrainz_exports_import_once_and_refresh() {
        let (store, dir) = store().await;
        let root = dir.path();
        let places = Places::load(&store, None).await.unwrap().unwrap();
        let mut f = file("Sync/Burial/01.opus", "Archangel", 1, Codec::Opus);
        f.tags.recording_mbid = Some(Mbid::parse(MBID_A).unwrap());
        let (archangel, _) = add_file(&store, &f).await;
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();

        let week = root.join("Sync/ListenBrainz_recommendations/2026/W26");
        std::fs::create_dir_all(&week).unwrap();
        let lb = week.join("weekly-jams.jspf");
        std::fs::write(&lb, jspf(&[("Archangel", MBID_A), ("Not Here", MBID_B)])).unwrap();
        std::fs::write(week.join("weekly-jams.m3u8"), "#EXTM3U\nhttps://www.youtube.com/watch?v=x\n").unwrap();
        std::fs::write(week.join("weekly-jams.notes.json"), "{}").unwrap();

        let first = import_dir(&store, &places, owner, &root.join("Sync")).await.unwrap();
        assert_eq!((first.files, first.siblings_skipped, first.created), (2, 1, 1));
        assert_eq!((first.entries, first.unresolved), (2, 1));
        let lists = store.playlists(owner).await.unwrap();
        assert_eq!(lists.len(), 1);
        let p = &lists[0];
        assert_eq!(
            (p.kind, p.name.as_str()),
            (PlaylistKind::External, "Weekly Jams for owner, week of 2026-06-22 Mon")
        );
        let folders: Vec<_> = store.playlist_folders(owner).await.unwrap().into_iter().map(|f| f.name).collect();
        assert_eq!(folders, ["ListenBrainz"]);
        let entries = store.playlist_entries(owner, p.id).await.unwrap();
        assert_eq!(entries[0].matched.recording(), Some(archangel), "matched by MBID");
        assert_eq!(entries[1].hints.title.as_deref(), Some("Not Here"), "an unmatched entry is kept");

        let again = import_dir(&store, &places, owner, &root.join("Sync")).await.unwrap();
        assert_eq!((again.created, again.unchanged), (0, 1));

        // ListenBrainz rewrote the list: one entry gone, one new.
        std::fs::write(&lb, jspf(&[("Archangel", MBID_A), ("Brand New", "5a3b1d4e-5f60-4a7b-8c9d-0e1f2a3b4c5d")]))
            .unwrap();
        let refreshed = import_dir(&store, &places, owner, &root.join("Sync")).await.unwrap();
        assert_eq!(refreshed.refreshed, 1);
        let now = store.playlist_entries(owner, p.id).await.unwrap();
        let titles: Vec<_> = now.iter().map(|e| e.hints.title.clone().unwrap()).collect();
        assert_eq!(titles, ["Archangel", "Brand New"]);
        assert_eq!(now[0].uid, entries[0].uid, "an entry still there keeps its id");

        // The same list moved to another folder: recognised by its origin.
        let moved = root.join("Sync/Elsewhere/weekly-jams.jspf");
        std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
        std::fs::rename(&lb, &moved).unwrap();
        // (its YouTube sibling goes with it: left alone, it would be a playlist of its own)
        std::fs::rename(week.join("weekly-jams.m3u8"), moved.with_extension("m3u8")).unwrap();
        let after_move = import_dir(&store, &places, owner, &root.join("Sync")).await.unwrap();
        assert_eq!((after_move.created, after_move.refreshed), (0, 1));
        assert_eq!(store.playlists(owner).await.unwrap().len(), 1);
        assert_eq!(store.playlist_entries(owner, p.id).await.unwrap().len(), 2, "nothing doubled");

        // Its mirrors carry the origin, and are never imported back.
        sync_all(&store, &places, &crate::library_writes::LibraryWrite::for_tests()).await.unwrap();
        let mirror = std::fs::read_to_string(
            root.join("Playlists/owner/ListenBrainz").join("Weekly Jams for owner, week of 2026-06-22 Mon.xspf"),
        )
        .unwrap();
        assert!(mirror.contains(LB_URL), "{mirror}");
        let whole = import_dir(&store, &places, owner, root).await.unwrap();
        assert_eq!(whole.created, 0, "{whole:?}");

        // Deleted in chorus: importing again doesn't bring it back, until it is restored.
        let mut tx = store.write().await.unwrap();
        tx.delete_playlist(owner, p.id).await.unwrap();
        tx.commit().await.unwrap();
        let gone = import_dir(&store, &places, owner, &root.join("Sync")).await.unwrap();
        assert_eq!((gone.created, gone.deleted), (0, 1), "{gone:?}");
        let deleted = store.deleted_imports(owner).await.unwrap();
        let sources: Vec<_> = deleted.iter().map(|d| d.source.as_str()).collect();
        let elsewhere = places.portable(&root.join("Sync/Elsewhere/weekly-jams.jspf"));
        assert!(elsewhere.starts_with("chorus-dir:"), "public ids only: {elsewhere}");
        assert!(sources.contains(&LB_URL) && sources.contains(&elsewhere.as_str()), "{sources:?}");
        assert!(sources.iter().all(|s| !s.contains("/Playlists/")), "mirrors are not sources: {sources:?}");
        let mut tx = store.write().await.unwrap();
        for s in &sources {
            assert!(tx.restore_deleted_import(owner, s).await.unwrap());
        }
        tx.commit().await.unwrap();
        let back = import_dir(&store, &places, owner, &root.join("Sync")).await.unwrap();
        assert_eq!(back.created, 1, "{back:?}");
    }

    /// [G-317]: an unmatched song plays the link its file gives, the library's own song stays
    /// itself; a playlist imported before its file had links gets them on the next import.
    #[tokio::test]
    async fn an_unmatched_song_plays_the_link_in_its_file() {
        let (store, dir) = store().await;
        let root = dir.path();
        let places = Places::load(&store, None).await.unwrap().unwrap();
        let mut f = file("Sync/Burial/01.opus", "Archangel", 1, Codec::Opus);
        f.tags.recording_mbid = Some(Mbid::parse(MBID_A).unwrap());
        let (archangel, _) = add_file(&store, &f).await;
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        let week = root.join("Sync/LB");
        std::fs::create_dir_all(&week).unwrap();
        std::fs::write(week.join("jams.jspf"), jspf(&[("Archangel", MBID_A), ("Not Here", MBID_B)])).unwrap();
        let before = import_dir(&store, &places, owner, &week).await.unwrap();
        assert_eq!((before.created, before.unresolved, before.linked), (1, 1, 0));

        let linked = jspf(&[("Archangel", MBID_A), ("Not Here", MBID_B)])
            .replace(r#""creator":"Burial","#, r#""creator":"Burial","location":["https://youtu.be/bbbbbbbbbbb"],"#);
        std::fs::write(week.join("jams.jspf"), linked).unwrap();
        let after = import_dir(&store, &places, owner, &week).await.unwrap();
        assert_eq!((after.refreshed, after.linked, after.unresolved), (1, 1, 0));
        let p = store.playlists(owner).await.unwrap()[0].id;
        let entries = store.playlist_entries(owner, p).await.unwrap();
        assert_eq!(entries[0].matched.recording(), Some(archangel));
        let streamed = entries[1].matched.recording().expect("plays its link");
        let stream = "youtube:bbbbbbbbbbb".parse().unwrap();
        assert_eq!(store.recording_of_stream(&stream).await.unwrap(), Some(streamed));
        assert!(store.playable_tracks(&[streamed]).await.unwrap().contains_key(&streamed));
        assert_eq!(import_dir(&store, &places, owner, &week).await.unwrap().linked, 0, "idempotent");
    }

    /// The owner's Spotify playlists: M3U8 lines relative to the file, into `../Tracks/`.
    #[tokio::test]
    async fn m3u8_paths_match_library_files() {
        let (store, dir) = store().await;
        let root = dir.path();
        let places = Places::load(&store, None).await.unwrap().unwrap();
        let (raver, _) =
            add_file(&store, &file("Sync/Spotify/Tracks/Burial/Raver.ogg", "Raver", 3, Codec::Vorbis)).await;
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        let m3u = root.join("Sync/Spotify/M3U");
        std::fs::create_dir_all(&m3u).unwrap();
        std::fs::write(
            m3u.join("Filtered top.m3u8"),
            "#EXTM3U\n#EXTINF:240, 1. Burial - Raver\n../Tracks/Burial/RAVER.ogg\n#EXTINF:100, 2. Nobody - Nothing\n../Tracks/Nobody/Nothing.ogg\n",
        )
        .unwrap();
        let r = import_dir(&store, &places, owner, &root.join("Sync/Spotify")).await.unwrap();
        assert_eq!((r.created, r.entries, r.unresolved), (1, 2, 1));
        let p = &store.playlists(owner).await.unwrap()[0];
        assert_eq!((p.kind, p.name.as_str()), (PlaylistKind::Static, "Filtered top"));
        let entries = store.playlist_entries(owner, p.id).await.unwrap();
        assert_eq!(entries[0].matched.recording(), Some(raver), "the path matches without case (a FAT-made list)");
        assert_eq!(entries[1].hints.artist.as_deref(), Some("Nobody"), "the line's number is not the artist's");
        let dir_uid = store.library_dirs().await.unwrap()[0].uid;
        assert_eq!(
            entries[1].hints.location,
            Some(format!("chorus-dir:{dir_uid}/Sync/Spotify/Tracks/Nobody/Nothing.ogg"))
        );
        let folders: Vec<_> = store.playlist_folders(owner).await.unwrap().into_iter().map(|f| f.name).collect();
        assert_eq!(folders, ["Spotify"]);
    }

    /// Two playlists with one name in one folder (or names differing in case) get their own files.
    #[tokio::test]
    async fn same_named_playlists_get_their_own_files() {
        let (store, dir) = store().await;
        let root = dir.path();
        let places = Places::load(&store, None).await.unwrap().unwrap();
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let a = tx.create_playlist(owner, None, "Mix").await.unwrap();
        let b = tx.create_playlist(owner, None, "mix").await.unwrap();
        tx.commit().await.unwrap();
        let r = sync_all(&store, &places, &crate::library_writes::LibraryWrite::for_tests()).await.unwrap();
        assert_eq!(r.written, 4);
        let again = sync_all(&store, &places, &crate::library_writes::LibraryWrite::for_tests()).await.unwrap();
        assert_eq!((again.written, again.unchanged), (0, 4), "no ping-pong between the two");
        let paths = |p| {
            let store = &store;
            async move {
                store
                    .playlist_files(p)
                    .await
                    .unwrap()
                    .into_iter()
                    .map(|f| f.location.path().to_owned())
                    .collect::<Vec<_>>()
            }
        };
        let (pa, pb) = (paths(a).await, paths(b).await);
        assert_eq!(pa, ["owner/Mix.m3u8", "owner/Mix.xspf"]);
        assert!(pb.iter().all(|x| x.starts_with("owner/mix (") && !pa.contains(x)), "{pb:?}");
        assert_eq!(std::fs::read_dir(root.join("Playlists/owner")).unwrap().count(), 4);
    }

    /// A Spotify export [G-174]: what is here plays, by ISRC however it is written; the rest is kept as it was named.
    #[tokio::test]
    async fn a_spotify_export_becomes_a_playlist() {
        let (store, dir) = store().await;
        let places = Places::load(&store, None).await.unwrap().unwrap();
        let mut raver = file("Burial/Raver.ogg", "Raver", 3, Codec::Vorbis);
        raver.tags.isrcs = vec![chorus_domain::id::Isrc::parse("GBAYE0601498").unwrap()];
        add_file(&store, &raver).await;
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        let exports = dir.path().join("Spotify/CSV");
        std::fs::create_dir_all(&exports).unwrap();
        let rows = "Track URI,Track Name,Artist Name(s),Album Name,Duration (ms),ISRC,Added At\n\
            spotify:track:4uLU6hMCjMI75M1A2tKUQC,Raver - 2019 Edit,Somebody,X,1000,GBAYE0601498,2021-03-04T05:06:07Z\n\
            spotify:track:4uLU6hMCjMI75M1A2tKUQD,Elsewhere,One;Two,Y,2000,,2022-03-04T05:06:07Z\n";
        std::fs::write(exports.join("night_drive.csv"), rows).unwrap();
        std::fs::write(exports.join("costs.csv"), "date,amount\n2024-01-01,3\n").unwrap();

        let r = import_dir(&store, &places, owner, dir.path()).await.unwrap();
        assert_eq!((r.created, r.unreadable, r.entries, r.unresolved), (1, 1, 2, 1), "{r:?}");
        let p = store.all_playlist_ids().await.unwrap()[0];
        let place = store.playlist_place(p).await.unwrap().unwrap();
        assert_eq!((place.name.as_str(), place.folders.as_slice()), ("night_drive", &["Spotify".to_owned()][..]));
        let entries = store.playlist_entries(owner, p).await.unwrap();
        assert!(entries[0].matched.recording().is_some(), "{entries:?}");
        assert_eq!(entries[1].hints.artist.as_deref(), Some("One, Two"));
        assert_eq!(entries[1].added_at, UnixMs(1_646_370_367_000));
        let made = store.playlists(owner).await.unwrap()[0].created_at;
        assert_eq!(made, UnixMs(1_614_834_367_000), "as old as its oldest song, not as its import");
        assert_eq!(import_dir(&store, &places, owner, dir.path()).await.unwrap().unchanged, 1);
    }

    /// A list that says only when it was made is from then, with or without songs, and one ListenBrainz made is
    /// from the week in its name: not from the day they were imported.
    #[tokio::test]
    async fn an_import_is_as_old_as_its_file_says() {
        let (store, dir) = store().await;
        let places = Places::load(&store, None).await.unwrap().unwrap();
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        let exports = dir.path().join("Exports");
        std::fs::create_dir_all(&exports).unwrap();
        let old = r#"{"title":"Raver","creator":"Burial","extension":{"x":{"added_at":"1970-01-01T00:00:00Z"}}}"#;
        for (file, about, track) in [
            ("songs", r#""title":"Songs","date":"2025-03""#, old),
            ("empty", r#""title":"Empty","date":"2025-03""#, ""),
            (
                "week",
                r#""title":"Weekly Jams for owner, week of 2026-06-22 Mon","identifier":"https://listenbrainz.org/playlist/32eb8dad-da2e-4f70-bddf-be573556ae6c""#,
                old,
            ),
        ] {
            let text = format!(r#"{{"playlist":{{{about},"track":[{track}]}}}}"#);
            std::fs::write(exports.join(file).with_extension("jspf"), text).unwrap();
        }
        assert_eq!(import_dir(&store, &places, owner, dir.path()).await.unwrap().created, 3);
        assert_eq!(import_dir(&store, &places, owner, dir.path()).await.unwrap().unchanged, 3);
        let mut dates: Vec<_> = store
            .playlists(owner)
            .await
            .unwrap()
            .into_iter()
            .map(|p| (p.name, p.created_at.date(), p.last_added_at.map(UnixMs::date)))
            .collect();
        dates.sort();
        let march = "2025-03-01".to_owned();
        let week = "2026-06-22".to_owned();
        assert_eq!(
            dates,
            [
                ("Empty".to_owned(), march.clone(), None),
                ("Songs".to_owned(), march.clone(), Some(march)),
                ("Weekly Jams for owner, week of 2026-06-22 Mon".to_owned(), week.clone(), Some(week)),
            ]
        );
    }

    /// A Navidrome smart playlist becomes one here, follows its file, and stays deleted.
    #[tokio::test]
    async fn an_nsp_file_makes_a_smart_playlist() {
        let (store, dir) = store().await;
        let root = dir.path();
        let places = Places::load(&store, None).await.unwrap().unwrap();
        add_file(&store, &file("Burial/Raver.ogg", "Raver", 3, Codec::Vorbis)).await;
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        let moods = root.join("Sync/Moods");
        std::fs::create_dir_all(&moods).unwrap();
        let nsp = moods.join("burial.nsp");
        std::fs::write(&nsp, r#"{"name": "By Burial", "all": [{"is": {"artist": "burial"}}]}"#).unwrap();
        std::fs::write(moods.join("odd.nsp"), r#"{"all": [{"is": {"bpm": 120}}]}"#).unwrap();

        let r = import_dir(&store, &places, owner, root).await.unwrap();
        assert_eq!((r.created, r.unreadable, r.entries), (1, 1, 1), "{r:?}");
        let p = store.all_playlist_ids().await.unwrap()[0];
        assert_eq!(store.playlist_place(p).await.unwrap().unwrap().name, "By Burial");
        assert_eq!(import_dir(&store, &places, owner, root).await.unwrap().unchanged, 1);

        std::fs::write(&nsp, r#"{"all": [{"is": {"artist": "nobody"}}]}"#).unwrap();
        let r = import_dir(&store, &places, owner, root).await.unwrap();
        assert_eq!((r.refreshed, r.entries), (1, 0), "{r:?}");
        assert_eq!(store.playlist_entries(owner, p).await.unwrap().len(), 0);

        let mut tx = store.write().await.unwrap();
        tx.delete_playlist(owner, p).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(import_dir(&store, &places, owner, root).await.unwrap().deleted, 1);
    }
}
