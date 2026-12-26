//! Tags written as a person asked (docs/design/TAGS-AND-RENAMER.md): first a plan, which is the preview
//! and touches nothing; then exactly that plan, file by file, each logged as it is done; and the way
//! back. A restart finishes the log of what was under way, never the writing.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chorus_domain::id::{LibraryDirId, UserId};
use chorus_domain::library_op::{ItemChange, ItemState, OpKind, OpState};
use chorus_domain::loudness::Level;
use chorus_domain::path::{FileLoc, LibDirs, LibPath};
use chorus_domain::release::PrimaryType;
use chorus_domain::tags::{TagChange, TagField, TagSet};
use chorus_domain::time::UnixMs;
use chorus_store::{
    FileScope, FileSeen, IndexedFile, LibraryTags, NewItem, OpItem, OpRow, Outcome, SongFolder, Store, StoreError,
    printed,
};
use tokio::sync::Mutex;
use tracing::{info, warn};

use super::covers::{Cover, Covers, Shelf};
use super::native::{NativeTags, type_of};
use super::replaced::{self, swapped};
use super::rewrite::{
    Seen, WriteRefusal, copy_path, fingerprint, pictured, put, raw_tags, rewrite_tags, same, writable,
};
use super::said;
use super::table::{Held, MOST_ROWS, held, held_in};
use crate::art::ArtCache;
use crate::hearing::Ears;
use crate::library_writes::permit;
use crate::scans::Scans;
use crate::services::{area, pass};

/// Files a plan may hold: an album or an artist, not a library by accident.
pub const MOST_FILES: usize = 20_000;
/// A preview nobody applied is forgotten.
const KEPT_MS: i64 = 24 * 3600 * 1000;
/// Why a file is never written to, renamed or moved for one of the songs in it.
pub(super) const DIVIDED: &str = "it holds several songs, as its CUE sheet says: chorus leaves such a file as it is";

/// The fields written when nobody names any: what a person sees and corrects. Totals are left out, as
/// the library counts the songs that are here.
pub const USUAL: [TagField; 7] = [
    TagField::Title,
    TagField::Artist,
    TagField::Album,
    TagField::AlbumArtist,
    TagField::TrackNumber,
    TagField::DiscNumber,
    TagField::Date,
];

#[derive(Debug, thiserror::Error)]
pub enum OpError {
    #[error("the library is read-only")]
    ReadOnly,
    #[error("no such change")]
    NotFound,
    #[error("{0}")]
    Refused(String),
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// One change to the files at a time: two would race for the same names.
pub(super) static WRITING: Mutex<()> = Mutex::const_new(());

/// Where a plan's values come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fill {
    /// What the library says of these fields; one it knows nothing of stays as it is.
    Library(Vec<TagField>),
    /// The same, and the album's cover takes the place of the one a file has.
    Replacing(Vec<TagField>),
    /// What a person typed, the same for every file; no value takes the field out.
    Typed(Vec<TagSet>),
    /// What a person typed for each of these files; the others are left out.
    Each(HashMap<i64, Vec<TagSet>>),
}

impl Fill {
    /// The same with the album's cover over the pictures files have; `None`: the cover is not in it.
    pub fn replacing(self) -> Option<Self> {
        match self {
            Self::Library(fields) if fields.contains(&TagField::Cover) => Some(Self::Replacing(fields)),
            _ => None,
        }
    }
}

/// The files of `scopes`, each once.
pub(super) async fn files_of(store: &Store, scopes: &[FileScope], most: usize) -> Result<Vec<IndexedFile>, OpError> {
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    for scope in scopes {
        files.extend(store.files_in(scope.clone()).await?.into_iter().filter(|f| seen.insert(f.file)));
    }
    if files.is_empty() {
        return Err(OpError::Refused("none of these songs has a file here".into()));
    }
    not_too_many(files, most)
}

