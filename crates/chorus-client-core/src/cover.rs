//! Covers, fetched from the server and kept on disk (TUI.md §Cover art). Every client that shows
//! art needs the same: a fresh signed URL (the mirror keeps URLs without signatures, MIRROR.md),
//! the bytes, a cache that works offline, the decoded image and its accent ([`crate::accent`]).
//!
//! * **Key:** an edition (`ReleaseUid`): `/cover/{id}` serves an edition's cover. An album shows
//!   its default edition's; an artist one of its albums' (until artist images exist).
//! * **Fetch:** `GET /api/library/releases/{id}` answers a freshly signed `cover_url`; its body
//!   is fetched without the key (the signature is the credential).
//! * **Cache:** `<dir>/<edition>.img`, written atomically (temp file, rename). A cover the
//!   server doesn't have is remembered as `<edition>.none` for [`NEGATIVE_FOR`] (a later scan
//!   may find one). [`prune`] keeps the directory under a byte budget, oldest first.
//! * **Offline:** a cached cover loads without the network; an uncached one is an error the
//!   caller may retry later (never cached as "none").

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use chorus_domain::id::ReleaseUid;
use image::DynamicImage;
use thiserror::Error;

use crate::accent::{self, Rgb};
use crate::api::{Api, Failure};

/// How long "the server has no cover for this edition" is believed.
pub const NEGATIVE_FOR: Duration = Duration::from_secs(3600);
/// The cache's default budget.
pub const DEFAULT_BUDGET: u64 = 256 * 1024 * 1024;
/// The side of the thumbnail the accent is picked from (pixels).
const SAMPLE: u32 = 48;

#[derive(Debug, Error)]
pub enum CoverError {
    /// The server couldn't be asked (offline, refused): try again later.
    #[error(transparent)]
    Api(#[from] Failure),
    #[error("cover cache: {0}")]
    Io(#[from] std::io::Error),
    #[error("cover of {0} isn't an image: {1}")]
    Decode(ReleaseUid, String),
    #[error("cover task: {0}")]
    Task(String),
}

/// A decoded cover.
#[derive(Debug, Clone)]
pub struct Cover {
    pub edition: ReleaseUid,
    pub image: DynamicImage,
    /// The cached file (MPRIS art wants a `file://` URL).
    pub path: PathBuf,
    /// The cover's dominant colour, before any contrast adjustment ([`accent::pick`]).
    pub pick: Option<Rgb>,
}

/// The cover cache of one server.
#[derive(Debug, Clone)]
pub struct Covers {
    api: Api,
    dir: PathBuf,
}

impl Covers {
    pub fn new(api: Api, dir: PathBuf) -> Self {
        Self { api, dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn cached_path(&self, edition: ReleaseUid) -> PathBuf {
        self.dir.join(format!("{edition}.img"))
    }

    fn none_path(&self, edition: ReleaseUid) -> PathBuf {
        self.dir.join(format!("{edition}.none"))
    }

    /// The edition's cover: from the cache, else from the server (then cached). `Ok(None)`:
    /// the server has none.
    pub async fn load(&self, edition: ReleaseUid) -> Result<Option<Cover>, CoverError> {
        let path = self.cached_path(edition);
        let bytes = match read_if_exists(&path)? {
            Some(b) => b,
            None if recently(&self.none_path(edition)) => return Ok(None),
            None => {
                let Some(b) = self.fetch(edition).await? else {
                    write_atomically(&self.none_path(edition), b"")?;
                    return Ok(None);
                };
                write_atomically(&path, &b)?;
                b
            }
        };
        let decoded = tokio::task::spawn_blocking(move || decode(&bytes))
            .await
            .map_err(|e| CoverError::Task(e.to_string()))?
            .map_err(|e| CoverError::Decode(edition, e))?;
        let (image, pick) = decoded;
        Ok(Some(Cover { edition, image, path, pick }))
    }

    async fn fetch(&self, edition: ReleaseUid) -> Result<Option<Vec<u8>>, Failure> {
        let page = match self.api.release(edition).await {
            Ok(p) => p,
            Err(f) if f.is_not_found() => return Ok(None),
            Err(f) => return Err(f),
        };
        match page.edition.cover_url {
            Some(url) => self.api.fetch_signed(&url).await,
            None => Ok(None),
        }
    }
}

/// The image and the colour picked from a small thumbnail of it.
pub fn decode(bytes: &[u8]) -> Result<(DynamicImage, Option<Rgb>), String> {
    let image = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let pick = accent::pick(&sample(&image));
    Ok((image, pick))
}

/// The thumbnail's pixels, for [`accent::pick`].
pub fn sample(image: &DynamicImage) -> Vec<Rgb> {
    image.thumbnail(SAMPLE, SAMPLE).to_rgb8().pixels().map(|p| Rgb(p[0], p[1], p[2])).collect()
}

fn read_if_exists(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Whether `path` exists and is younger than [`NEGATIVE_FOR`].
fn recently(path: &Path) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .is_ok_and(|t| SystemTime::now().duration_since(t).unwrap_or_default() < NEGATIVE_FOR)
}

/// Write to a temp file beside `path`, then rename: a reader never sees half a cover.
fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// Delete the oldest cached files until the directory holds at most `budget` bytes. Answers
/// how many were deleted. A missing directory is empty.
pub fn prune(dir: &Path, budget: u64) -> std::io::Result<usize> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    let mut files = Vec::new();
    for e in entries {
        let e = e?;
        let m = e.metadata()?;
        if m.is_file() {
            files.push((m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len(), e.path()));
        }
    }
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort_by_key(|f| f.0);
    let mut deleted = 0;
    for (_, len, path) in files {
        if total <= budget {
            break;
        }
        std::fs::remove_file(&path)?;
        total -= len;
        deleted += 1;
    }
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(colour: [u8; 3]) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(8, 8, image::Rgb(colour));
        let mut out = std::io::Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(img).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn decode_picks_the_colour() {
        let (img, pick) = decode(&png([200, 20, 20])).unwrap();
        assert_eq!(img.width(), 8);
        assert_eq!(pick, Some(Rgb(200, 20, 20)));
        assert!(decode(b"not an image").is_err());
    }

    #[test]
    fn prune_deletes_the_oldest_first() {
        let dir = tempfile::tempdir().unwrap();
        for (n, name) in ["a", "b", "c"].iter().enumerate() {
            let p = dir.path().join(name);
            std::fs::write(&p, vec![0u8; 100]).unwrap();
            let t = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000 + n as u64);
            std::fs::File::options().write(true).open(&p).unwrap().set_modified(t).unwrap();
        }
        assert_eq!(prune(dir.path(), 250).unwrap(), 1);
        assert!(!dir.path().join("a").exists() && dir.path().join("c").exists());
        assert_eq!(prune(dir.path(), 1_000).unwrap(), 0);
        assert_eq!(prune(&dir.path().join("missing"), 0).unwrap(), 0);
    }

    #[test]
    fn writes_are_atomic_and_negatives_expire() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x/y.img");
        write_atomically(&p, b"abc").unwrap();
        assert_eq!(read_if_exists(&p).unwrap().as_deref(), Some(&b"abc"[..]));
        assert!(recently(&p));
        std::fs::File::options().write(true).open(&p).unwrap().set_modified(SystemTime::UNIX_EPOCH).unwrap();
        assert!(!recently(&p));
        assert!(read_if_exists(&dir.path().join("nope")).unwrap().is_none());
    }
}
