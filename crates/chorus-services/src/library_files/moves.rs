//! Files put where the person's rules say they belong (docs/design/TAGS-AND-RENAMER.md §Moves): first
//! a plan, which is the preview and touches nothing; then exactly that plan, file by file, each logged
//! as it is done; and the way back. Nothing is ever written over, no name gets a `(2)`: a file whose
//! place is taken stays, and says why. It runs in the scans' slot, so no scan reads a half-moved
//! library.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use chorus_domain::id::{LibraryDirId, UserId};
use chorus_domain::library_file::LibraryFile;
use chorus_domain::library_op::{Beside, ItemChange, ItemState, OpKind, OpState};
use chorus_domain::naming::Facts;
use chorus_domain::path::LibPath;
use chorus_domain::path_rules::{PathRules, Traits, Verdict, folded};
use chorus_domain::release::SecondaryType;
use chorus_store::{FileScope, FileSeen, IndexedFile, KnownPath, NewItem, OpItem, OpRow, Outcome, Store, printed};
use tracing::{info, warn};

use super::ops::{Dirs, OpError, WRITING, begin, can_go_back, files, finish, keep, note};
use super::rewrite::{copy_path, fingerprint};
use crate::library_writes::{LibraryWrite, permit, sync_dir_of};
use crate::playlist_files::sync::{SyncError, sync_configured};
use crate::scans::Scans;
use crate::services::{area, pass};

/// Files a plan may hold.
pub const MOST_FILES: usize = 200_000;
/// The longest name most file systems take, in bytes.
const MOST_BYTES: usize = 255;
/// Pictures, rip logs and booklets, which go with an album's folder.
const FOLDER_FILES: [&str; 11] = ["jpg", "jpeg", "png", "webp", "gif", "bmp", "log", "nfo", "pdf", "accurip", "md5"];

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The folder a path lies in; the library directory itself is "".
fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(f, _)| f)
}

fn name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, n)| n)
}

/// `name` in `folder`.
fn within(folder: &str, name: &str) -> String {
    if folder.is_empty() { name.to_owned() } else { format!("{folder}/{name}") }
}

/// A file being planned.
#[derive(Debug)]
struct Draft {
    f: IndexedFile,
    path: String,
    /// Where it goes; none: it stays.
    to: Option<String>,
    refused: Option<String>,
    beside: Vec<Beside>,
}

impl Draft {
    fn goes(&self) -> Option<&str> {
        self.to.as_deref().filter(|_| self.refused.is_none())
    }
}

/// Look at the files of `scopes` (none: the whole library) and say where `rules` put them. Nothing is
/// moved.
pub async fn plan(store: &Store, user: UserId, scopes: &[FileScope], rules: &PathRules) -> Result<OpRow, OpError> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let all = [FileScope::Everything];
    for scope in if scopes.is_empty() { &all[..] } else { scopes } {
        found.extend(store.files_in(*scope).await?.into_iter().filter(|f| seen.insert(f.file)));
    }
    if found.is_empty() {
        return Err(OpError::Refused("none of these songs has a file here".into()));
    }
    if found.len() > MOST_FILES {
        return Err(OpError::Refused(format!("{} files at once; at most {MOST_FILES}", found.len())));
    }
    let mut drafts = Vec::with_capacity(found.len());
    for f in found {
        drafts.push(placed(store, f, rules).await?);
    }
    let known = store.known_paths().await?;
    let drafts = tokio::task::spawn_blocking(move || settle(drafts, &known))
        .await
        .map_err(|e| OpError::Refused(format!("looking at the files failed: {e}")))?;
    let items: Vec<NewItem> = drafts.into_iter().map(item).collect();
    keep(store, OpKind::FileMove, user, None, &items).await
}

fn item(d: Draft) -> NewItem {
    let state = match (&d.refused, &d.to) {
        (Some(_), _) => ItemState::Refused,
        (None, Some(_)) => ItemState::Planned,
        (None, None) => ItemState::Unchanged,
    };
    NewItem {
        file: d.f.file,
        dir: d.f.dir,
        path: d.f.at.path().clone(),
        seen: FileSeen { fp: d.f.fp, tags: None },
        change: ItemChange::Move { to: d.to.unwrap_or(d.path), beside: d.beside },
        state,
        note: d.refused,
    }
}