/// The library's files that `paths` (whole ones) name or have below them, each once.
async fn files_under(store: &Store, paths: &[PathBuf], most: usize) -> Result<Vec<IndexedFile>, OpError> {
    let mut files = store.files_in(FileScope::Everything).await?;
    let mut seen = HashSet::new();
    files.retain(|f| seen.insert(f.file) && paths.iter().any(|p| f.at.abs().starts_with(p)));
    // A mistyped one must not pass unseen among the others.
    if let Some(none) = paths.iter().find(|p| !files.iter().any(|f| f.at.abs().starts_with(p))) {
        return Err(OpError::Refused(format!("the library has no song at {}", none.display())));
    }
    not_too_many(files, most)
}

fn not_too_many(files: Vec<IndexedFile>, most: usize) -> Result<Vec<IndexedFile>, OpError> {
    if files.len() > most {
        return Err(OpError::Refused(format!("{} files at once; at most {most}", files.len())));
    }
    Ok(files)
}

/// Look at the files and say what writing `fill` into them would change. Nothing is written.
pub async fn plan(shelf: Shelf<'_>, user: UserId, scopes: &[FileScope], fill: &Fill) -> Result<OpRow, OpError> {
    plan_for(shelf, user, files_of(shelf.store, scopes, MOST_FILES).await?, fill).await
}

async fn plan_for(shelf: Shelf<'_>, user: UserId, mut files: Vec<IndexedFile>, fill: &Fill) -> Result<OpRow, OpError> {
    let store = shelf.store;
    let all = match fill {
        Fill::Typed(sets) => typed(sets)?,
        Fill::Library(_) | Fill::Replacing(_) | Fill::Each(_) => Vec::new(),
    };
    if let Fill::Each(sets) = fill {
        files.retain(|f| sets.contains_key(&f.file));
        if files.len() != sets.len() {
            return Err(OpError::Refused("one of these files is no longer there: read them again".into()));
        }
    }
    let mut items = Vec::with_capacity(files.len());
    let mut covers = Covers::default();
    for f in files {
        if f.divided {
            items.push(left_alone(&f));
            continue;
        }
        let mut cover = None;
        let wanted = match fill {
            Fill::Library(fields) | Fill::Replacing(fields) => match said(store, f.file).await? {
                Some(t) => {
                    if fields.contains(&TagField::Cover) {
                        cover = covers.of(shelf, t.release).await?;
                    }
                    let picture = cover.iter().map(|c| (TagField::Cover, vec![c.hash.clone()]));
                    from_library(&t, fields).into_iter().chain(picture).collect()
                }
                None => Vec::new(),
            },
            Fill::Typed(_) => all.clone(),
            // Of many typed one by one, the person must know which is wrong.
            Fill::Each(sets) => typed(sets.get(&f.file).map_or(&[], Vec::as_slice))
                .map_err(|e| OpError::Refused(format!("{}: {e}", f.at.path().as_path().display())))?,
        };
        items.push(looked_at(f, wanted, (cover, matches!(fill, Fill::Replacing(_)))).await?);
    }
    keep(store, OpKind::TagWrite, user, None, &items).await
}

/// The typed values as they are written, each field once.
fn typed(sets: &[TagSet]) -> Result<Vec<(TagField, Vec<String>)>, OpError> {
    let mut named = HashSet::new();
    sets.iter()
        .map(|s| {
            if s.field == TagField::Cover {
                return Err(OpError::Refused("a cover is not for typing: it comes from the album".into()));
            }
            if s.field == TagField::ChorusRecording {
                return Err(OpError::Refused("chorus’s own id is not for typing".into()));
            }
            if !named.insert(s.field) {
                return Err(OpError::Refused(format!("{} is given twice", s.field)));
            }
            Ok((s.field, s.field.check(&s.values).map_err(|e| OpError::Refused(e.to_string()))?))
        })
        .collect()
}

/// What the library says, field by field, as a file would hold it.
fn from_library(t: &LibraryTags, fields: &[TagField]) -> Vec<(TagField, Vec<String>)> {
    fields.iter().map(|f| (*f, library_value(t, *f))).filter(|(_, v)| !v.is_empty()).collect()
}

