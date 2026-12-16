//! PyPI: the newest release of each package the extractor needs, and a download that is only
//! kept when its SHA-256 matches the one PyPI publishes (DISCOVERY.md §5 step 3). A release with
//! no published digest, or no pure-Python wheel, is a failed install, never a guess.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::UpdateError;

/// The three packages of an extractor environment. Their own dependencies come pinned from the
/// repository (`extract/requirements-deps.txt`); only these move with the updater.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Package {
    YtDlp,
    YtMusicApi,
    YtDlpEjs,
}

impl Package {
    /// In the order an environment's name lists them.
    pub const ALL: [Self; 3] = [Self::YtDlp, Self::YtMusicApi, Self::YtDlpEjs];

    pub const fn pypi_name(self) -> &'static str {
        match self {
            Self::YtDlp => "yt-dlp",
            Self::YtMusicApi => "ytmusicapi",
            Self::YtDlpEjs => "yt-dlp-ejs",
        }
    }
}

/// A release version as PyPI spells it (PEP 440 shape: starts with a digit, then digits,
/// letters and `.+!_-`). Validated because it becomes part of a directory name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PkgVersion(String);

impl PkgVersion {
    pub fn parse(s: &str) -> Result<Self, UpdateError> {
        let ok = (1..=40).contains(&s.len())
            && s.starts_with(|c: char| c.is_ascii_digit())
            && s.chars().all(|c| c.is_ascii_alphanumeric() || ".+!_".contains(c))
            && !s.contains("..");
        if ok { Ok(Self(s.to_owned())) } else { Err(UpdateError::Pypi(format!("not a release version: {s:?}"))) }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The numbers of it, to say which of two is newer: yt-dlp's are dates, and a nightly's has the
    /// time after it (`2026.12.14.235905.dev0`).
    pub fn numbers(&self) -> Vec<u64> {
        self.0.split('.').map_while(|n| n.parse().ok()).collect()
    }
}

impl TryFrom<String> for PkgVersion {
    type Error = UpdateError;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        Self::parse(&s)
    }
}

impl From<PkgVersion> for String {
    fn from(v: PkgVersion) -> Self {
        v.0
    }
}

impl fmt::Display for PkgVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A SHA-256 digest (PyPI publishes it as 64 hex digits).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sha256Hex([u8; 32]);

impl Sha256Hex {
    pub fn parse(s: &str) -> Option<Self> {
        let bytes = hex::decode(s).ok()?;
        Some(Self(bytes.try_into().ok()?))
    }

    pub fn of(data: &[u8]) -> Self {
        Self(Sha256::digest(data).into())
    }
}

impl fmt::Display for Sha256Hex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex::encode(self.0))
    }
}

/// One package's newest release and the wheel to install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub package: Package,
    pub version: PkgVersion,
    pub filename: String,
    pub url: String,
    pub sha256: Sha256Hex,
}

#[derive(Deserialize)]
struct Project {
    info: Info,
    #[serde(default)]
    urls: Vec<File>,
    /// Every version's files, pre-releases too.
    #[serde(default)]
    releases: BTreeMap<String, Vec<File>>,
}

#[derive(Deserialize)]
struct Info {
    version: String,
}

#[derive(Deserialize)]
struct File {
    filename: String,
    url: String,
    packagetype: String,
    #[serde(default)]
    yanked: bool,
    #[serde(default)]
    digests: Digests,
}

#[derive(Deserialize, Default)]
struct Digests {
    sha256: Option<String>,
}

/// A wheel any CPython can install: `…-py3-none-any.whl` (all three packages ship one). Chosen
/// by the filename's shape, not a list of names.
fn pure_wheel(name: &str) -> bool {
    name.ends_with("-none-any.whl") && name.contains("-py3")
}

/// Which of a package's releases to take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Stable,
    /// yt-dlp's build of last night (a pre-release on PyPI, by the same publisher), which has the fix
    /// for a change at YouTube days before a stable release does. The other packages stay stable.
    Nightly,
}

/// PyPI's JSON API (`<index>/pypi/<name>/json`).
#[derive(Debug, Clone)]
pub struct Pypi {
    http: reqwest::Client,
    index: String,
}

