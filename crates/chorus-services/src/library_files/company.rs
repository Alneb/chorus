//! What goes with the songs that move (docs/design/TAGS-AND-RENAMER.md §What goes with a song): a song's lyrics beside
//! it, and an album's pictures, logs and booklets once all its songs go to one place, those above its
//! disc folders and in its scans folder too. What stays behind is said.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use chorus_domain::library_file::LibraryFile;
use chorus_domain::library_op::Beside;

use super::disk::taken;
use super::moves::{Draft, folder, name, stem, within};

/// Pictures, rip logs and booklets, which go with an album's folder.
const FOLDER_FILES: [&str; 11] = ["jpg", "jpeg", "png", "webp", "gif", "bmp", "log", "nfo", "pdf", "accurip", "md5"];

/// What lies in a folder on disk.
#[derive(Debug, Default)]
pub(super) struct Folder {
    pub names: Vec<String>,
    pub folders: Vec<String>,
    /// What its `.cue` files say, which name the audio files they cut.
    pub cues: String,
}

impl Folder {
    fn audio(&self) -> impl Iterator<Item = &String> {
        self.names.iter().filter(|n| LibraryFile::of_path(Path::new(n)) == Some(LibraryFile::Audio))
    }

    /// Only pictures, booklets and the like: a folder of scans.
    fn is_art(&self) -> bool {
        !self.names.is_empty() && self.folders.is_empty() && self.names.iter().all(|n| goes_along(n))
    }
}

/// The folders looked at, by their absolute path.
#[derive(Debug, Default)]
pub(super) struct Folders(HashMap<PathBuf, Folder>);

impl Folders {
    pub(super) fn get(&mut self, dir: &Path) -> &Folder {
        self.0.entry(dir.to_owned()).or_insert_with(|| {
            let mut out = Folder::default();
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let Ok(kind) = e.file_type() else { continue };
                let Ok(name) = e.file_name().into_string() else { continue };
                if kind.is_dir() {
                    out.folders.push(name);
                    continue;
                }
                if !kind.is_file() {
                    continue;
                }
                if ending(&name).eq_ignore_ascii_case("cue") {
                    out.cues.push_str(&String::from_utf8_lossy(&std::fs::read(e.path()).unwrap_or_default()));
                    out.cues.push('\n');
                }
                out.names.push(name);
            }
            out.names.sort_unstable();
            out.folders.sort_unstable();
            out
        })
    }
}

fn ending(name: &str) -> &str {
    name.rsplit_once('.').map_or("", |(_, e)| e)
}

fn goes_along(name: &str) -> bool {
    FOLDER_FILES.contains(&ending(name).to_lowercase().as_str())
}

/// `CD1`, `Disc 2`, `disk-03`: a part of an album, not an album.
fn is_disc(name: &str) -> bool {
    let name = name.to_lowercase();
    ["cd", "disc", "disk", "disco"].iter().filter_map(|w| name.strip_prefix(w)).any(|rest| {
        let number = rest.trim_start_matches([' ', '-', '_', '.']);
        let digits = number.chars().take_while(char::is_ascii_digit).count();
        (1..=2).contains(&digits) && !number[digits..].starts_with(char::is_alphanumeric)
    })
}