fn library_value(t: &LibraryTags, field: TagField) -> Vec<String> {
    let one = |v: &str| vec![v.to_owned()];
    let maybe = |v: &Option<String>| v.iter().cloned().collect();
    let number = |n: Option<u32>| n.map(|n| n.to_string()).into_iter().collect();
    let mbids = |c: &[chorus_store::CreditName]| c.iter().filter_map(|p| p.mbid().map(str::to_owned)).collect();
    let album = t.loudness.and_then(|l| l.album);
    let raw = match field {
        TagField::Title => one(&t.title),
        TagField::Artist => one(&printed(&t.credit)),
        TagField::Artists => t.credit.iter().map(|p| p.name().to_owned()).collect(),
        TagField::Album => one(&t.album),
        TagField::AlbumArtist => one(&printed(&t.album_credit)),
        TagField::TrackNumber => number(t.track),
        // "Disc 1" of an album with one says nothing.
        TagField::DiscNumber => number(t.disc.filter(|d| *d > 1 || t.disc_total.is_some_and(|n| n > 1))),
        TagField::DiscSubtitle => maybe(&t.disc_title),
        TagField::Media => t.media.map(|m| m.as_str().to_owned()).into_iter().collect(),
        TagField::Label => t.labels.clone(),
        TagField::CatalogNumber => t.catalog_numbers.clone(),
        TagField::Date => t.date.map(|d| d.to_string()).into_iter().collect(),
        TagField::OriginalDate => t.original_date.map(|d| d.to_string()).into_iter().collect(),
        TagField::ReleaseType => t
            .primary_type
            .map(PrimaryType::as_str)
            .into_iter()
            .chain(t.secondary_types.iter().map(|s| s.as_str()))
            .map(str::to_owned)
            .collect(),
        TagField::ReleaseStatus => maybe(&t.status),
        TagField::ReleaseCountry => maybe(&t.country),
        TagField::Barcode => maybe(&t.barcode),
        TagField::Isrc => t.isrcs.clone(),
        TagField::Genre => t.genres.clone(),
        TagField::RecordingMbid => maybe(&t.recording_mbid),
        TagField::ReleaseMbid => maybe(&t.release_mbid),
        TagField::ReleaseGroupMbid => maybe(&t.group_mbid),
        TagField::ArtistMbids => mbids(&t.credit),
        TagField::AlbumArtistMbids => mbids(&t.album_credit),
        TagField::ChorusRecording => one(&t.recording_uuid),
        TagField::TrackGain => t.loudness.map(|l| l.track.gain_tag()).into_iter().collect(),
        TagField::TrackPeak => t.loudness.map(|l| l.track.peak_tag()).into_iter().collect(),
        TagField::AlbumGain => album.map(Level::gain_tag).into_iter().collect(),
        TagField::AlbumPeak => album.map(Level::peak_tag).into_iter().collect(),
        // The library doesn't know, or (the totals) knows only what is here.
        _ => field.role().map(|r| t.named(r).map(str::to_owned).collect()).unwrap_or_default(),
    };
    // A value the field can't take (a hand-typed barcode…) is one the library has nothing for.
    field.check(&raw).unwrap_or_default()
}

/// The file's pictures with `cover` in the place of its front one, which is number `at`; `None`: that is what it has.
fn with_cover(tags: &NativeTags, at: usize, cover: &Cover) -> Option<Vec<String>> {
    let mut held = tags.get(TagField::Cover);
    if [&cover.hash, &cover.from].contains(&&held[at]) {
        return None;
    }
    held[at].clone_from(&cover.hash);
    Some(held)
}

/// A file of several songs, in a plan: told, and not touched.
fn left_alone(f: &IndexedFile) -> NewItem {
    NewItem {
        file: f.file,
        dir: f.dir,
        path: f.at.path().clone(),
        seen: FileSeen { fp: f.fp, tags: None },
        change: ItemChange::Tags { changes: Vec::new() },
        state: ItemState::Refused,
        note: Some(DIVIDED.into()),
    }
}

