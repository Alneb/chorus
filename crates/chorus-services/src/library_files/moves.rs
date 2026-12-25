//! Files put where the person's rules say they belong (docs/design/TAGS-AND-RENAMER.md §Moves): first
//! a plan, which is the preview and touches nothing; then exactly that plan, file by file, each logged
//! as it is done; and the way back. Nothing is ever written over, no name gets a `(2)`: a file whose
//! place is taken stays, and says why. It runs in the scans' slot, so no scan reads a half-moved
//! library.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use chorus_domain::catalog::CreditRole;
use chorus_domain::id::{LibraryDirId, LibraryId, UserId};
use chorus_domain::library_op::{Beside, ItemChange, ItemState, OpKind, OpState};
use chorus_domain::naming::{Facts, Field};
use chorus_domain::path::LibPath;
use chorus_domain::path_rules::{ByPath, PathRuleSet, PathRules, Traits, Verdict, folded};
use chorus_domain::release::{PrimaryType, SecondaryType};
use chorus_store::{
    FileScope, FileSeen, IndexedFile, KnownPath, NewItem, OpItem, OpRow, Outcome, Store, over_all, printed, within,
};
use tracing::{info, warn};

use super::company::{Folders, company, lyrics_of};
use super::disk::{across, closed, end_across, has_room, nearest, one_name, plain, rename_new, taken};
use super::names::{Downloads, Wanted, as_they_are, is_numbered};
use super::ops::{DIVIDED, Dirs, OpError, WRITING, begin, can_go_back, files, finish, keep, left_to_undo, note};
use super::rewrite::{copy_path, fingerprint};
use super::said;
use crate::library_writes::{LibraryWrite, permit, sync_dir_of};
use crate::playlist_files::sync::{SyncError, sync_configured};
use crate::scans::Scans;
use crate::services::{area, pass};

/// Files a plan may hold.
pub const MOST_FILES: usize = 200_000;
/// The longest name most file systems take, in bytes.
const MOST_BYTES: usize = 255;

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The folder a path lies in; the library directory itself is "".
pub(super) fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(f, _)| f)
}

pub(super) fn name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, n)| n)
}

/// `name` in `folder`.
pub(super) fn within(folder: &str, name: &str) -> String {
    if folder.is_empty() { name.to_owned() } else { format!("{folder}/{name}") }
}

/// A file being planned.
#[derive(Debug)]
pub(super) struct Draft {
    pub f: IndexedFile,
    pub path: String,
    /// Where it goes; none: it stays.
    to: Option<String>,
    /// The folder of another library that it goes to.
    pub into: Option<(LibraryDirId, PathBuf)>,
    /// The parts of `to` before they were made safe for every disk; none: the names count as they are.
    said: Option<Vec<String>>,
    refused: Option<String>,
    /// The name it has in between, when files would exchange names and this one makes room.
    aside: Option<String>,
    pub beside: Vec<Beside>,
    /// What a person should know of a move all the same.
    pub note: Option<String>,
}

impl Draft {
    pub(super) fn goes(&self) -> Option<&str> {
        self.to.as_deref().filter(|_| self.refused.is_none())
    }

    /// The library directory it is in after the move.
    pub(super) fn root(&self) -> &Path {
        self.into.as_ref().map_or(self.f.at.dir().as_path(), |(_, root)| root)
    }

    fn dir(&self) -> i64 {
        self.into.as_ref().map_or(self.f.dir, |(dir, _)| *dir).raw()
    }
}

/// Look at the files of `scopes` (none: the whole library) and say where `rules` put them. Nothing is
/// moved.
pub async fn plan(store: &Store, user: UserId, scopes: &[FileScope], rules: &PathRules) -> Result<OpRow, OpError> {
    let found = asked_for(store, scopes).await?;
    let downloads = Downloads::known(store).await?;
    let mut drafts = Vec::with_capacity(found.len());
    for f in found {
        drafts.push(placed(store, f, rules, &downloads).await?);
    }
    keep_drafts(store, user, drafts, store.known_paths().await?).await
}