/// Where the rules put one file, by what the library says of its song.
async fn placed(store: &Store, f: IndexedFile, rules: &PathRules) -> Result<Draft, OpError> {
    let at = f.at.path().clone();
    let path = text(at.as_path());
    let ending = at.as_path().extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let codec = Some(ending.to_lowercase()).filter(|e| !e.is_empty());
    let draft = |to: Option<String>, refused: Option<String>| Draft {
        f: f.clone(),
        path: path.clone(),
        to: to.filter(|t| *t != path),
        refused,
        beside: Vec::new(),
    };
    if at.as_path().to_str().is_none() {
        return Ok(draft(None, Some("its name isn't valid text".into())));
    }
    if rules.stays_by_path(at.root_dir(), codec.as_deref(), &path) {
        return Ok(draft(None, None));
    }
    let Some(t) = store.library_tags(f.file).await? else {
        return Ok(draft(None, Some("the library has no song for it".into())));
    };
    let composer = store.first_composer(f.file).await?;
    let soundtrack = t.secondary_types.contains(&SecondaryType::Soundtrack);
    let filed_under = composer
        .as_deref()
        .filter(|_| soundtrack)
        .or_else(|| t.album_credit.first().map(chorus_store::CreditName::name));
    let (artist, album_artist) = (printed(&t.credit), printed(&t.album_credit));
    let kind = t.primary_type.map(|p| {
        let mut said = p.as_str().to_owned();
        if said == "ep" {
            "EP".to_owned()
        } else {
            said.replace_range(..1, &said[..1].to_uppercase());
            said
        }
    });
    let year = |d: Option<chorus_domain::release::PartialDate>| d.and_then(|d| u32::try_from(d.year()).ok());
    let facts = Facts {
        source: at.root_dir().unwrap_or_default(),
        album_artist: &album_artist,
        artist: &artist,
        album: &t.album,
        title: &t.title,
        year: year(t.date),
        disc: t.disc,
        discs: t.disc_total,
        track: t.track,
        genre: t.genres.first().map(String::as_str),
        root: at.root_dir(),
        filed_under,
        composer: composer.as_deref(),
        original_year: year(t.original_date),
        kind: kind.as_deref(),
        disc_title: t.disc_title.as_deref(),
        media: t.media.map(chorus_domain::release::MediumFormat::as_str),
        codec: codec.as_deref(),
    };
    let traits = Traits { path: &path, primary: t.primary_type, secondary: &t.secondary_types, discs: t.disc_total };
    Ok(match rules.verdict(&facts, &traits) {
        Verdict::Stay => draft(None, None),
        Verdict::Missing(field) => draft(None, Some(format!("the library doesn't know its {field}"))),
        Verdict::Go(place) => {
            let to = place.display(&ending);
            if to.split('/').any(|part| part.len() > MOST_BYTES) {
                draft(None, Some("a name would be longer than the disk takes".into()))
            } else {
                draft(Some(to), None)
            }
        }
    })
}

/// What lies in a folder on disk.
#[derive(Debug, Default)]
struct Folder {
    names: Vec<String>,
    /// What its `.cue` files say, which name the audio files they cut.
    cues: String,
}

/// The folders looked at, by their absolute path.
#[derive(Debug, Default)]
struct Folders(HashMap<PathBuf, Folder>);

impl Folders {
    fn get(&mut self, dir: &Path) -> &Folder {
        self.0.entry(dir.to_owned()).or_insert_with(|| {
            let mut out = Folder::default();
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if !e.file_type().is_ok_and(|t| t.is_file()) {
                    continue;
                }
                let Ok(name) = e.file_name().into_string() else { continue };
                if ending(&name).eq_ignore_ascii_case("cue") {
                    out.cues.push_str(&String::from_utf8_lossy(&std::fs::read(e.path()).unwrap_or_default()));
                    out.cues.push('\n');
                }
                out.names.push(name);
            }
            out.names.sort_unstable();
            out
        })
    }
}

fn ending(name: &str) -> &str {
    name.rsplit_once('.').map_or("", |(_, e)| e)
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(s, _)| s)
}

fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    let id = |p: &Path| std::fs::symlink_metadata(p).ok().map(|m| (m.dev(), m.ino()));
    id(a).is_some_and(|a| id(b) == Some(a))
}