/// One file of a plan: what its tags hold now next to `wanted`. `cover`: the picture among it, and whether it takes
/// the place of the one the file has.
async fn looked_at(
    f: IndexedFile,
    wanted: Vec<(TagField, Vec<String>)>,
    (cover, over): (Option<Arc<Cover>>, bool),
) -> Result<NewItem, OpError> {
    let path = f.at.abs();
    let read = move || -> Result<(Seen, Vec<TagChange>), WriteRefusal> {
        let raw = raw_tags(&path)?;
        let seen = Seen { fp: fingerprint(&path)?, tags: raw.hash };
        let mut tags =
            NativeTags::read(&path, type_of(&path).map_err(WriteRefusal::Tags)?).map_err(WriteRefusal::Tags)?;
        let (mut changes, mut no_front) = (Vec::new(), false);
        for (field, mut after) in wanted {
            // A picture somebody put into the file is replaced only when that was asked.
            if field == TagField::Cover && pictured(&raw) {
                let Some(cover) = cover.as_deref().filter(|_| over) else { continue };
                let Some(at) = tags.front() else {
                    no_front = true;
                    continue;
                };
                let Some(new) = with_cover(&tags, at, cover) else { continue };
                after = new;
            }
            let before = tags.get(field);
            if !same(field, &before, &after) {
                // Said now rather than half-way through the writing.
                put(&mut tags, field, &after, cover.as_deref()).map_err(WriteRefusal::Tags)?;
                changes.push(TagChange { field, before, after });
            }
        }
        if !changes.is_empty() {
            tags.storable().map_err(WriteRefusal::Tags)?;
            writable(&path)?;
        } else if no_front {
            return Err(WriteRefusal::Tags("it has several pictures, and none of them says it is the front".into()));
        }
        Ok((seen, changes))
    };
    let looked =
        tokio::task::spawn_blocking(read).await.map_err(|e| OpError::Refused(format!("reading failed: {e}")))?;
    let item = |seen, changes, state, note| NewItem {
        file: f.file,
        dir: f.dir,
        path: f.at.path().clone(),
        seen,
        change: ItemChange::Tags { changes },
        state,
        note,
    };
    Ok(match looked {
        Ok((seen, changes)) => {
            let state = if changes.is_empty() { ItemState::Unchanged } else { ItemState::Planned };
            item(FileSeen { fp: seen.fp, tags: Some(seen.tags) }, changes, state, None)
        }
        Err(why) => item(FileSeen { fp: f.fp, tags: None }, Vec::new(), ItemState::Refused, Some(why.to_string())),
    })
}

pub(super) async fn keep(
    store: &Store,
    kind: OpKind,
    user: UserId,
    undoes: Option<i64>,
    items: &[NewItem],
) -> Result<OpRow, OpError> {
    let mut seen = blake3::Hasher::new();
    for i in items {
        seen.update(format!("{i:?}\n").as_bytes());
    }
    let hash = seen.finalize().to_hex();
    let mut tx = store.write().await?;
    let old = UnixMs(tx.now().0 - KEPT_MS);
    let op = tx.plan_library_op((kind, user, undoes), &hash, items, old).await?;
    tx.commit().await?;
    store.library_op_row(op).await?.ok_or(OpError::NotFound)
}

/// Let the plan `uuid` be written, once, if it is still the one whose hash the person saw.
pub(super) async fn begin(store: &Store, kind: OpKind, uuid: &str, plan_hash: &str) -> Result<OpRow, OpError> {
    let op = store.library_op(uuid).await?.filter(|o| o.kind == kind).ok_or(OpError::NotFound)?;
    if permit(store).await?.is_none() {
        return Err(OpError::ReadOnly);
    }
    let mut tx = store.write().await?;
    tx.start_library_op(op.id, plan_hash).await?;
    tx.commit().await?;
    store.library_op_row(op.id).await?.ok_or(OpError::NotFound)
}