/// The lyrics files beside the song `own`: `song.lrc`, `song.en.lrc`, `song.txt`.
pub(super) fn lyrics_of(own: &str, names: &[String]) -> Vec<String> {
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

/// The songs that leave one folder.
#[derive(Debug, Default)]
struct Leaving {
    /// The last of them: its draft, and its turn.
    last: usize,
    turn: usize,
    songs: HashSet<String>,
    to: HashSet<String>,
}

/// Where an album's own files go, and with which song.
struct Trip {
    root: PathBuf,
    /// The folder they are in, in the library directory; the same with `to`.
    old: String,
    to: String,
    last: usize,
}

/// The names given away so far.
#[derive(Default)]
struct Names {
    gone: HashSet<PathBuf>,
    new: HashSet<PathBuf>,
}

/// Give each song its lyrics files, and the last song to leave a folder the folder's own files, when
/// all its songs go to one place.
pub(super) fn company(drafts: &mut [Draft], order: &[usize], folders: &mut Folders) {
    // In the order of the folders, so that one plan is always the same plan.
    let mut left: BTreeMap<PathBuf, Leaving> = BTreeMap::new();
    let mut names = Names::default();
    for (turn, n) in order.iter().enumerate() {
        let d = &mut drafts[*n];
        let Some(to) = d.goes().map(str::to_owned) else { continue };
        let root = d.f.at.dir().as_path().to_owned();
        let from_folder = root.join(folder(&d.path));
        let own = name(&d.path).to_owned();
        for words in lyrics_of(&own, &folders.get(&from_folder).names) {
            let target = within(folder(&to), &format!("{}{}", stem(name(&to)), &words[stem(&own).len()..]));
            if names.gone.insert(from_folder.join(&words)) && names.new.insert(root.join(&target)) {
                d.beside.push(Beside { from: within(folder(&d.path), &words), to: target });
            }
        }
        let entry = left.entry(from_folder).or_default();
        (entry.last, entry.turn) = (*n, turn);
        entry.songs.insert(own);
        entry.to.insert(folder(&to).to_owned());
    }
    // A folder some songs stay in keeps its files.
    left.retain(|from, l| folders.get(from).audio().all(|n| l.songs.contains(n)));

    let trips: Vec<Trip> = left.values().filter_map(|l| trip(&drafts[l.last], l)).collect();
    let above = discs(&left, drafts, folders);
    for t in trips.iter().chain(&above) {
        take(t, drafts, folders, &mut names);
    }
    for l in left.values() {
        remains(l.last, drafts, folders, &names);
    }
    for t in &above {
        remains_in(&t.root.join(&t.old), t.last, drafts, folders, &names);
    }
}

fn trip(d: &Draft, l: &Leaving) -> Option<Trip> {
    let to = l.to.iter().next().filter(|_| l.to.len() == 1)?.clone();
    let old = folder(&d.path).to_owned();
    // The library's own top is no album's folder.
    (to != old && !old.is_empty()).then(|| Trip { root: d.f.at.dir().as_path().to_owned(), old, to, last: l.last })
}

/// The folders whose songs are all in disc folders that leave for one album.
fn discs(left: &BTreeMap<PathBuf, Leaving>, drafts: &[Draft], folders: &mut Folders) -> Vec<Trip> {
    let mut by: BTreeMap<PathBuf, Vec<&Leaving>> = BTreeMap::new();
    for (from, l) in left {
        let is_disc = from.file_name().is_some_and(|n| is_disc(&n.to_string_lossy()));
        if let Some(album) = from.parent().filter(|_| is_disc) {
            by.entry(album.to_owned()).or_default().push(l);
        }
    }
    let mut out = Vec::new();
    for (album, parts) in by {
        let Some(l) = parts.iter().max_by_key(|l| l.turn) else { continue };
        let d = &drafts[l.last];
        let old = folder(folder(&d.path)).to_owned();
        let here = folders.get(&album);
        let subfolders = here.folders.clone();
        let loose = here.audio().count();
        let whole = loose == 0
            && subfolders.iter().map(|s| album.join(s)).all(|s| left.contains_key(&s) || folders.get(&s).is_art());
        let to: HashSet<&str> = parts.iter().flat_map(|l| l.to.iter().map(String::as_str)).collect();
        let up: HashSet<&str> = to.iter().map(|t| folder(t)).collect();
        // One folder for all the discs, or one for each in the same album folder.
        let to = if to.len() > 1 && to.iter().all(|t| is_disc(name(t))) { up } else { to };
        let Some(to) = to.iter().next().filter(|t| to.len() == 1 && !t.is_empty()) else { continue };
        if whole && !old.is_empty() && *to != old {
            out.push(Trip { root: d.f.at.dir().as_path().to_owned(), old, to: (*to).to_owned(), last: l.last });
        }
    }
    out
}

/// Take a folder's own files along, and those of the scans folders in it.
fn take(t: &Trip, drafts: &mut [Draft], folders: &mut Folders, names: &mut Names) {
    let mut from_to = vec![(t.old.clone(), t.to.clone())];
    for sub in folders.get(&t.root.join(&t.old)).folders.clone() {
        if folders.get(&t.root.join(&t.old).join(&sub)).is_art() {
            from_to.push((within(&t.old, &sub), within(&t.to, &sub)));
        }
    }
    for (old, to) in from_to {
        for file in folders.get(&t.root.join(&old)).names.iter().filter(|n| goes_along(n)) {
            let (from, target) = (t.root.join(&old).join(file), t.root.join(&to).join(file));
            if !names.gone.contains(&from) && !taken(&target) && names.new.insert(target) {
                names.gone.insert(from);
                drafts[t.last].beside.push(Beside { from: within(&old, file), to: within(&to, file) });
            }
        }
    }
}

/// Say what stays in a folder all songs leave.
fn remains(last: usize, drafts: &mut [Draft], folders: &mut Folders, names: &Names) {
    let d = &drafts[last];
    let from = d.f.at.dir().as_path().join(folder(&d.path));
    // Renamed where they are, or at the library's top: nothing is left alone there.
    if folder(&d.path).is_empty() || d.goes().map(folder) == Some(folder(&d.path)) {
        return;
    }
    remains_in(&from, last, drafts, folders, names);
}

fn remains_in(from: &Path, last: usize, drafts: &mut [Draft], folders: &mut Folders, names: &Names) {
    /// Named one by one.
    const NAMED: usize = 3;
    let here = folders.get(from);
    let audio: HashSet<&String> = here.audio().collect();
    let left: Vec<&str> = here
        .names
        .iter()
        .filter(|n| !audio.contains(n) && !names.gone.contains(&from.join(n)))
        .map(String::as_str)
        .collect();
    if left.is_empty() {
        return;
    }
    let mut said = left.iter().take(NAMED).copied().collect::<Vec<_>>().join(", ");
    if left.len() > NAMED {
        said = format!("{said} and {} more", left.len() - NAMED);
    }
    let d = &mut drafts[last];
    let before = d.note.take().map(|n| format!("{n}, {said}"));
    d.note = Some(before.unwrap_or_else(|| format!("stays in the old folder: {said}")));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disc_folder_is_told_from_an_album() {
        for disc in ["CD1", "cd 2", "Disc 03", "disk-1", "Disc 1 - The Beginning", "Disco 2"] {
            assert!(is_disc(disc), "{disc}");
        }
        for album in ["Discovery", "CD", "Disc", "Disco 2000", "cd1990", "Discs of Tron"] {
            assert!(!is_disc(album), "{album}");
        }
    }
}