fn taken(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// Refuse what can't be moved without risk, put the moves in an order that never needs a taken name,
/// and find what goes with each song.
fn settle(mut drafts: Vec<Draft>, known: &[KnownPath]) -> Vec<Draft> {
    let mut folders = Folders::default();
    for d in drafts.iter_mut().filter(|d| d.goes().is_some()) {
        d.refused = trouble(d, &mut folders);
    }
    twice(&mut drafts);
    let holders: HashMap<(i64, String), Vec<i64>> = known.iter().fold(HashMap::new(), |mut m, k| {
        m.entry((k.dir, folded(&k.path))).or_default().push(k.file);
        m
    });
    let mut order;
    loop {
        // Where each file that leaves lies now.
        let leaving: HashMap<(i64, String), usize> = drafts
            .iter()
            .enumerate()
            .filter(|(_, d)| d.goes().is_some())
            .map(|(n, d)| ((d.f.dir.raw(), folded(&d.path)), n))
            .collect();
        let goes: HashSet<i64> = drafts.iter().filter(|d| d.goes().is_some()).map(|d| d.f.file).collect();
        let mut refused = Vec::new();
        for (n, d) in drafts.iter().enumerate() {
            let Some(to) = d.goes() else { continue };
            let key = (d.f.dir.raw(), folded(to));
            let held = holders.get(&key).is_some_and(|h| h.iter().any(|f| *f != d.f.file && !goes.contains(f)));
            let on_disk = d.f.at.dir().as_path().join(to);
            let there = !leaving.contains_key(&key) && taken(&on_disk) && !same_file(&on_disk, &d.f.at.abs());
            if held || there {
                refused.push((n, format!("“{to}” is there already")));
            }
        }
        if refused.is_empty() {
            // A file goes after the one whose place it takes.
            let waits = |n: usize| {
                let to = drafts[n].goes()?;
                leaving.get(&(drafts[n].f.dir.raw(), folded(to))).copied().filter(|m| *m != n)
            };
            let (sorted, circle) = in_order(drafts.len(), waits);
            order = sorted;
            if circle.is_empty() {
                break;
            }
            refused
                .extend(circle.into_iter().map(|n| (n, "it and others would trade names: rename one by hand".into())));
        }
        for (n, why) in refused {
            drafts[n].refused = Some(why);
        }
    }
    company(&mut drafts, &order, &mut folders);
    // Those that go first, in their order; the rest as they were found.
    let rank: HashMap<usize, usize> = order.iter().enumerate().map(|(at, n)| (*n, at)).collect();
    let mut out: Vec<(usize, Draft)> = drafts.into_iter().enumerate().collect();
    out.sort_by_key(|(n, d)| (d.goes().is_none(), d.refused.is_none(), rank.get(n).copied()));
    out.into_iter().map(|(_, d)| d).collect()
}

/// Each of `n`, after what it waits for; and those that wait for each other in a circle.
fn in_order(n: usize, waits: impl Fn(usize) -> Option<usize>) -> (Vec<usize>, Vec<usize>) {
    let mut done = vec![false; n];
    let mut order = Vec::with_capacity(n);
    for start in 0..n {
        let mut chain = Vec::new();
        let mut on_chain = HashSet::new();
        let mut at = Some(start);
        while let Some(x) = at.filter(|x| !done[*x]) {
            if !on_chain.insert(x) {
                let from = chain.iter().position(|c| *c == x).unwrap_or(0);
                return (order, chain.split_off(from));
            }
            chain.push(x);
            at = waits(x);
        }
        for x in chain.into_iter().rev() {
            done[x] = true;
            order.push(x);
        }
    }
    (order, Vec::new())
}

/// Why a file must not be moved, looked at on disk.
fn trouble(d: &Draft, folders: &mut Folders) -> Option<String> {
    let abs = d.f.at.abs();
    match fingerprint(&abs) {
        Ok(fp) if fp == d.f.fp => {}
        Ok(_) => return Some("the file changed since: scan the library and look again".into()),
        Err(why) => return Some(why.to_string()),
    }
    let here = folders.get(abs.parent()?);
    let own = name(&d.path);
    if here.cues.to_lowercase().contains(&own.to_lowercase()) {
        return Some("a CUE sheet beside it names this file".into());
    }
    let words = lyrics_of(own, &here.names);
    let new_stem = stem(d.to.as_deref().map_or("", name));
    let new_folder = d.f.at.dir().as_path().join(folder(d.to.as_deref().unwrap_or_default()));
    let clash = words
        .iter()
        .map(|w| new_folder.join(format!("{new_stem}{}", &w[stem(own).len()..])))
        .find(|p| taken(p) && !words.iter().any(|w| abs.parent().is_some_and(|f| same_file(&f.join(w), p))));
    clash.map(|p| format!("lyrics called “{}” are there already", p.file_name().unwrap_or_default().to_string_lossy()))
}

/// The lyrics files beside the song `own`: `song.lrc`, `song.en.lrc`, `song.txt`.
fn lyrics_of(own: &str, names: &[String]) -> Vec<String> {
    let start = format!("{}.", stem(own));
    names
        .iter()
        .filter(|n| matches!(LibraryFile::of_path(Path::new(n)), Some(LibraryFile::Lyrics(_))))
        .filter(|n| {
            // `Song.lrc` or `Song.en.lrc`, never the lyrics of `Song.Part 2.flac`.
            n.strip_prefix(&start).is_some_and(|rest| {
                let mut parts = rest.rsplitn(2, '.');
                parts.next();
                parts.next().is_none_or(|lang| lang.len() <= 5 && lang.chars().all(|c| c.is_alphanumeric() || c == '-'))
            })
        })
        .cloned()
        .collect()
}

/// Refuse the files that would get one name, or names that only capitals tell apart.
fn twice(drafts: &mut [Draft]) {
    let mut by: HashMap<(i64, String), Vec<usize>> = HashMap::new();
    for (n, d) in drafts.iter().enumerate() {
        if let Some(to) = d.goes() {
            by.entry((d.f.dir.raw(), folded(to))).or_default().push(n);
        }
    }
    for several in by.into_values().filter(|v| v.len() > 1) {
        for n in &several {
            let other = several.iter().find(|m| *m != n).map_or(String::new(), |m| drafts[*m].path.clone());
            drafts[*n].refused = Some(format!("“{other}” would get the same name"));
        }
    }
}

/// Give each song its lyrics files, and the last song to leave a folder the folder's own files, when
/// all its songs go to one place.
fn company(drafts: &mut [Draft], order: &[usize], folders: &mut Folders) {
    let mut left: HashMap<PathBuf, (usize, HashSet<String>, HashSet<String>)> = HashMap::new();
    let mut gone: HashSet<PathBuf> = HashSet::new();
    let mut new: HashSet<PathBuf> = HashSet::new();
    for n in order {
        let d = &mut drafts[*n];
        let Some(to) = d.goes().map(str::to_owned) else { continue };
        let root = d.f.at.dir().as_path().to_owned();
        let from_folder = root.join(folder(&d.path));
        let own = name(&d.path).to_owned();
        for words in lyrics_of(&own, &folders.get(&from_folder).names) {
            let target = within(folder(&to), &format!("{}{}", stem(name(&to)), &words[stem(&own).len()..]));
            if gone.insert(from_folder.join(&words)) && new.insert(root.join(&target)) {
                d.beside.push(Beside { from: within(folder(&d.path), &words), to: target });
            }
        }
        let entry = left.entry(from_folder).or_insert_with(|| (*n, HashSet::new(), HashSet::new()));
        entry.0 = *n;
        entry.1.insert(own);
        entry.2.insert(folder(&to).to_owned());
    }
    for (from, (last, songs, to)) in left {
        let here = folders.get(&from);
        let all = here
            .names
            .iter()
            .filter(|n| LibraryFile::of_path(Path::new(n)) == Some(LibraryFile::Audio))
            .all(|n| songs.contains(n));
        let (Some(to), 1, true) = (to.iter().next(), to.len(), all) else { continue };
        let d = &mut drafts[last];
        let (root, old) = (d.f.at.dir().as_path().to_owned(), folder(&d.path).to_owned());
        // The library's own top is no album's folder.
        if *to == old || old.is_empty() {
            continue;
        }
        for file in here.names.iter().filter(|n| FOLDER_FILES.contains(&ending(n).to_lowercase().as_str())) {
            let target = root.join(to).join(file);
            if !taken(&target) && new.insert(target) {
                d.beside.push(Beside { from: within(&old, file), to: within(to, file) });
            }
        }
    }
}

/// Move `from` to `to`, a name nobody has, on one disk or across two.
async fn go(_: &LibraryWrite, from: &Path, to: &Path, op: &str) -> std::io::Result<()> {
    let (a, b, copy) = (from.to_owned(), to.to_owned(), copy_path(to, op));
    tokio::task::spawn_blocking(move || {
        if taken(&b) && !same_file(&a, &b) {
            return Err(std::io::Error::other("a file of that name is there already"));
        }
        if let Some(parent) = b.parent() {
            std::fs::create_dir_all(parent)?;
        }
        match std::fs::rename(&a, &b) {
            Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {
                let done = across(&a, &copy, &b);
                if done.is_err() {
                    let _ = std::fs::remove_file(&copy);
                }
                done
            }
            other => other,
        }
    })
    .await
    .map_err(std::io::Error::other)??;
    sync_dir_of(to).await?;
    sync_dir_of(from).await
}

/// To another disk: copied, read back and compared before the old one goes.
fn across(from: &Path, copy: &Path, to: &Path) -> std::io::Result<()> {
    let hash = |p: &Path| -> std::io::Result<blake3::Hash> {
        let mut h = blake3::Hasher::new();
        std::io::copy(&mut std::fs::File::open(p)?, &mut h)?;
        Ok(h.finalize())
    };
    let meta = std::fs::metadata(from)?;
    std::fs::copy(from, copy)?;
    let file = std::fs::File::options().write(true).open(copy)?;
    file.set_modified(meta.modified()?)?;
    file.sync_all()?;
    if hash(from)? != hash(copy)? {
        return Err(std::io::Error::other("the copy is not the same"));
    }
    if taken(to) {
        return Err(std::io::Error::other("a file of that name is there already"));
    }
    std::fs::rename(copy, to)?;
    std::fs::remove_file(from)
}

fn lib_path(path: &str) -> Result<LibPath, OpError> {
    LibPath::existing(path).map_err(|e| OpError::Refused(e.to_string()))
}

/// An item's move: where to, and what goes with it.
fn move_of(i: &OpItem) -> Result<(LibPath, &[Beside]), OpError> {
    match &i.item.change {
        ItemChange::Move { to, beside } => Ok((lib_path(to)?, beside)),
        ItemChange::Tags { .. } => Err(OpError::Refused("this is no move".into())),
    }
}

/// Move what goes with a song. One that can't stays behind, and the log of the server says so.
async fn beside_go(store: &Store, permit: &LibraryWrite, i: &OpItem, op: &str, dirs: &mut Dirs) -> Result<(), OpError> {
    for b in move_of(i)?.1 {
        let (from, to) = (lib_path(&b.from)?, lib_path(&b.to)?);
        let (a, z) = (dirs.at(store, i.item.dir, &from).await?, dirs.at(store, i.item.dir, &to).await?);
        if !taken(&a) {
            continue;
        }
        if let Err(e) = go(permit, &a, &z, op).await {
            warn!(file = %a.display(), error = %e, "left behind by its song");
            continue;
        }
        let mut tx = store.write().await?;
        tx.beside_moved(i.item.dir, &from, &to).await?;
        tx.commit().await?;
    }
    Ok(())
}

/// The song's row follows its file, and the log says so, in one step.
async fn moved(store: &Store, op: i64, i: &OpItem, to: &LibPath, now: FileSeen) -> Result<(), OpError> {
    let mut tx = store.write().await?;
    tx.file_moved(i.item.dir, i.item.file, to).await?;
    tx.library_op_item_done(op, i.seq, &Outcome::Done(now)).await?;
    tx.commit().await?;
    Ok(())
}

/// Move one planned file.
async fn one(store: &Store, op: &OpRow, i: &OpItem, dirs: &mut Dirs) -> Result<(), OpError> {
    let to = move_of(i)?.0;
    let (from_abs, to_abs) = (dirs.path(store, &i.item).await?, dirs.at(store, i.item.dir, &to).await?);
    // Asked for each file: switching the library to read-only stops a long move.
    let Some(permit) = permit(store).await? else {
        return Err(OpError::Refused("the library was made read-only".into()));
    };
    let looked = fingerprint(&from_abs).map_err(|e| OpError::Refused(e.to_string()))?;
    if looked != i.item.seen.fp {
        return Err(OpError::Refused("the file changed since: scan the library and look again".into()));
    }
    go(&permit, &from_abs, &to_abs, &op.uuid).await.map_err(|e| OpError::Refused(e.to_string()))?;
    let fp = fingerprint(&to_abs).unwrap_or(looked);
    if let Err(e) = moved(store, op.id, i, &to, FileSeen { fp, tags: None }).await {
        // The library must not lose sight of it.
        if let Err(back) = go(&permit, &to_abs, &from_abs, &op.uuid).await {
            warn!(file = %to_abs.display(), error = %back, "moved, and neither noted nor moved back: a scan finds it");
        }
        return Err(e);
    }
    beside_go(store, &permit, i, &op.uuid, dirs).await
}

/// Do a begun plan. A file that refuses is told in the log and doesn't stop the others.
async fn run(store: &Store, op: &OpRow, stopping: impl Fn() -> bool) -> Result<(), OpError> {
    let _one = WRITING.lock().await;
    info!(op = %op.uuid, files = op.counts.planned, "moving files");
    let mut dirs = Dirs::default();
    let mut emptied: HashSet<(LibraryDirId, String)> = HashSet::new();
    for i in files(store, op, ItemState::Planned).await? {
        if stopping() {
            return close(store, op).await;
        }
        match one(store, op, &i, &mut dirs).await {
            Ok(()) => {
                emptied.insert((i.item.dir, folder(&text(i.item.path.as_path())).to_owned()));
            }
            // Noted as moved already, when only what goes with it had trouble: this changes nothing then.
            Err(why) => note_if_planned(store, op, &i, &why).await?,
        }
    }
    if permit(store).await?.is_some() {
        for (dir, folder) in emptied {
            clear(store, dir, &folder, &mut dirs).await?;
        }
    }
    finish(store, op, OpState::Done).await?;
    match sync_configured(store).await {
        Ok(_) | Err(SyncError::Off | SyncError::ReadOnlyLibrary) => {}
        Err(e) => warn!(error = %e, "the playlist files still name the old places; the next pass writes them"),
    }
    Ok(())
}

async fn note_if_planned(store: &Store, op: &OpRow, i: &OpItem, why: &OpError) -> Result<(), OpError> {
    let after = i.seq.checked_sub(1);
    let still = store.library_op_items(op.id, Some(ItemState::Planned), after, 1).await?;
    if still.first().is_some_and(|s| s.seq == i.seq) {
        note(store, op.id, i.seq, &Outcome::Failed(why.to_string())).await?;
    } else {
        warn!(op = %op.uuid, file = %i.item.path.as_path().display(), error = %why, "moved, but not all that goes with it");
    }
    Ok(())
}

/// Remove a folder left empty and those above it, never the library's top folders.
async fn clear(store: &Store, dir: LibraryDirId, folder: &str, dirs: &mut Dirs) -> Result<(), OpError> {
    let mut at = folder;
    while at.contains('/') {
        let abs = dirs.at(store, dir, &lib_path(at)?).await?;
        // Fails on a folder that holds anything, which is what stops this.
        if tokio::fs::remove_dir(&abs).await.is_err() {
            break;
        }
        at = self::folder(at);
    }
    Ok(())
}

/// End a move that was cut short: each file is at its old or its new place, and this finds out which.
pub(super) async fn close(store: &Store, op: &OpRow) -> Result<(), OpError> {
    let mut dirs = Dirs::default();
    for i in files(store, op, ItemState::Planned).await? {
        let to = move_of(&i)?.0;
        let (from_abs, to_abs) = (dirs.path(store, &i.item).await?, dirs.at(store, i.item.dir, &to).await?);
        let permit = permit(store).await?;
        if permit.is_some() {
            let _ = tokio::fs::remove_file(copy_path(&to_abs, &op.uuid)).await;
        }
        match fingerprint(&to_abs) {
            Ok(fp) if fp == i.item.seen.fp && !taken(&from_abs) => {
                moved(store, op.id, &i, &to, FileSeen { fp, tags: None }).await?;
                if let Some(permit) = permit {
                    beside_go(store, &permit, &i, &op.uuid, &mut dirs).await?;
                }
            }
            _ => note(store, op.id, i.seq, &Outcome::Failed("chorus was stopped before this file".into())).await?,
        }
    }
    finish(store, op, OpState::Stopped).await
}

/// The plan that puts back what `uuid` moved: every file of it, or none.
async fn way_back(store: &Store, user: UserId, uuid: &str) -> Result<OpRow, OpError> {
    let op = store.library_op(uuid).await?.filter(|o| o.kind == OpKind::FileMove).ok_or(OpError::NotFound)?;
    can_go_back(&op)?;
    let done = files(store, &op, ItemState::Done).await?;
    let mut dirs = Dirs::default();
    let mut leaving: HashSet<PathBuf> = HashSet::new();
    for i in &done {
        leaving.insert(dirs.at(store, i.item.dir, &move_of(i)?.0).await?);
    }
    let mut items = Vec::with_capacity(done.len());
    // The last one first, as each took the place another had left.
    for i in done.into_iter().rev() {
        let (to, beside) = move_of(&i)?;
        let old = text(i.item.path.as_path());
        let gone =
            || OpError::Refused(format!("“{}” was changed or moved since: nothing was put back", text(to.as_path())));
        let Some((at, known)) = store.indexed_as(i.item.file).await? else { return Err(gone()) };
        if Some(at.as_str()) != to.as_path().to_str() {
            return Err(gone());
        }
        let (now, before) = (dirs.at(store, i.item.dir, &to).await?, dirs.path(store, &i.item).await?);
        let fp = fingerprint(&now).map_err(|_| gone())?;
        // As it was moved, or as the library knows it since: its tags may have been written.
        if fp != known && i.after.is_none_or(|a| a.fp != fp) {
            return Err(gone());
        }
        if taken(&before) && !leaving.contains(&before) && !same_file(&now, &before) {
            return Err(OpError::Refused(format!("another file is at “{old}” now: nothing was put back")));
        }
        let beside = beside.iter().map(|b| Beside { from: b.to.clone(), to: b.from.clone() }).collect();
        items.push(NewItem {
            file: i.item.file,
            dir: i.item.dir,
            path: to,
            seen: FileSeen { fp, tags: None },
            change: ItemChange::Move { to: old, beside },
            state: ItemState::Planned,
            note: None,
        });
    }
    keep(store, OpKind::FileMove, user, Some(op.id), &items).await
}

area! {
    /// Files put where they belong: planned, under way and done.
    Moves, moves
}

impl Moves<'_> {
    pass! {
        fn library_ops(kind: OpKind, limit: u32) -> Vec<OpRow>;
        fn library_op(uuid: &str) -> Option<OpRow>;
        fn library_op_items(op: i64, state: Option<ItemState>, after: Option<u32>, limit: u32) -> Vec<OpItem>;
    }

    /// The person's rules, or the ones chorus comes with.
    ///
    /// # Errors
    /// The settings can't be read.
    pub async fn rules(&self) -> crate::error::Result<PathRules> {
        Ok(self.store.server_settings().await?.path_rules.unwrap_or_default())
    }

    /// [`plan`].
    ///
    /// # Errors
    /// No files there, or too many.
    pub async fn plan(&self, user: UserId, scopes: &[FileScope], rules: &PathRules) -> Result<OpRow, OpError> {
        plan(self.store, user, scopes, rules).await
    }
}