/// Write a begun plan, file by file. One that refuses is told in the log and doesn't stop the others.
async fn run(shelf: Shelf<'_>, ears: &Ears, op: &OpRow) -> Result<(), OpError> {
    let store = shelf.store;
    let _one = WRITING.lock().await;
    info!(op = %op.uuid, files = op.counts.planned, "writing tags");
    let (mut dirs, mut covers) = (Dirs::default(), Covers::default());
    for i in files(store, op, ItemState::Planned).await? {
        // A sheet may have come since the plan was made.
        if store.is_divided(i.item.file).await? {
            note(store, op.id, i.seq, &Outcome::Failed(DIVIDED.into())).await?;
            continue;
        }
        let path = dirs.path(store, &i.item).await?;
        let changes = tags_of(&i.item.change);
        // Asked for each file: switching the library to read-only stops a long write.
        let outcome = match (permit(store).await?, i.item.seen.tags) {
            (None, _) => Outcome::Failed("the library was made read-only".into()),
            (_, None) => Outcome::Failed("its tags weren't read".into()),
            (Some(permit), Some(tags)) => {
                let seen = Seen { fp: i.item.seen.fp, tags };
                let cover = cover_in(shelf, &mut covers, (op, i.item.file), changes).await?;
                match replaced::keep(shelf.art, &path, changes).await {
                    Err(why) => Outcome::Failed(why),
                    Ok(()) => match rewrite_tags(&permit, ears, (&path, seen), &op.uuid, changes, cover).await {
                        Ok(now) => Outcome::Done(FileSeen { fp: now.fp, tags: Some(now.tags) }),
                        Err(why) => Outcome::Failed(why.to_string()),
                    },
                }
            }
        };
        note(store, op.id, i.seq, &outcome).await?;
    }
    finish(store, op, OpState::Done).await
}

/// The picture `changes` put into `file`: its album's cover, which may be another one by now; writing then refuses.
/// Taking a write back puts in the one that was there.
async fn cover_in(
    shelf: Shelf<'_>,
    covers: &mut Covers,
    (op, file): (&OpRow, i64),
    changes: &[TagChange],
) -> Result<Option<Arc<Cover>>, OpError> {
    if !changes.iter().any(|c| c.field == TagField::Cover && !c.after.is_empty()) {
        return Ok(None);
    }
    let old = changes.iter().find_map(swapped).filter(|_| op.undoes.is_some()).map(|(_, old)| old);
    if let Some(old) = old
        && let Some(cover) = replaced::kept(shelf.art, old).await
    {
        return Ok(Some(Arc::new(cover)));
    }
    let shown = match said(shelf.store, file).await? {
        Some(t) => covers.of(shelf, t.release).await?,
        None => None,
    };
    Ok(shown.filter(|c| old.is_none_or(|old| c.hash == old)))
}

/// The tags an item changes; a move changes none.
fn tags_of(change: &ItemChange) -> &[TagChange] {
    match change {
        ItemChange::Tags { changes } => changes,
        ItemChange::Move { .. } => &[],
    }
}

/// A change's files in one state.
pub(super) async fn files(store: &Store, op: &OpRow, state: ItemState) -> Result<Vec<OpItem>, StoreError> {
    store.library_op_items(op.id, Some(state), None, u32::MAX).await
}

pub(super) async fn note(store: &Store, op: i64, seq: u32, outcome: &Outcome) -> Result<(), StoreError> {
    let mut tx = store.write().await?;
    tx.library_op_item_done(op, seq, outcome).await?;
    tx.commit().await?;
    Ok(())
}

pub(super) async fn finish(store: &Store, op: &OpRow, state: OpState) -> Result<(), OpError> {
    let mut tx = store.write().await?;
    tx.finish_library_op(op.id, state).await?;
    tx.commit().await?;
    info!(op = %op.uuid, state = state.as_str(), "the change to the files is over");
    Ok(())
}

/// The plan that takes back what `uuid` wrote: every file of it (that an earlier try didn't take back
/// already), or none. Refused when a file was changed since.
/// `only`: some of its files, by their number in it.
pub(super) async fn way_back(store: &Store, user: UserId, uuid: &str, only: Option<&[u32]>) -> Result<OpRow, OpError> {
    let op = store.library_op(uuid).await?.filter(|o| o.kind == OpKind::TagWrite).ok_or(OpError::NotFound)?;
    can_go_back(&op)?;
    let mut items = Vec::new();
    let mut dirs = Dirs::default();
    let mut left = left_to_undo(store, &op).await?;
    if let Some(only) = only {
        left.retain(|i| only.contains(&i.seq));
        if left.is_empty() {
            return Err(OpError::Refused("none of these files has anything left to take back".into()));
        }
    }
    for mut i in left {
        // It may have been moved since.
        if let Some(now) = store.indexed_as(i.item.file).await?.and_then(|(p, _)| LibPath::existing(p).ok()) {
            i.item.path = now;
        }
        if store.is_divided(i.item.file).await? {
            let name = i.item.path.as_path().display();
            return Err(OpError::Refused(format!("{name}: {DIVIDED}; nothing was taken back")));
        }
        let path = dirs.path(store, &i.item).await?;
        items.push(inverse(i, path).await?);
    }
    keep(store, OpKind::TagWrite, user, Some(op.id), &items).await
}