/// The same for the files of `scopes` going to the first folder of `library`, under the names they have [G-041].
pub async fn plan_into(
    store: &Store,
    user: UserId,
    scopes: &[FileScope],
    library: LibraryId,
) -> Result<OpRow, OpError> {
    let into = store.first_dir_of(library).await?;
    let into = into.ok_or_else(|| OpError::Refused("that library has no folder".into()))?;
    let root = PathBuf::from(&into.path);
    if scopes.is_empty() {
        return Err(OpError::Refused("say which songs are to go there".into()));
    }
    let own: HashSet<LibraryDirId> = store.dirs_beside(into.id).await?.into_iter().map(|d| d.id).collect();
    let drafts = asked_for(store, scopes).await?.into_iter().map(|f| {
        let path = text(f.at.path().as_path());
        let there = f.dir == into.id || own.contains(&f.dir);
        let refused = if f.at.path().as_path().to_str().is_none() {
            Some("its name isn't valid text".to_owned())
        } else {
            f.divided.then(|| DIVIDED.to_owned())
        };
        Draft {
            to: Some(path.clone()).filter(|_| !there && refused.is_none()),
            into: Some((into.id, root.clone())).filter(|_| !there),
            path,
            f,
            said: None,
            refused: refused.filter(|_| !there),
            aside: None,
            beside: Vec::new(),
            note: None,
        }
    });
    let drafts: Vec<Draft> = drafts.collect();
    room_for(store, library, &drafts).await?;
    // The log of it is in no single library.
    over_all(async { keep_drafts(store, user, drafts, store.known_paths().await?).await }).await
}

/// Refused where the space limit of `library` leaves too little for what goes there.
async fn room_for(store: &Store, library: LibraryId, drafts: &[Draft]) -> Result<(), OpError> {
    let Some(left) = within(store.work_of(library), store.library_left()).await? else { return Ok(()) };
    let size: u64 = drafts.iter().filter(|d| d.goes().is_some()).map(|d| d.f.fp.size).sum();
    if size <= left {
        return Ok(());
    }
    let gb = |n: u64| format!("{}.{} GB", n / 1_000_000_000, n % 1_000_000_000 / 100_000_000);
    Err(OpError::Refused(format!("that library has a space limit: {} are left, and these need {}", gb(left), gb(size))))
}

async fn asked_for(store: &Store, scopes: &[FileScope]) -> Result<Vec<IndexedFile>, OpError> {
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
    Ok(found)
}

async fn keep_drafts(store: &Store, user: UserId, drafts: Vec<Draft>, known: Vec<KnownPath>) -> Result<OpRow, OpError> {
    let drafts = tokio::task::spawn_blocking(move || settle(drafts, &known))
        .await
        .map_err(|e| OpError::Refused(format!("looking at the files failed: {e}")))?;
    // Room is made before anything takes it.
    let asides = drafts.iter().filter_map(steps_aside).collect::<Vec<_>>();
    let items: Vec<NewItem> = asides.into_iter().chain(drafts.into_iter().map(item)).collect();
    keep(store, OpKind::FileMove, user, None, &items).await
}

/// The first of the two moves of a file that makes room.
fn steps_aside(d: &Draft) -> Option<NewItem> {
    let to = d.aside.clone().filter(|_| d.goes().is_some())?;
    Some(NewItem {
        file: d.f.file,
        dir: d.f.dir,
        path: d.f.at.path().clone(),
        seen: FileSeen { fp: d.f.fp, tags: None },
        change: ItemChange::Move { to, into: None, beside: Vec::new() },
        state: ItemState::Planned,
        note: Some("steps aside first, as another file takes its name".into()),
    })
}

fn item(d: Draft) -> NewItem {
    let state = match (&d.refused, &d.to) {
        (Some(_), _) => ItemState::Refused,
        (None, Some(_)) => ItemState::Planned,
        (None, None) => ItemState::Unchanged,
    };
    let aside = d.aside.as_deref().filter(|_| state == ItemState::Planned);
    NewItem {
        file: d.f.file,
        dir: d.f.dir,
        // Made of a name the library has, so it is one.
        path: aside.and_then(|a| LibPath::existing(a).ok()).unwrap_or_else(|| d.f.at.path().clone()),
        seen: FileSeen { fp: d.f.fp, tags: None },
        change: ItemChange::Move {
            to: d.to.unwrap_or(d.path),
            into: d.into.map(|(dir, _)| dir.raw()),
            beside: d.beside,
        },
        state,
        note: d.refused.or(d.note),
    }
}

