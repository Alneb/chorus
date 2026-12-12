//! Where the updater keeps its environments and what it remembers (DISCOVERY.md §5 steps 1, 7–9):
//!
//! ```text
//! <data>/extract/envs/<yt-dlp>-<ytmusicapi>-<yt-dlp-ejs>/   one venv per version set
//! <data>/extract/current  -> envs/…                        the active one (atomic rename)
//! <data>/extract/previous -> envs/…                        the one rolled back to
//! ```
//!
//! The links are what runs. What the disk can't say (failed sets, the hold, the history) is in
//! the database (`extractor_env`, `extractor_hold`, `extractor_step`; owner, 2026-12-11),
//! reached through [`super::state::StateStore`].

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::UpdateError;
use super::pypi::{Package, PkgVersion};

/// The versions of one environment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvSpec {
    pub yt_dlp: PkgVersion,
    pub ytmusicapi: PkgVersion,
    pub yt_dlp_ejs: PkgVersion,
}

impl EnvSpec {
    pub fn version(&self, p: Package) -> &PkgVersion {
        match p {
            Package::YtDlp => &self.yt_dlp,
            Package::YtMusicApi => &self.ytmusicapi,
            Package::YtDlpEjs => &self.yt_dlp_ejs,
        }
    }

    pub fn name(&self) -> EnvName {
        EnvName(format!("{}-{}-{}", self.yt_dlp, self.ytmusicapi, self.yt_dlp_ejs))
    }
}

/// An environment's folder name under `envs/`. Built from validated versions, or read back
/// from the disk and checked to be one plain path component.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct EnvName(String);

impl EnvName {
    pub fn parse(s: &str) -> Option<Self> {
        let ok = !s.is_empty()
            && s.len() <= 130
            && !s.starts_with('.')
            && s.chars().all(|c| c.is_ascii_alphanumeric() || ".+!_-".contains(c));
        ok.then(|| Self(s.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for EnvName {
    type Error = String;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        Self::parse(&s).ok_or_else(|| format!("not an environment name: {s:?}"))
    }
}

impl From<EnvName> for String {
    fn from(v: EnvName) -> Self {
        v.0
    }
}

impl fmt::Display for EnvName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The updater's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub root: PathBuf,
}

fn io(path: &Path, e: &std::io::Error) -> UpdateError {
    UpdateError::Io(format!("{}: {e}", path.display()))
}

impl Layout {
    pub fn new(root: &Path) -> Self {
        Self { root: root.to_owned() }
    }

    pub fn envs(&self) -> PathBuf {
        self.root.join("envs")
    }

    pub fn env(&self, name: &EnvName) -> PathBuf {
        self.envs().join(name.as_str())
    }

    pub fn current_link(&self) -> PathBuf {
        self.root.join("current")
    }

    pub fn downloads(&self) -> PathBuf {
        self.root.join("downloads")
    }

    fn link(&self, which: &str) -> Option<EnvName> {
        let target = std::fs::read_link(self.root.join(which)).ok()?;
        EnvName::parse(target.file_name()?.to_str()?).filter(|n| self.env(n).is_dir())
    }

    /// The active environment, when the updater has one.
    pub fn current(&self) -> Option<EnvName> {
        self.link("current")
    }

    pub fn previous(&self) -> Option<EnvName> {
        self.link("previous")
    }

    /// Point `which` at `envs/<name>` atomically: a new link beside it, renamed over it.
    fn point(&self, which: &str, name: &EnvName) -> Result<(), UpdateError> {
        let tmp = self.root.join(format!(".{which}.new"));
        let _ = std::fs::remove_file(&tmp);
        let target = Path::new("envs").join(name.as_str());
        std::os::unix::fs::symlink(&target, &tmp).map_err(|e| io(&tmp, &e))?;
        let link = self.root.join(which);
        std::fs::rename(&tmp, &link).map_err(|e| io(&link, &e))
    }

    /// Make `name` current and what was current `previous`.
    pub fn swap_to(&self, name: &EnvName) -> Result<Option<EnvName>, UpdateError> {
        let old = self.current();
        if let Some(o) = old.as_ref().filter(|o| *o != name) {
            self.point("previous", o)?;
        }
        self.point("current", name)?;
        Ok(old)
    }

    /// Back to `previous`; the failed one stays on disk until the next prune.
    pub fn roll_back(&self) -> Result<Option<EnvName>, UpdateError> {
        let Some(prev) = self.previous() else { return Ok(None) };
        self.point("current", &prev)?;
        let _ = std::fs::remove_file(self.root.join("previous"));
        Ok(Some(prev))
    }

    /// Delete every environment but the current, the previous and a held one (§5 step 7).
    pub fn prune(&self, held: Option<&EnvName>) -> Vec<EnvName> {
        let keep = [self.current(), self.previous(), held.cloned()];
        let Ok(dir) = std::fs::read_dir(self.envs()) else { return Vec::new() };
        let mut gone = Vec::new();
        for e in dir.flatten() {
            let Some(name) = e.file_name().to_str().and_then(EnvName::parse) else { continue };
            if !keep.iter().flatten().any(|k| *k == name) && std::fs::remove_dir_all(e.path()).is_ok() {
                gone.push(name);
            }
        }
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swap_roll_back_and_prune_keep_the_links_consistent() {
        let dir = tempfile::tempdir().unwrap();
        let lay = Layout::new(dir.path());
        let [a, b, c] = ["1-1-1", "2-1-1", "3-1-1"].map(|n| EnvName::parse(n).unwrap());
        for n in [&a, &b, &c] {
            std::fs::create_dir_all(lay.env(n)).unwrap();
        }
        assert_eq!(lay.swap_to(&a).unwrap(), None);
        assert_eq!(lay.swap_to(&b).unwrap(), Some(a.clone()));
        assert_eq!((lay.current(), lay.previous()), (Some(b.clone()), Some(a.clone())));
        assert_eq!(lay.prune(None), vec![c.clone()], "neither current nor previous");
        assert_eq!(lay.roll_back().unwrap(), Some(a.clone()));
        assert_eq!((lay.current(), lay.previous()), (Some(a), None));
        assert!(EnvName::parse("../x").is_none() && EnvName::parse(".hidden").is_none());
    }
}