/// The files `op` changed that no undo has given back yet: one that was stopped, or met a file it
/// couldn't write, is finished by the next.
pub(super) async fn left_to_undo(store: &Store, op: &OpRow) -> Result<Vec<OpItem>, OpError> {
    let back = store.library_op_given_back(op.id).await?;
    let done = files(store, op, ItemState::Done).await?;
    let starts: HashSet<(i64, String)> = done.iter().map(|i| (i.item.file, text(&i.item.path))).collect();
    let mut left = Vec::with_capacity(done.len());
    for i in done {
        if !back.contains(&i.item.file) || half_back(store, &i, &starts).await? {
            left.push(i);
        }
    }
    if left.is_empty() {
        return Err(OpError::Refused("this was taken back already".into()));
    }
    Ok(left)
}

fn text(path: &LibPath) -> String {
    path.as_path().to_string_lossy().into_owned()
}

/// Whether a file that went in two moves was only given back the second: it lies where the first, `i`, had put it.
async fn half_back(store: &Store, i: &OpItem, starts: &HashSet<(i64, String)>) -> Result<bool, OpError> {
    let ItemChange::Move { to, into: None, .. } = &i.item.change else { return Ok(false) };
    if !starts.contains(&(i.item.file, to.clone())) {
        return Ok(false);
    }
    Ok(store.indexed_as(i.item.file).await?.is_some_and(|(at, _)| at == *to))
}

/// Whether there is anything to take back.
pub(super) fn can_go_back(op: &OpRow) -> Result<(), OpError> {
    if op.undone_by.is_some() {
        return Err(OpError::Refused("this was taken back already".into()));
    }
    if matches!(op.state, OpState::Planned | OpState::Running) || op.counts.done == 0 {
        return Err(OpError::Refused("there is nothing to take back".into()));
    }
    Ok(())
}

area! {
    /// The tag writes: planned, under way and done.
    TagWrites, tag_writes
}

impl TagWrites<'_> {
    pass! {
        fn library_ops(kind: OpKind, limit: u32) -> Vec<OpRow>;
        fn library_op(uuid: &str) -> Option<OpRow>;
        fn library_op_items(op: i64, state: Option<ItemState>, after: Option<u32>, limit: u32) -> Vec<OpItem>;
        fn library_op_given_back(op: i64) -> HashSet<i64>;
        fn song_folders(under: &str) -> Vec<SongFolder>;
    }

    /// [`plan`].
    ///
    /// # Errors
    /// No files there, or too many.
    pub async fn plan(
        &self,
        art: &ArtCache,
        user: UserId,
        scopes: &[FileScope],
        fill: &Fill,
    ) -> Result<OpRow, OpError> {
        plan(Shelf { store: self.store, art }, user, scopes, fill).await
    }

    /// What the files of `scopes` hold in these fields now.
    ///
    /// # Errors
    /// No files there, or more than fit a table.
    pub async fn held(&self, scopes: &[FileScope], fields: &[TagField]) -> Result<Vec<Held>, OpError> {
        held(self.store, scopes, fields).await
    }

    /// [`Self::plan`] for the files at or below `paths` (whole ones), as a person at the server's shell names them.
    ///
    /// # Errors
    /// The library has nothing at one of them, or too many files.
    pub async fn plan_under(
        &self,
        art: &ArtCache,
        user: UserId,
        paths: &[PathBuf],
        fill: &Fill,
    ) -> Result<OpRow, OpError> {
        let files = files_under(self.store, paths, MOST_FILES).await?;
        plan_for(Shelf { store: self.store, art }, user, files, fill).await
    }

    /// [`Self::held`] for the files at or below `paths`.
    ///
    /// # Errors
    /// As [`Self::plan_under`].
    pub async fn held_under(&self, paths: &[PathBuf], fields: &[TagField]) -> Result<Vec<Held>, OpError> {
        held_in(files_under(self.store, paths, MOST_ROWS).await?, fields).await
    }

    /// Write the plan `uuid` and wait for it, outside the server: `chorusd tags`. Whoever calls scans afterwards.
    ///
    /// # Errors
    /// As [`Scans::write_tags`], and while another change to the files is under way.
    pub async fn write(&self, art: &ArtCache, ears: &Ears, uuid: &str) -> Result<OpRow, OpError> {
        // The server's own lock holds only inside it.
        if !self.store.running_library_ops().await?.is_empty() {
            return Err(OpError::Refused(
                "another change to the files is under way; one that was cut off ends when the server starts again"
                    .into(),
            ));
        }
        let plan = self.store.library_op(uuid).await?.ok_or(OpError::NotFound)?;
        apply(Shelf { store: self.store, art }, ears, uuid, &plan.plan_hash).await
    }

    /// The plan that takes back what `uuid` wrote (`only`: in these of its files), for [`Self::write`].
    ///
    /// # Errors
    /// As [`Scans::take_back_tags`].
    pub async fn plan_back(&self, user: UserId, uuid: &str, only: Option<&[u32]>) -> Result<OpRow, OpError> {
        way_back(self.store, user, uuid, only).await
    }
}