/// Where the rules put one file, by what the library says of its song.
async fn placed(store: &Store, f: IndexedFile, rules: &PathRules, downloads: &Downloads) -> Result<Draft, OpError> {
    let at = f.at.path().clone();
    let path = text(at.as_path());
    let ending = at.as_path().extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let codec = Some(ending.to_lowercase()).filter(|e| !e.is_empty());
    let draft = |to: Option<String>, refused: Option<String>| Draft {
        f: f.clone(),
        path: path.clone(),
        to: to.filter(|t| *t != path),
        into: None,
        said: None,
        refused,
        aside: None,
        beside: Vec::new(),
        note: None,
    };
    if at.as_path().to_str().is_none() {
        return Ok(draft(None, Some("its name isn't valid text".into())));
    }
    let downloaded = downloads.has(&f, &path);
    if rules.stays_by_path(ByPath { root: at.root_dir(), codec: codec.as_deref(), path: &path, downloaded }) {
        return Ok(draft(None, None));
    }
    if f.divided {
        return Ok(draft(None, Some(DIVIDED.into())));
    }
    let Some(t) = said(store, f.file).await? else {
        return Ok(draft(None, Some("the library has no song for it".into())));
    };
    let composer = t.named(CreditRole::Composer).next().map(str::to_owned);
    let soundtrack = t.secondary_types.contains(&SecondaryType::Soundtrack);
    let filed_under = composer
        .as_deref()
        .filter(|_| soundtrack)
        .or_else(|| t.album_credit.first().map(chorus_store::CreditName::name));
    let (artist, album_artist) = (printed(&t.credit), printed(&t.album_credit));
    let kind = t.primary_type.map(kind_name);
    let year = |d: Option<chorus_domain::release::PartialDate>| d.and_then(|d| u32::try_from(d.year()).ok());
    let facts = Facts {
        source: at.root_dir().unwrap_or_default(),
        album_artist: &album_artist,
        artist: &artist,
        album: &t.album,
        title: &t.title,
        year: year(t.date),
        disc: t.disc,
        // Of an album only the second disc may be here.
        discs: t.disc_total.max(t.disc),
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
    let traits = Traits {
        path: &path,
        primary: t.primary_type,
        secondary: &t.secondary_types,
        discs: t.disc_total.max(t.disc),
        downloaded,
    };
    let wanted = match rules.verdict(&facts, &traits) {
        Verdict::Stay => return Ok(draft(None, None)),
        Verdict::Missing(field) => Err(unknown(field)),
        Verdict::Go { at, said } => Ok(Wanted { to: at.display(&ending), said }),
        Verdict::AsDownloads => match downloads.place(store, &f, &ending).await? {
            Ok(w) if is_numbered(&path, &w.to) => return Ok(draft(None, None)),
            wanted => wanted,
        },
    };
    Ok(match wanted.and_then(fits) {
        Err(why) => draft(None, Some(why)),
        Ok(w) => Draft { said: rules.keeps_characters().then_some(w.said), ..draft(Some(w.to), None) },
    })
}

/// The place itself, when the disk takes its names.
fn fits(w: Wanted) -> Result<Wanted, String> {
    if w.to.split('/').any(|part| part.len() > MOST_BYTES) {
        return Err("a name would be longer than the disk takes".into());
    }
    Ok(w)
}

/// `Album`, `EP`.
fn kind_name(p: PrimaryType) -> String {
    let mut said = p.as_str().to_owned();
    if said == "ep" {
        return "EP".to_owned();
    }
    said.replace_range(..1, &said[..1].to_uppercase());
    said
}

pub(super) fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(s, _)| s)
}

