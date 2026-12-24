//! CUE sheets in a scan [G-060] (docs/design/STORE.md): which audio files one divides into songs, and what each song is
//! called. A sheet is a file like any other: one that is unchanged beside unchanged audio isn't even read. One that is
//! new, edited or gone has the audio it speaks of read again, which divides the file, or makes it one song again.
//!
//! A sheet that can't be used says so and changes nothing. It isn't written down, so it is read and reported by
//! every scan until it is put right, like audio that can't be read.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use chorus_domain::catalog::CreditRole;
use chorus_domain::cue::{self, CueError, CuePart, Sheet, SheetTrack};
use chorus_domain::genre;
use chorus_domain::id::{Isrc, LibraryDirId};
use chorus_domain::library_file::LibraryFile;
use chorus_domain::path::LibRoot;
use chorus_domain::release::PartialDate;
use chorus_domain::time::DurationMs;
use chorus_store::{AlbumFrom, FileFingerprint, FilePart, ScanCounts, ScanId, TagFacts};
use tracing::{info, warn};

use super::walk::{self, Found};
use super::{ScanError, Scanner, credit};

/// No sheet is this long; something else is only called one.
const LONGEST: u64 = 1 << 20;

/// What the walk and the index know, for telling what became of the sheets.
pub(super) struct Library<'a> {
    pub(super) audio: &'a [Found],
    pub(super) known: &'a HashMap<String, FileFingerprint>,
    pub(super) unread: &'a [String],
    pub(super) walk_complete: bool,
}

impl Library<'_> {
    fn changed(&self, f: &Found) -> bool {
        self.known.get(&f.key) != Some(&f.fp)
    }

    /// The folders in which a sheet is gone; `sheets`: those that are here.
    fn without_their_sheet(&self, sheets: &[Found]) -> HashSet<String> {
        if !self.walk_complete {
            return HashSet::new();
        }
        let here: HashSet<&str> = sheets.iter().map(|s| s.key.as_str()).collect();
        let is_gone = |key: &str| {
            LibraryFile::of_path(Path::new(key)) == Some(LibraryFile::Cue)
                && !here.contains(key)
                && !self.unread.iter().any(|place| walk::is_in(key, place))
        };
        self.known.keys().filter(|key| is_gone(key)).map(|key| folder(key).to_owned()).collect()
    }
}

/// The sheet that divides an audio file.
#[derive(Debug, Clone)]
pub(super) struct Division {
    sheet: Arc<Sheet>,
    /// Which of the sheet's files it is.
    file: usize,
    /// The sheet's own path, for messages.
    from: String,
    /// Its place among the files of one album, when nothing says which disc each is.
    disc: Option<u32>,
}

/// A name in pieces by which "CD2" comes before "CD10": words, each with the number after it.
fn in_number_order(name: &str) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let mut rest = name.to_lowercase();
    while !rest.is_empty() {
        let number = rest.find(|c: char| c.is_ascii_digit()).unwrap_or(rest.len());
        let after = rest[number..].find(|c: char| !c.is_ascii_digit()).map_or(rest.len(), |n| number + n);
        out.push((rest[..number].to_owned(), rest[number..after].parse().unwrap_or(0)));
        rest.drain(..after);
    }
    out
}

/// Several long files in one folder whose sheets name the same album and no disc, and begin to count again: they are its
/// discs, in the order of their names. The same songs twice (an album as FLAC and as WAV) are no two discs.
fn tell_discs(of: &mut HashMap<String, Division>) {
    let mut albums: HashMap<(String, String), Vec<String>> = HashMap::new();
    for (key, d) in of.iter() {
        if let Some(title) = d.sheet.title.as_deref().filter(|_| d.sheet.disc.is_none()) {
            albums.entry((folder(key).to_owned(), title.to_lowercase())).or_default().push(key.clone());
        }
    }
    for mut keys in albums.into_values().filter(|keys| keys.len() > 1) {
        keys.sort_by_cached_key(|key| in_number_order(stem(key)));
        let tracks: Vec<&[SheetTrack]> = keys.iter().filter_map(|k| of.get(k)).map(Division::tracks).collect();
        let first = |t: &[SheetTrack]| t.first().map(|t| t.number);
        let names = |t: &[SheetTrack]| t.iter().map(|t| (t.number, t.title.clone(), t.start)).collect::<Vec<_>>();
        let counts_again = tracks.iter().all(|t| first(t) == first(tracks[0]));
        let twice = tracks.iter().enumerate().any(|(n, t)| tracks[..n].iter().any(|other| names(other) == names(t)));
        if counts_again && !twice {
            for (disc, key) in (1..).zip(&keys) {
                if let Some(d) = of.get_mut(key) {
                    d.disc = Some(disc);
                }
            }
        }
    }
}