impl Scans {
    /// Write the plan `uuid` in the background, then scan. Returns it as begun.
    ///
    /// # Errors
    /// A read-only library, a plan written already or not the one the person saw.
    pub async fn write_tags(&self, art: &ArtCache, uuid: &str, plan_hash: &str) -> Result<OpRow, OpError> {
        let (store, _) = self.parts();
        let op = begin(store, OpKind::TagWrite, uuid, plan_hash).await?;
        let (this, begun, art) = (self.clone(), op.clone(), art.clone());
        tokio::spawn(async move {
            let (store, ears) = this.parts();
            if let Err(e) = run(Shelf { store, art: &art }, ears, &begun).await {
                warn!(op = %begun.uuid, error = %e, "writing tags ended early");
                if let Err(e) = close(store, &begun).await {
                    warn!(op = %begun.uuid, error = %e, "its log stays open until the next start");
                }
            }
            if this.start().is_err() {
                info!("a scan is running: the next one reads what was written");
            }
        });
        Ok(op)
    }

    /// Take back what `uuid` wrote (`only`: in these of its files), in the background. Returns the change that does.
    ///
    /// # Errors
    /// A file was changed since, or it was taken back already; as [`Self::write_tags`] otherwise.
    pub async fn take_back_tags(
        &self,
        art: &ArtCache,
        user: UserId,
        uuid: &str,
        only: Option<&[u32]>,
    ) -> Result<OpRow, OpError> {
        let plan = way_back(self.parts().0, user, uuid, only).await?;
        self.write_tags(art, &plan.uuid, &plan.plan_hash).await
    }
}

/// [`Scans::write_tags`], waited for.
pub(super) async fn apply(shelf: Shelf<'_>, ears: &Ears, uuid: &str, plan_hash: &str) -> Result<OpRow, OpError> {
    let store = shelf.store;
    let op = begin(store, OpKind::TagWrite, uuid, plan_hash).await?;
    run(shelf, ears, &op).await?;
    store.library_op_row(op.id).await?.ok_or(OpError::NotFound)
}

/// [`Scans::take_back_tags`], waited for.
#[cfg(test)]
pub(super) async fn undo(shelf: Shelf<'_>, ears: &Ears, user: UserId, uuid: &str) -> Result<OpRow, OpError> {
    let plan = way_back(shelf.store, user, uuid, None).await?;
    apply(shelf, ears, &plan.uuid, &plan.plan_hash).await
}