fn scanning() -> OpError {
    OpError::Refused("the library is being scanned: try again when that is done".into())
}

impl Scans {
    /// Move the files of the plan `uuid` in the background, in place of a scan, then scan. Returns it
    /// as begun.
    ///
    /// # Errors
    /// A running scan, a read-only library, a plan done already or not the one the person saw.
    pub async fn move_files(&self, uuid: &str, plan_hash: &str) -> Result<OpRow, OpError> {
        if self.progress().is_some() {
            return Err(scanning());
        }
        let (store, _) = self.parts();
        let op = begin(store, OpKind::FileMove, uuid, plan_hash).await?;
        let (this, begun) = (self.clone(), op.clone());
        let started = self.launch(None, async move {
            let (store, _) = this.parts();
            if let Err(e) = run(store, &begun, || this.stopping()).await {
                warn!(op = %begun.uuid, error = %e, "moving files ended early");
                if let Err(e) = close(store, &begun).await {
                    warn!(op = %begun.uuid, error = %e, "its log stays open until the next start");
                }
            }
            this.run().await;
        });
        if started.is_err() {
            close(store, &op).await?;
            return Err(scanning());
        }
        Ok(op)
    }

    /// Put back what `uuid` moved, in the background. Returns the change that does.
    ///
    /// # Errors
    /// A file was changed or moved since, or it was put back already; as [`Self::move_files`] otherwise.
    pub async fn take_back_moves(&self, user: UserId, uuid: &str) -> Result<OpRow, OpError> {
        let plan = way_back(self.parts().0, user, uuid).await?;
        self.move_files(&plan.uuid, &plan.plan_hash).await
    }
}