/// What the sheets say.
#[derive(Debug, Default)]
pub(super) struct Cues {
    /// By the audio file's key.
    pub(super) of: Arc<HashMap<String, Division>>,
    /// Unchanged audio files to read again, for what became of their sheet.
    pub(super) again: HashSet<String>,
    /// New and changed sheets, to be written down once the audio is.
    pub(super) read: Vec<Found>,
}

/// The folder part of a library key.
fn folder(key: &str) -> &str {
    key.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn name(key: &str) -> &str {
    key.rsplit_once('/').map_or(key, |(_, name)| name)
}

fn stem(key: &str) -> &str {
    let name = name(key);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

fn by_folder(files: &[Found]) -> HashMap<&str, Vec<&Found>> {
    let mut out: HashMap<&str, Vec<&Found>> = HashMap::new();
    for f in files {
        out.entry(folder(&f.key)).or_default().push(f);
    }
    out
}

fn read_sheet(root: &LibRoot, f: &Found) -> Result<Sheet, String> {
    let at = |e: &dyn std::fmt::Display| format!("{}: {e}", f.key);
    if f.fp.size > LONGEST {
        return Err(at(&"too long for a CUE sheet"));
    }
    let bytes = std::fs::read(root.join(&f.rel)).map_err(|e| at(&e))?;
    cue::parse(&cue::decode(&bytes)).map_err(|e| at(&e))
}

impl Scanner {
    /// Read the sheets that matter to this scan, and tell which audio files they make it read.
    pub(super) async fn cues(
        &self,
        (dir, scan): (LibraryDirId, ScanId),
        sheets: Vec<Found>,
        lib: Library<'_>,
        counts: &mut ScanCounts,
    ) -> Result<Cues, ScanError> {
        // Where a sheet's word changed, by folder: a sheet only speaks of files beside it.
        let mut news = lib.without_their_sheet(&sheets);
        if sheets.is_empty() && news.is_empty() {
            return Ok(Cues::default());
        }
        let busy: HashSet<String> = sheets
            .iter()
            .chain(lib.audio)
            .filter(|f| lib.changed(f))
            .map(|f| folder(&f.key).to_owned())
            .chain(news.iter().cloned())
            .collect();
        let (to_read, idle): (Vec<Found>, Vec<Found>) = sheets.into_iter().partition(|s| busy.contains(folder(&s.key)));
        let mut seen: Vec<String> = idle.into_iter().map(|s| s.key).collect();
        info!(stage = "cue", to_read = to_read.len(), unchanged = seen.len(), "reading CUE sheets");
        let beside = by_folder(lib.audio);
        let (mut of, mut broken, mut new) = (HashMap::new(), HashSet::new(), Vec::new());
        for (sheet, f) in self.read_sheets(to_read).await {
            let is_new = lib.changed(&f);
            let sheet = match sheet {
                Ok(sheet) => Arc::new(sheet),
                Err(e) => {
                    warn!(stage = "cue", error = %e, "could not use a CUE sheet; it changes nothing");
                    counts.errors += 1;
                    broken.insert(folder(&f.key).to_owned());
                    if lib.known.contains_key(&f.key) {
                        seen.push(f.key);
                    }
                    continue;
                }
            };
            let audio = beside.get(folder(&f.key)).map_or(&[][..], Vec::as_slice);
            let missing = divided_by(&sheet, &f.key, audio, &mut of);
            if is_new {
                for file in missing {
                    warn!(stage = "cue", sheet = %f.key, file, "a CUE sheet names a file that isn't beside it");
                    counts.errors += 1;
                }
                news.insert(folder(&f.key).to_owned());
                new.push(f);
            } else {
                seen.push(f.key);
            }
        }
        tell_discs(&mut of);
        let divided: HashSet<String> =
            if news.is_empty() { HashSet::new() } else { self.store.divided_files(dir).await?.into_iter().collect() };
        let reread = |f: &&Found| {
            let at = folder(&f.key);
            // Which file a broken sheet is of can't be told: what is divided beside it stays so.
            news.contains(at)
                && !lib.changed(f)
                && (of.contains_key(&f.key) || divided.contains(&f.key) && !broken.contains(at))
        };
        let again = lib.audio.iter().filter(reread).map(|f| f.key.clone()).collect();
        self.touch(scan, &seen).await?;
        Ok(Cues { again, of: Arc::new(of), read: new })
    }

    async fn read_sheets(&self, sheets: Vec<Found>) -> Vec<(Result<Sheet, String>, Found)> {
        let root = Arc::clone(&self.root);
        tokio::task::spawn_blocking(move || sheets.into_iter().map(|f| (read_sheet(&root, &f), f)).collect())
            .await
            .unwrap_or_else(|e| {
                warn!(stage = "cue", error = %e, "the CUE sheet reader failed");
                Vec::new()
            })
    }

    /// These sheets are known from now on. After the audio they speak of: a scan that was stopped before does it again.
    pub(super) async fn keep_sheets(&self, scan: ScanId, sheets: &[Found]) -> Result<(), ScanError> {
        if sheets.is_empty() {
            return Ok(());
        }
        let mut tx = self.store.write().await?;
        for f in sheets {
            tx.upsert_sheet(scan, &f.rel, f.fp).await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

/// Note which of the files `beside` the sheet at `key` it divides. Returns the names of those that aren't there.
fn divided_by(sheet: &Arc<Sheet>, key: &str, beside: &[&Found], of: &mut HashMap<String, Division>) -> Vec<String> {
    let names: Vec<&str> = beside.iter().map(|a| name(&a.key)).collect();
    let mut missing = Vec::new();
    for (n, file) in sheet.files.iter().enumerate().filter(|(_, f)| f.is_divided()) {
        let Some(audio) = file.found_among(&names, name(key), sheet.files.len() == 1).map(|i| beside[i]) else {
            missing.push(file.name.clone());
            continue;
        };
        // Of several sheets for one file, the one called like it, else the first.
        let own = stem(key).eq_ignore_ascii_case(stem(&audio.key));
        if own || !of.contains_key(&audio.key) {
            of.insert(
                audio.key.clone(),
                Division { sheet: Arc::clone(sheet), file: n, from: key.to_owned(), disc: None },
            );
        }
    }
    missing
}

/// The sheet in a file's own tags, when it is of one file with several songs.
pub(super) fn embedded(text: &str, key: &str) -> Result<Option<Division>, CueError> {
    let sheet = cue::parse(text)?;
    let divides = matches!(sheet.files.as_slice(), [one] if one.is_divided());
    Ok(divides.then(|| Division { sheet: Arc::new(sheet), file: 0, from: key.to_owned(), disc: None }))
}

impl Division {
    fn tracks(&self) -> &[SheetTrack] {
        &self.sheet.files[self.file].tracks
    }

    /// The songs of the file, `length` long, whose own tags are `tags`. The error names the sheet.
    pub(super) fn parts(&self, length: Option<DurationMs>, tags: &TagFacts) -> Result<Vec<FilePart>, String> {
        let parts = self.sheet.files[self.file].parts(length).map_err(|e| format!("{}: {e}", self.from))?;
        let part =
            |p: CuePart<'_>| FilePart { start: p.start, end: p.end, duration: p.duration, tags: facts(self, &p, tags) };
        Ok(parts.into_iter().map(part).collect())
    }
}

/// What a song in a longer file is: what the sheet says, and what it doesn't say from the file's tags, but for what
/// those can only mean of the file as a whole.
fn facts(division: &Division, part: &CuePart<'_>, file: &TagFacts) -> TagFacts {
    let (sheet, track) = (&*division.sheet, part.track);
    let by = |name: &Option<String>| name.as_ref().map(|n| credit(std::slice::from_ref(n), &[], &[]));
    let mut edition = file.edition.clone();
    edition.number = None;
    if let Some(date) = sheet.date.as_deref().and_then(PartialDate::parse) {
        edition.date = Some(date);
    }
    if sheet.title.is_some() {
        edition.album_from = AlbumFrom::Tags;
    }
    let mut people = file.people.clone();
    people.extend(by(&track.songwriter).into_iter().flatten().map(|who| (CreditRole::Writer, who)));
    let genres = |g: &str| genre::split_genres(g).map(str::to_owned).collect();
    TagFacts {
        title: track.title.clone().unwrap_or_else(|| format!("Track {}", track.number)),
        artists: by(&track.performer).or_else(|| by(&sheet.performer)).unwrap_or_else(|| file.artists.clone()),
        album: sheet.title.clone().unwrap_or_else(|| file.album.clone()),
        album_artists: by(&sheet.performer).unwrap_or_else(|| file.album_artists.clone()),
        disc: sheet.disc.or(file.disc).or(division.disc),
        track: Some(track.number),
        edition,
        recording_mbid: None,
        release_mbid: file.release_mbid,
        isrcs: track.isrc.as_deref().and_then(|i| Isrc::parse(i).ok()).into_iter().collect(),
        people,
        genres: sheet.genre.as_deref().map_or_else(|| file.genres.clone(), genres),
    }
}
