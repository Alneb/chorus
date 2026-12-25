//! Where the files chorus downloaded belong, which is where a download of them would go now, and the names
//! that stay because they differ from the asked ones only in characters some disks don't take
//! (docs/design/TAGS-AND-RENAMER.md §Downloads, §Characters).

use std::collections::HashSet;

use chorus_domain::download::source_in;
use chorus_domain::id::LibraryDirId;
use chorus_domain::name::{looks_hidden, says_the_same};
use chorus_domain::naming::{Field, NamePattern};
use chorus_store::{IndexedFile, Store};

use super::company::Folders;
use super::disk::taken;
use super::moves::{Draft, name, stem};
use super::ops::OpError;
use crate::downloads;

/// Where downloads go now.
#[derive(Debug)]
struct Target {
    dir: LibraryDirId,
    /// The folders of the download folder in its library directory.
    inside: Vec<String>,
    pattern: NamePattern,
}

/// What is known of downloads for a whole plan.
#[derive(Debug)]
pub(super) struct Downloads {
    /// `Err`: why there is no folder for them now.
    to: Result<Target, String>,
    files: HashSet<i64>,
}

/// Where a file belongs.
#[derive(Debug)]
pub(super) struct Wanted {
    pub to: String,
    /// Its parts before they were made safe for every disk.
    pub said: Vec<String>,
}

impl Downloads {
    pub(super) async fn known(store: &Store) -> Result<Self, OpError> {
        let settings = store.library_settings().await?;
        let folder = downloads::folder(&store.library_dirs().await?, settings.download_dir.as_deref());
        let to = folder.map_err(|e| e.to_string()).map(|f| Target {
            dir: f.dir(),
            inside: f.inside().iter().map(|p| p.to_string_lossy().into_owned()).collect(),
            pattern: settings.download_pattern(),
        });
        Ok(Self { to, files: store.downloaded_files().await? })
    }

    /// Whether chorus downloaded this file and nobody put it elsewhere since: it lies in a folder named
    /// after a service, as downloads do unless the pattern names none.
    pub(super) fn has(&self, f: &IndexedFile, path: &str) -> bool {
        let named = |p: &NamePattern| p.uses(Field::Source) || p.uses(Field::Root);
        self.files.contains(&f.file)
            && (source_in(path).is_some() || self.to.as_ref().is_ok_and(|to| !named(&to.pattern)))
    }

    /// Where a download of this file's song would go now; `Err`: why that can't be said.
    pub(super) async fn place(
        &self,
        store: &Store,
        f: &IndexedFile,
        ending: &str,
    ) -> Result<Result<Wanted, String>, OpError> {
        let to = match &self.to {
            Ok(to) if to.dir == f.dir => to,
            Ok(_) => return Ok(Err("downloads go to another music folder".into())),
            Err(why) => return Ok(Err(why.clone())),
        };
        let Some(track) = store.track_of_file(f.file).await? else {
            return Ok(Err("the library has no song for it".into()));
        };
        let track = downloads::named(store, track).await?;
        let own = f.at.path().root_dir().unwrap_or_default();
        let place = downloads::place(store, &to.pattern, &track, own).await?;
        let mut parts = to.inside.clone();
        parts.push(place.at.display(ending));
        let said = to.inside.iter().cloned().chain(place.said).collect();
        Ok(Ok(Wanted { to: parts.join("/"), said }))
    }
}

/// Whether `path` is where `to` says but for the ` (2)` a download gets when its name was taken.
pub(super) fn is_numbered(path: &str, to: &str) -> bool {
    let folder = |p: &str| p.rsplit_once('/').map(|(f, _)| f.to_owned());
    let number = stem(name(path)).strip_prefix(stem(name(to))).and_then(|r| r.strip_prefix(" (")?.strip_suffix(')'));
    folder(path) == folder(to) && number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Where a file goes when names stay that already say what is asked, but for capitals and characters some
/// disks don't take: its own folders and name, and for the folders it comes to, those that are there.
/// Else two songs of an album could end up in two folders of one name.
pub(super) fn as_they_are(d: &Draft, to: &str, said: &[String], folders: &mut Folders) -> String {
    let own: Vec<&str> = d.path.split('/').collect();
    let asked: Vec<&str> = to.split('/').collect();
    if asked.len() != said.len() {
        return to.to_owned();
    }
    let last = asked.len() - 1;
    let mut out: Vec<String> = Vec::with_capacity(asked.len());
    let mut at = d.f.at.dir().as_path().to_owned();
    // Still in the file's own folders.
    let mut home = true;
    for (n, part) in asked[..last].iter().enumerate() {
        let same = |is: &str| says_the_same(is, &said[n]);
        let mine = own[..own.len() - 1].get(n).filter(|_| home);
        let chosen = if let Some(mine) = mine.filter(|m| same(m)) {
            (*mine).to_owned()
        } else if taken(&at.join(part)) {
            (*part).to_owned()
        } else {
            let there = folders.get(&at).folders.iter().find(|f| same(f) && !looks_hidden(f));
            there.cloned().unwrap_or_else(|| (*part).to_owned())
        };
        home = mine.is_some_and(|m| *m == chosen);
        at.push(&chosen);
        out.push(chosen);
    }
    let own_name = name(&d.path);
    let keeps = says_the_same(stem(own_name), &said[last]);
    out.push(if keeps { own_name } else { asked[last] }.to_owned());
    out.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_of_a_name_is_in_its_place() {
        assert!(is_numbered("A/B/Intro (2).opus", "A/B/Intro.opus"));
        for not in ["A/B/Intro (x).opus", "A/C/Intro (2).opus", "A/B/Intro 2.opus", "A/B/Intro ().opus"] {
            assert!(!is_numbered(not, "A/B/Intro.opus"), "{not}");
        }
    }
}