/// Why a rule can't name a file, for a person.
fn unknown(field: Field) -> String {
    match field {
        Field::Root | Field::Source => "it lies in no folder, and the rule sorts by the top folder".into(),
        Field::Artist | Field::AlbumArtist | Field::FiledUnder => "chorus doesn’t know its artist".into(),
        _ => format!("chorus doesn’t know its {}", field.as_str().replace('_', " ")),
    }
}

/// Names that say already what is asked stay as they are, where the rules let them.
fn keep_names(drafts: &mut [Draft], folders: &mut Folders) {
    for d in drafts {
        if let (Some(to), Some(said)) = (&d.to, &d.said) {
            d.to = Some(as_they_are(d, to, said, folders)).filter(|to| *to != d.path);
        }
    }
}

/// Refuse what can't be moved without risk, put the moves in an order that never needs a taken name,
/// and find what goes with each song.
fn settle(mut drafts: Vec<Draft>, known: &[KnownPath]) -> Vec<Draft> {
    let mut folders = Folders::default();
    let mut coming = HashMap::new();
    keep_names(&mut drafts, &mut folders);
    for d in drafts.iter_mut().filter(|d| d.goes().is_some()) {
        d.refused = trouble(d, &mut folders).or_else(|| no_room(d, &mut coming));
    }
    twice(&mut drafts);
    let holders: HashMap<(i64, String), Vec<&KnownPath>> = known.iter().fold(HashMap::new(), |mut m, k| {
        m.entry((k.dir, folded(&k.path))).or_default().push(k);
        m
    });
    let order;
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
            let key = (d.dir(), folded(to));
            let root = d.root();
            let held = holders.get(&key).and_then(|h| h.iter().find(|k| k.file != d.f.file && !goes.contains(&k.file)));
            let on_disk = root.join(to);
            let on_disk = taken(&on_disk) && !one_name(&on_disk, &d.f.at.abs());
            if held.is_some_and(|k| !on_disk && !taken(&root.join(&k.path))) {
                refused.push((n, format!("“{to}” is the place of a song whose file is missing now")));
            } else if held.is_some() || (on_disk && !leaving.contains_key(&key)) {
                refused.push((n, format!("“{to}” is there already")));
            }
        }
        if refused.is_empty() {
            order = without_circles(&mut drafts, &leaving);
            break;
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

/// The files in an order in which each goes after the one whose place it takes (`leaving`: who lies where). Of files that
/// exchange their names in a circle, one steps aside first.
fn without_circles(drafts: &mut [Draft], leaving: &HashMap<(i64, String), usize>) -> Vec<usize> {
    loop {
        let waits = |n: usize| {
            let to = drafts[n].goes()?;
            let there = leaving.get(&(drafts[n].dir(), folded(to))).copied();
            there.filter(|m| *m != n && drafts[*m].aside.is_none())
        };
        let (order, circle) = in_order(drafts.len(), waits);
        let Some(first) = circle.first() else { return order };
        let d = &mut drafts[*first];
        d.aside = Some(aside(&d.path));
    }
}

/// A name for the file at `path` while it makes room, in its folder. It is a song's name like any other: stopped half-way,
/// the file still plays, and the library knows it.
fn aside(path: &str) -> String {
    let own = name(path);
    let start: String = stem(own).chars().take(40).collect();
    let mark = &blake3::hash(path.as_bytes()).to_hex()[..12];
    let ending = &own[stem(own).len()..];
    within(folder(path), &format!("{} (moving {mark}){ending}", start.trim_end()))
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
    let (abs, root) = (d.f.at.abs(), d.f.at.dir().as_path());
    match fingerprint(&abs) {
        Ok(fp) if fp == d.f.fp => {}
        Ok(_) => return Some("the file changed since: scan the library and look again".into()),
        Err(why) => return Some(why.to_string()),
    }
    let new_folder = d.root().join(folder(d.to.as_deref().unwrap_or_default()));
    if let Some(why) = closed(root, abs.parent()?).or_else(|| closed(d.root(), &new_folder)) {
        return Some(why);
    }
    let here = folders.get(abs.parent()?);
    let own = name(&d.path);
    if here.cues.to_lowercase().contains(&own.to_lowercase()) {
        return Some("a CUE sheet beside it names this file".into());
    }
    let words = lyrics_of(own, &here.names);
    let new_stem = stem(d.to.as_deref().map_or("", name));
    let clash = words
        .iter()
        .map(|w| new_folder.join(format!("{new_stem}{}", &w[stem(own).len()..])))
        .find(|p| taken(p) && !words.iter().any(|w| abs.parent().is_some_and(|f| one_name(&f.join(w), p))));
    clash.map(|p| format!("lyrics called “{}” are there already", p.file_name().unwrap_or_default().to_string_lossy()))
}

/// Why a file doesn't fit on the disk it would go to, when that is another one; `coming`: what goes to
/// each disk already.
fn no_room(d: &Draft, coming: &mut HashMap<u64, u64>) -> Option<String> {
    use std::os::unix::fs::MetadataExt as _;
    let root = d.root();
    let to = root.join(folder(d.to.as_deref()?));
    let at = nearest(root, &to);
    let disk = at.metadata().ok()?.dev();
    if d.f.at.abs().metadata().ok()?.dev() == disk {
        return None;
    }
    let before = coming.entry(disk).or_default();
    let all = before.saturating_add(d.f.fp.size);
    if !has_room(at, all) {
        return Some("the disk it would go to has too little free space".into());
    }
    *before = all;
    None
}

/// Refuse the files that would get one name, or names that only capitals tell apart.
fn twice(drafts: &mut [Draft]) {
    let mut by: HashMap<(i64, String), Vec<usize>> = HashMap::new();
    for (n, d) in drafts.iter().enumerate() {
        if let Some(to) = d.goes() {
            by.entry((d.dir(), folded(to))).or_default().push(n);
        }
    }
    for several in by.into_values().filter(|v| v.len() > 1) {
        for n in &several {
            let other = several.iter().find(|m| *m != n).map_or(String::new(), |m| drafts[*m].path.clone());
            drafts[*n].refused = Some(format!("“{other}” would get the same name"));
        }
    }
}

/// Move `from` to `to`, a name nobody has, on one disk or across two.
async fn go(_: &LibraryWrite, from: &Path, to: &Path, op: &str) -> std::io::Result<()> {
    let (a, b, copy) = (from.to_owned(), to.to_owned(), copy_path(to, op));
    tokio::task::spawn_blocking(move || {
        if taken(&b) && !one_name(&a, &b) {
            return Err(std::io::ErrorKind::AlreadyExists.into());
        }
        if let Some(parent) = b.parent() {
            std::fs::create_dir_all(parent)?;
        }
        match rename_new(&a, &b) {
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

fn lib_path(path: &str) -> Result<LibPath, OpError> {
    LibPath::existing(path).map_err(|e| OpError::Refused(e.to_string()))
}

/// An item's move: where to, in which library directory, and what goes with it.
fn move_of(i: &OpItem) -> Result<(LibPath, LibraryDirId, &[Beside]), OpError> {
    match &i.item.change {
        ItemChange::Move { to, into, beside } => {
            Ok((lib_path(to)?, into.map_or(i.item.dir, LibraryDirId::from_raw), beside))
        }
        ItemChange::Tags { .. } => Err(OpError::Refused("this is no move".into())),
    }
}

/// Finish `from` to `to` when it was stopped with both there ([`end_across`]).
async fn ended(from: &Path, to: &Path) -> bool {
    let (a, b) = (from.to_owned(), to.to_owned());
    tokio::task::spawn_blocking(move || end_across(&a, &b)).await.is_ok_and(|done| done.unwrap_or(false))
}

/// Move what goes with a song. One that can't stays behind, and the log of the server says so. Doing it
/// again is harmless: what has gone is not there any more.
async fn beside_go(store: &Store, permit: &LibraryWrite, i: &OpItem, op: &str, dirs: &mut Dirs) -> Result<(), OpError> {
    let (_, into, beside) = move_of(i)?;
    for b in beside {
        let (from, to) = (lib_path(&b.from)?, lib_path(&b.to)?);
        let (a, z) = (dirs.at(store, i.item.dir, &from).await?, dirs.at(store, into, &to).await?);
        if !taken(&a) {
            continue;
        }
        if !ended(&a, &z).await
            && let Err(e) = go(permit, &a, &z, op).await
        {
            warn!(file = %a.display(), error = %e, "left behind by its song");
            continue;
        }
        let mut tx = store.write().await?;
        tx.beside_moved(i.item.dir, &from, into, &to).await?;
        tx.commit().await?;
    }
    Ok(())
}

/// The song's row follows its file, and the log says so, in one step.
async fn moved(store: &Store, op: i64, i: &OpItem, now: FileSeen) -> Result<(), OpError> {
    let (to, into, _) = move_of(i)?;
    let mut tx = store.write().await?;
    tx.file_moved(into, i.item.file, &to).await?;
    tx.library_op_item_done(op, i.seq, &Outcome::Done(now)).await?;
    tx.commit().await?;
    Ok(())
}

/// Whether the library has the file where the move starts: not when it should have stepped aside first, and couldn't.
async fn starts_there(store: &Store, i: &OpItem) -> Result<bool, OpError> {
    let at = store.indexed_as(i.item.file).await?;
    Ok(at.is_some_and(|(at, _)| i.item.path.as_path().to_str() == Some(at.as_str())))
}

/// Move one planned file.
async fn one(store: &Store, op: &OpRow, i: &OpItem, dirs: &mut Dirs) -> Result<(), OpError> {
    let (to, into, _) = move_of(i)?;
    let (from_abs, to_abs) = (dirs.path(store, &i.item).await?, dirs.at(store, into, &to).await?);
    // Asked for each file: switching the library to read-only stops a long move.
    let Some(permit) = permit(store).await? else {
        return Err(OpError::Refused("the library was made read-only".into()));
    };
    if !starts_there(store, i).await? {
        return Err(OpError::Refused("it isn’t where this move starts".into()));
    }
    if store.is_divided(i.item.file).await? {
        return Err(OpError::Refused(DIVIDED.into()));
    }
    let looked = fingerprint(&from_abs).map_err(|e| OpError::Refused(e.to_string()))?;
    if looked != i.item.seen.fp {
        return Err(OpError::Refused("the file changed since: scan the library and look again".into()));
    }
    go(&permit, &from_abs, &to_abs, &op.uuid).await.map_err(|e| OpError::Refused(plain(&e)))?;
    let fp = fingerprint(&to_abs).unwrap_or(looked);
    if let Err(e) = moved(store, op.id, i, FileSeen { fp, tags: None }).await {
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
    let mut emptied = Emptied::new();
    for i in files(store, op, ItemState::Planned).await? {
        if stopping() {
            return close(store, op).await;
        }
        match one(store, op, &i, &mut dirs).await {
            Ok(()) => left_folders(&i, &mut emptied)?,
            // Noted as moved already, when only what goes with it had trouble: this changes nothing then.
            Err(why) => note_if_planned(store, op, &i, &why).await?,
        }
    }
    clear_all(store, emptied, &mut dirs).await?;
    finish(store, op, OpState::Done).await?;
    match sync_configured(store).await {
        Ok(_) | Err(SyncError::Off | SyncError::ReadOnlyLibrary) => {}
        Err(e) => warn!(error = %e, "the playlist files still name the old places; the next pass writes them"),
    }
    Ok(())
}

/// The folders files were taken from.
type Emptied = HashSet<(LibraryDirId, String)>;

fn left_folders(i: &OpItem, emptied: &mut Emptied) -> Result<(), OpError> {
    emptied.insert((i.item.dir, folder(&text(i.item.path.as_path())).to_owned()));
    emptied.extend(move_of(i)?.2.iter().map(|b| (i.item.dir, folder(&b.from).to_owned())));
    Ok(())
}

async fn clear_all(store: &Store, emptied: Emptied, dirs: &mut Dirs) -> Result<(), OpError> {
    if permit(store).await?.is_some() {
        for (dir, folder) in emptied {
            clear(store, dir, &folder, dirs).await?;
        }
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
/// What goes with the files that were moved follows them, if it hadn't yet.
pub(super) async fn close(store: &Store, op: &OpRow) -> Result<(), OpError> {
    let mut dirs = Dirs::default();
    for i in files(store, op, ItemState::Planned).await? {
        match arrived(store, op, &i, &mut dirs).await {
            Ok(true) => {}
            Ok(false) => {
                note(store, op.id, i.seq, &Outcome::Failed("chorus was stopped before this file".into())).await?;
            }
            Err(OpError::Store(e)) => return Err(e.into()),
            // Its folder is gone from the settings, say: that must not keep the server from starting.
            Err(why) => note_if_planned(store, op, &i, &why).await?,
        }
    }
    let mut emptied = Emptied::new();
    if let Some(permit) = permit(store).await? {
        for i in files(store, op, ItemState::Done).await? {
            match beside_go(store, &permit, &i, &op.uuid, &mut dirs).await {
                Err(OpError::Store(e)) => return Err(e.into()),
                Err(why) => warn!(op = %op.uuid, error = %why, "what goes with a moved file stays behind"),
                Ok(()) => left_folders(&i, &mut emptied)?,
            }
        }
    }
    if let Err(e) = clear_all(store, emptied, &mut dirs).await {
        warn!(op = %op.uuid, error = %e, "empty folders are left");
    }
    finish(store, op, OpState::Stopped).await
}

/// Whether a file of a stopped move is at its new place; noted then.
async fn arrived(store: &Store, op: &OpRow, i: &OpItem, dirs: &mut Dirs) -> Result<bool, OpError> {
    let (to, into, _) = move_of(i)?;
    if !starts_there(store, i).await? {
        return Ok(false);
    }
    let (from_abs, to_abs) = (dirs.path(store, &i.item).await?, dirs.at(store, into, &to).await?);
    if permit(store).await?.is_some() {
        // The copy goes only while the file it was made of is there.
        if taken(&from_abs) {
            let _ = tokio::fs::remove_file(copy_path(&to_abs, &op.uuid)).await;
        }
        ended(&from_abs, &to_abs).await;
    }
    match fingerprint(&to_abs) {
        Ok(fp) if fp == i.item.seen.fp && !taken(&from_abs) => {
            moved(store, op.id, i, FileSeen { fp, tags: None }).await?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// The plan that puts back what `uuid` moved: every file of it (that an earlier try didn't put back
/// already), or none.
async fn way_back(store: &Store, user: UserId, uuid: &str) -> Result<OpRow, OpError> {
    let op = store.library_op(uuid).await?.filter(|o| o.kind == OpKind::FileMove).ok_or(OpError::NotFound)?;
    can_go_back(&op)?;
    let done = left_to_undo(store, &op).await?;
    let going: HashSet<i64> = done.iter().map(|i| i.item.file).collect();
    let holders: HashMap<(i64, String), i64> = store
        .all_known_paths()
        .await?
        .into_iter()
        .filter(|k| !going.contains(&k.file))
        .map(|k| ((k.dir, k.path), k.file))
        .collect();
    let mut dirs = Dirs::default();
    let mut leaving: HashSet<PathBuf> = HashSet::new();
    for i in &done {
        let (to, into, _) = move_of(i)?;
        leaving.insert(dirs.at(store, into, &to).await?);
    }
    let mut items = Vec::with_capacity(done.len());
    // Where the moves planned so far bring a file: one that stepped aside has two.
    let mut brought = HashMap::new();
    // The last one first, as each took the place another had left.
    for i in done.into_iter().rev() {
        let (to, into, beside) = move_of(&i)?;
        let old = text(i.item.path.as_path());
        if store.is_divided(i.item.file).await? {
            return Err(OpError::Refused(format!("“{}”: {DIVIDED}; nothing was put back", text(to.as_path()))));
        }
        let gone =
            || OpError::Refused(format!("“{}” was changed or moved since: nothing was put back", text(to.as_path())));
        let (now, before) = (dirs.at(store, into, &to).await?, dirs.path(store, &i.item).await?);
        let fp = if let Some((_, fp)) = brought.get(&i.item.file).filter(|(at, _)| *at == to) {
            *fp
        } else {
            let Some((at, known)) = store.indexed_as(i.item.file).await? else { return Err(gone()) };
            let fp = fingerprint(&now).map_err(|_| gone())?;
            // As it was moved, or as the library knows it since: its tags may have been written.
            if Some(at.as_str()) != to.as_path().to_str() || (fp != known && i.after.is_none_or(|a| a.fp != fp)) {
                return Err(gone());
            }
            fp
        };
        brought.insert(i.item.file, (i.item.path.clone(), fp));
        if taken(&before) && !leaving.contains(&before) && !one_name(&now, &before) {
            return Err(OpError::Refused(format!("another file is at “{old}” now: nothing was put back")));
        }
        if holders.contains_key(&(i.item.dir.raw(), old.clone())) {
            return Err(OpError::Refused(format!(
                "“{old}” is the place of another song, whose file is missing now: nothing was put back"
            )));
        }
        let (here, there) = (dirs.place(store, into, &to).await?, dirs.place(store, i.item.dir, &i.item.path).await?);
        let folders = [(&here, now.parent()), (&there, before.parent())];
        if let Some(why) = folders.into_iter().find_map(|(at, f)| closed(at.dir().as_path(), f?)) {
            return Err(OpError::Refused(format!("{why}: nothing was put back")));
        }
        let beside = beside.iter().map(|b| Beside { from: b.to.clone(), to: b.from.clone() }).collect();
        items.push(NewItem {
            file: i.item.file,
            dir: into,
            path: to,
            seen: FileSeen { fp, tags: None },
            change: ItemChange::Move { to: old, into: Some(i.item.dir.raw()).filter(|_| into != i.item.dir), beside },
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

    /// The rules kept under a name.
    ///
    /// # Errors
    /// The settings can't be read.
    pub async fn rule_sets(&self) -> crate::error::Result<Vec<PathRuleSet>> {
        Ok(self.store.server_settings().await?.path_rule_sets)
    }

    /// [`plan`].
    ///
    /// # Errors
    /// No files there, or too many.
    pub async fn plan(&self, user: UserId, scopes: &[FileScope], rules: &PathRules) -> Result<OpRow, OpError> {
        plan(self.store, user, scopes, rules).await
    }

    /// [`plan_into`].
    ///
    /// # Errors
    /// No files there, or too many; a library without a folder.
    pub async fn plan_into(&self, user: UserId, scopes: &[FileScope], library: LibraryId) -> Result<OpRow, OpError> {
        plan_into(self.store, user, scopes, library).await
    }

    /// The library the move `uuid` takes songs into from another; `None` for one within a library.
    ///
    /// # Errors
    /// The store can't be read.
    pub async fn moves_into(&self, uuid: &str) -> crate::error::Result<Option<String>> {
        Ok(self.store.moves_into(uuid).await?)
    }

    /// The newest moves from one library to another.
    ///
    /// # Errors
    /// The store can't be read.
    pub async fn between_libraries(&self, limit: u32) -> crate::error::Result<Vec<OpRow>> {
        let mut out = Vec::new();
        for uuid in self.store.moves_between_libraries(limit).await? {
            out.extend(over_all(self.store.library_op(&uuid)).await?);
        }
        Ok(out)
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

/// [`Scans::move_files`] without its scan, waited for.
#[cfg(test)]
pub(super) async fn apply(store: &Store, uuid: &str, plan_hash: &str) -> Result<OpRow, OpError> {
    let op = begin(store, OpKind::FileMove, uuid, plan_hash).await?;
    run(store, &op, || false).await?;
    store.library_op_row(op.id).await?.ok_or(OpError::NotFound)
}

#[cfg(test)]
pub(super) async fn undo_plan(store: &Store, user: UserId, uuid: &str) -> Result<OpRow, OpError> {
    way_back(store, user, uuid).await
}

/// [`Scans::take_back_moves`], waited for.
#[cfg(test)]
pub(super) async fn undo(store: &Store, user: UserId, uuid: &str) -> Result<OpRow, OpError> {
    let plan = way_back(store, user, uuid).await?;
    apply(store, &plan.uuid, &plan.plan_hash).await
}