async fn inverse(i: OpItem, path: PathBuf) -> Result<NewItem, OpError> {
    let name = i.item.path.as_path().display().to_string();
    let gone = || OpError::Refused(format!("{name} was changed since: nothing was taken back"));
    let after = i.after.ok_or_else(gone)?;
    let wrote = tags_of(&i.item.change).to_vec();
    let (fp, hash, stands) = tokio::task::spawn_blocking(move || {
        writable(&path)?;
        let (fp, hash) = (fingerprint(&path)?, raw_tags(&path)?.hash);
        // Something else was written since, and may have been taken back, which gives the tags another
        // order: what counts is that these fields still say what was written here.
        let still = || {
            let tags = NativeTags::read(&path, type_of(&path)?)?;
            Ok::<_, String>(wrote.iter().all(|c| same(c.field, &tags.get(c.field), &c.after)))
        };
        let stands = Some(hash) == after.tags || still().map_err(WriteRefusal::Tags)?;
        Ok((fp, hash, stands))
    })
    .await
    .map_err(|e| OpError::Refused(format!("reading failed: {e}")))?
    .map_err(|e: WriteRefusal| OpError::Refused(format!("{name}: {e}")))?;
    if !stands {
        return Err(gone());
    }
    let changes = tags_of(&i.item.change)
        .iter()
        .map(|c| TagChange { field: c.field, before: c.after.clone(), after: c.before.clone() })
        .collect();
    Ok(NewItem {
        seen: FileSeen { fp, tags: Some(hash) },
        change: ItemChange::Tags { changes },
        state: ItemState::Planned,
        note: None,
        ..i.item
    })
}

/// After a start, before anything scans or writes: close the log of what the server was stopped in.
pub async fn recover(store: &Store) -> Result<(), OpError> {
    for id in store.running_library_ops().await? {
        if let Some(op) = store.library_op_row(id).await? {
            warn!(op = %op.uuid, left = op.counts.planned, "the server stopped while it changed files; looking what was done");
            match op.kind {
                OpKind::TagWrite => close(store, &op).await?,
                OpKind::FileMove => super::moves::close(store, &op).await?,
            }
        }
    }
    Ok(())
}

/// End a change that was cut short. A file is either the old one or the new one (the copy takes its
/// name in one step): this finds out which, and removes the copies.
async fn close(store: &Store, op: &OpRow) -> Result<(), OpError> {
    let mut dirs = Dirs::default();
    for i in files(store, op, ItemState::Planned).await? {
        // Its folder may be gone from the settings: that must not keep the server from starting.
        let path = match dirs.path(store, &i.item).await {
            Ok(path) => path,
            Err(OpError::Store(e)) => return Err(e.into()),
            Err(why) => {
                note(store, op.id, i.seq, &Outcome::Failed(why.to_string())).await?;
                continue;
            }
        };
        if permit(store).await?.is_some() {
            let _ = tokio::fs::remove_file(copy_path(&path, &op.uuid)).await;
        }
        let found = tokio::task::spawn_blocking(move || found(&path, &i.item)).await;
        let outcome = found
            .ok()
            .flatten()
            .map_or_else(|| Outcome::Failed("chorus was stopped before this file".into()), Outcome::Done);
        note(store, op.id, i.seq, &outcome).await?;
    }
    finish(store, op, OpState::Stopped).await
}

/// The file as it is now, when it holds what was planned for it.
fn found(path: &Path, item: &NewItem) -> Option<FileSeen> {
    let now = FileSeen { fp: fingerprint(path).ok()?, tags: Some(raw_tags(path).ok()?.hash) };
    if now.tags == item.seen.tags {
        return None;
    }
    let tags = NativeTags::read(path, type_of(path).ok()?).ok()?;
    tags_of(&item.change).iter().all(|c| same(c.field, &tags.get(c.field), &c.after)).then_some(now)
}

/// The library directories' paths, asked once.
#[derive(Debug, Default)]
pub(super) struct Dirs(Option<LibDirs>);

impl Dirs {
    pub(super) async fn path(&mut self, store: &Store, item: &NewItem) -> Result<PathBuf, OpError> {
        self.at(store, item.dir, &item.path).await
    }

    pub(super) async fn at(&mut self, store: &Store, dir: LibraryDirId, path: &LibPath) -> Result<PathBuf, OpError> {
        Ok(self.place(store, dir, path).await?.abs())
    }

    pub(super) async fn place(&mut self, store: &Store, dir: LibraryDirId, path: &LibPath) -> Result<FileLoc, OpError> {
        let dirs = match &mut self.0 {
            Some(d) => d,
            none => none.insert(store.all_lib_dirs().await?),
        };
        dirs.locate(dir, path).ok_or_else(|| OpError::Refused("its library directory is gone".into()))
    }
}