impl Pypi {
    pub const DEFAULT_INDEX: &'static str = "https://pypi.org";

    pub fn new(http: reqwest::Client, index: &str) -> Self {
        Self { http, index: index.trim_end_matches('/').to_owned() }
    }

    /// The newest release of `package` on `channel` (the stable one is PyPI's `info.version`, which
    /// skips pre-releases) and its pure-Python wheel.
    pub async fn latest(&self, package: Package, channel: Channel) -> Result<Release, UpdateError> {
        let url = format!("{}/pypi/{}/json", self.index, package.pypi_name());
        let p: Project = self
            .http
            .get(&url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| UpdateError::Pypi(format!("{}: {e}", package.pypi_name())))?
            .json()
            .await
            .map_err(|e| UpdateError::Pypi(format!("{}: {e}", package.pypi_name())))?;
        let nightly = (channel == Channel::Nightly && package == Package::YtDlp)
            .then(|| {
                let versions =
                    p.releases.into_iter().filter_map(|(v, files)| Some((PkgVersion::parse(&v).ok()?, files)));
                versions.max_by_key(|(v, _)| v.numbers())
            })
            .flatten();
        let (version, files) = match nightly {
            Some(newest) => newest,
            None => (PkgVersion::parse(&p.info.version)?, p.urls),
        };
        let wheel = files
            .into_iter()
            .find(|f| f.packagetype == "bdist_wheel" && !f.yanked && pure_wheel(&f.filename))
            .ok_or_else(|| UpdateError::Pypi(format!("{} {version}: no pure-Python wheel", package.pypi_name())))?;
        let sha256 = wheel
            .digests
            .sha256
            .as_deref()
            .and_then(Sha256Hex::parse)
            .ok_or_else(|| UpdateError::Verify(format!("{}: PyPI publishes no SHA-256 for it", wheel.filename)))?;
        Ok(Release { package, version, filename: wheel.filename, url: wheel.url, sha256 })
    }

    /// Download `r` into `dir` and check its digest; a mismatch deletes nothing but never
    /// writes the file either.
    pub async fn download(&self, r: &Release, dir: &Path) -> Result<PathBuf, UpdateError> {
        // The filename becomes a path: it must be one plain component.
        if r.filename.contains(['/', '\\']) || r.filename.starts_with('.') {
            return Err(UpdateError::Pypi(format!("odd wheel name {:?}", r.filename)));
        }
        let body = self
            .http
            .get(&r.url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| UpdateError::Pypi(format!("{}: {e}", r.filename)))?
            .bytes()
            .await
            .map_err(|e| UpdateError::Pypi(format!("{}: {e}", r.filename)))?;
        let got = Sha256Hex::of(&body);
        if got != r.sha256 {
            return Err(UpdateError::Verify(format!("{}: SHA-256 {got}, PyPI says {}", r.filename, r.sha256)));
        }
        let path = dir.join(&r.filename);
        tokio::fs::write(&path, &body).await.map_err(|e| UpdateError::Io(format!("{}: {e}", path.display())))?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_and_wheels_are_checked_by_shape() {
        assert!(PkgVersion::parse("2026.12.6").is_ok());
        assert!(PkgVersion::parse("1.12.4").is_ok());
        for bad in ["", "v1", "1/2", "../1", "1..2", "1 2"] {
            assert!(PkgVersion::parse(bad).is_err(), "{bad}");
        }
        let numbers = |v: &str| PkgVersion::parse(v).unwrap().numbers();
        assert!(numbers("2026.12.14.235905.dev0") > numbers("2026.12.12"), "a later night");
        assert!(numbers("2026.12.16") > numbers("2026.12.14.235905.dev0"), "the stable release after it");
        assert!(pure_wheel("yt_dlp-2026.12.6-py3-none-any.whl"));
        assert!(!pure_wheel("brotli-1.2.1-cp314-cp314-manylinux_2_17_x86_64.whl"));
        let h = Sha256Hex::of(b"abc");
        assert_eq!(Sha256Hex::parse(&h.to_string()), Some(h));
        assert_eq!(Sha256Hex::parse("abcd"), None);
    }
}
