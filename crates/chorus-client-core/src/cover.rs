//! Covers, fetched from the server and kept on disk (TUI.md §Cover art). Every client that shows
//! art needs the same: a fresh signed URL (the mirror keeps URLs without signatures, MIRROR.md),
//! the bytes, a cache that works offline, the decoded image and its accent ([`crate::accent`]).
//!
//! * **Key** ([`Of`]): an edition (`/cover/{id}` serves an edition's cover; an album shows its
//!   default edition's), or an artist, whose portrait it is, else one of their albums' covers.
//! * **Fetch:** `GET /api/library/releases/{id}` answers a freshly signed `cover_url`; its body
//!   is fetched without the key (the signature is the credential).
//!   An artist's portrait URL comes from `…/artists/{id}/info`.
//! * **Cache:** `<dir>/<edition>.<jpg|png|webp>` (`artist-<uuid>` for an artist), the extension sniffed from the bytes (MPRIS
//!   consumers and file managers go by the name; session 012 first stored `<edition>.img`, which
//!   is renamed on first read). Written atomically (temp file, rename). A cover the server
//!   doesn't have is remembered as `<edition>.none`: a moment at first (a new song's comes a little after the
//!   song), up to [`NEGATIVE_FOR`] when it is said again and again (a later scan may find one). [`prune`] keeps the directory under a byte budget, oldest first.
//! * **Decoded size:** the server sends the cover file as it is (the owner's library: mostly
//!   about 1000 px, a few 3000 px). The decoded image is shrunk once to at most [`MAX_EDGE`]
//!   pixels a side before anyone keeps it: a terminal cover box is a few hundred pixels, and
//!   every later resize and encode costs in proportion to the source (TUI.md §Cover art has the
//!   timings).
//! * **Offline:** a cached cover loads without the network; an uncached one is an error the
//!   caller may retry later (never cached as "none"). The smaller pictures a page was shown are
//!   kept too ([`Covers::keep_shown`], `<edition>@<edge>.<ext>`), so what was looked at online
//!   still has its cover without the server ([`Covers::kept`]).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use chorus_domain::id::{ArtistUid, ReleaseUid};
use chorus_domain::picture::extension_of;
use chorus_wire::library::TrackDto;
use image::DynamicImage;
use thiserror::Error;

use crate::accent::{self, Rgb};
use crate::api::{Api, Failure};

/// How long "the server has no cover for this edition" is believed the first time it is said.
const NEGATIVE_FIRST: Duration = Duration::from_secs(30);
/// And at most, however often it was said.
pub const NEGATIVE_FOR: Duration = Duration::from_secs(3600);
/// A picture shown again within this time isn't asked for again.
pub const SHOWN_FOR: Duration = Duration::from_secs(24 * 3600);

/// The cache's default budget.
pub const DEFAULT_BUDGET: u64 = 256 * 1024 * 1024;
/// The longest side a decoded cover is kept at (pixels). A 42-column cover box is under 900 px
/// even with 20-pixel-wide cells, so nothing a terminal draws needs more.
pub const MAX_EDGE: u32 = 1024;
/// The side of the thumbnail the accent is picked from (pixels). Only the accent uses it; it is
/// never what gets drawn.
const SAMPLE: u32 = 48;
/// The sizes a page asks covers at (`COVER_EDGES` in `web/src/lib/view.ts`).
const EDGES: [u32; 5] = [64, 128, 256, 512, 1024];
/// The cache's image extensions, in the order a lookup tries them.
const EXTENSIONS: [&str; 6] = ["jpg", "png", "webp", "gif", "bmp", "avif"];
/// The first cache's extension-less name, renamed to the sniffed extension on first read.
const LEGACY: &str = "img";

/// What a cover is of. Its text form names the cached file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Of {
    Edition(ReleaseUid),
    /// Their portrait; `otherwise` this edition's cover stands for them.
    Artist {
        artist: ArtistUid,
        otherwise: ReleaseUid,
    },
}

impl std::fmt::Display for Of {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Edition(e) => e.fmt(f),
            Self::Artist { artist, .. } => write!(f, "artist-{artist}"),
        }
    }
}

#[derive(Debug, Error)]
pub enum CoverError {
    /// The server couldn't be asked (offline, refused): try again later.
    #[error(transparent)]
    Api(#[from] Failure),
    #[error("cover cache: {0}")]
    Io(#[from] std::io::Error),
    #[error("cover of {0} isn't an image: {1}")]
    Decode(Of, String),
    #[error("cover task: {0}")]
    Task(String),
}

/// Where a loaded cover's bytes came from (for the timing log).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Disk,
    Server,
}

/// A decoded cover.
#[derive(Debug, Clone)]
pub struct Cover {
    /// What was asked for (an artist's may be an album's cover).
    pub of: Of,
    /// At most [`MAX_EDGE`] pixels a side.
    pub image: DynamicImage,
    /// The cached file, with its real extension (MPRIS art wants a `file://` URL).
    pub path: PathBuf,
    /// The cover's dominant colour, before any contrast adjustment ([`accent::pick`]).
    pub pick: Option<Rgb>,
}

/// A picture kept from when a page was shown it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub path: PathBuf,
    /// Kept longer than [`SHOWN_FOR`]: good to show, and to ask the server for again.
    pub stale: bool,
}

/// The file name for a picture's address, without the signature, which changes every week.
fn picture_name(address: &str) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let (path, query) = address.split_once('?').unwrap_or((address, ""));
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    for part in query.split('&').filter(|p| !["s=", "exp=", "sig="].iter().any(|k| p.starts_with(k))) {
        part.hash(&mut hasher);
    }
    format!("shown-{:016x}", hasher.finish())
}

/// The edition whose cover the server's `address` is (`/cover/<edition>?…`).
fn edition_at(address: &str) -> Option<ReleaseUid> {
    address.split('?').next()?.strip_prefix("/cover/")?.parse().ok()
}

/// The picture `song` came with, when it isn't an edition's.
fn own_picture(song: &TrackDto) -> Option<&str> {
    song.cover_url.as_deref().filter(|address| edition_at(address).is_none())
}

/// `address` for the picture at `edge` pixels.
fn at_edge(address: &str, edge: u32) -> String {
    let joint = if address.contains('?') { '&' } else { '?' };
    format!("{address}{joint}size={edge}")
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

    /// The cached cover file, if there is one (a first-cache `.img` is renamed to its
    /// real extension first, or dropped when it isn't an image).
    pub fn cached(&self, of: Of) -> std::io::Result<Option<PathBuf>> {
        cached_in(&self.dir, of)
    }

    /// Keep the picture a page was just shown, `edge` pixels a side. What isn't an image is not.
    pub fn keep_shown(&self, edition: ReleaseUid, edge: u32, bytes: &[u8]) -> std::io::Result<()> {
        self.keep_named(&format!("{edition}@{edge}"), bytes)
    }

    /// [`Self::keep_shown`] for any other picture (an artist's, one of a search), by the address
    /// the server gave it.
    pub fn keep_picture(&self, address: &str, bytes: &[u8]) -> std::io::Result<()> {
        self.keep_named(&picture_name(address), bytes)
    }

    fn keep_named(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        let Some(ext) = extension(bytes) else { return Ok(()) };
        for other in EXTENSIONS.iter().filter(|e| **e != ext) {
            match std::fs::remove_file(self.dir.join(format!("{name}.{other}"))) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        // Written also when it is the same: its time says when the server was last asked.
        write_atomically(&self.dir.join(format!("{name}.{ext}")), bytes)
    }

    /// The cover of `edition` a page was shown at exactly `edge` pixels.
    pub fn shown(&self, edition: ReleaseUid, edge: u32) -> Option<Shown> {
        self.shown_named(&format!("{edition}@{edge}"))
    }

    /// The cover of `edition` at `edge` pixels: kept, else from the server (then kept). One kept for long is
    /// shown all the same, and asked for again meanwhile: it may be another by now.
    pub async fn sized(&self, edition: ReleaseUid, edge: u32) -> Result<Option<PathBuf>, CoverError> {
        let Some(shown) = self.shown(edition, edge) else { return self.bring_sized(edition, edge).await };
        let this = self.clone();
        Ok(Some(renewed(&shown, async move { this.bring_sized(edition, edge).await })))
    }

    async fn bring_sized(&self, edition: ReleaseUid, edge: u32) -> Result<Option<PathBuf>, CoverError> {
        let Some(url) = self.url(Of::Edition(edition)).await? else { return Ok(None) };
        let Some(bytes) = self.api.fetch_signed(&at_edge(&url, edge)).await? else { return Ok(None) };
        self.keep_shown(edition, edge, &bytes)?;
        Ok(self.shown(edition, edge).map(|s| s.path))
    }

    /// The picture kept by [`Self::keep_picture`].
    pub fn shown_picture(&self, address: &str) -> Option<Shown> {
        self.shown_named(&picture_name(address))
    }

    /// Any other picture, at `edge` pixels, by the address the server gave it: kept, else from the
    /// server (then kept), and asked for again as in [`Self::sized`]. An old address without the server still
    /// shows what was kept, and one of an edition's cover that isn't valid any more is asked for by the edition.
    pub async fn picture(&self, address: &str, edge: u32) -> Result<Option<PathBuf>, CoverError> {
        let sized = at_edge(address, edge);
        let Some(shown) = self.shown_picture(&sized) else {
            return match (self.bring_picture(&sized).await, edition_at(address)) {
                (Err(_), Some(edition)) => self.sized(edition, edge).await,
                (brought, _) => brought,
            };
        };
        let this = self.clone();
        Ok(Some(renewed(&shown, async move { this.bring_picture(&sized).await })))
    }

    /// What there is of [`Self::picture`] without the server, at whatever size it was shown.
    pub fn kept_picture(&self, address: &str, edge: u32) -> Option<PathBuf> {
        let shown = EDGES.iter().rev().find_map(|edge| self.shown_picture(&at_edge(address, *edge)));
        shown.map(|s| s.path).or_else(|| self.kept(edition_at(address)?, Some(edge)))
    }

    /// The picture of what a list names, at about `edge` pixels: an artist nobody pictured, or whose portrait
    /// can't be had now, is shown by their album.
    pub async fn named(&self, of: Of, edge: u32) -> Result<Option<PathBuf>, CoverError> {
        let edition = match of {
            Of::Edition(e) => e,
            Of::Artist { otherwise, .. } => match self.file(of).await {
                Ok(Some((path, _))) => return Ok(Some(path)),
                Ok(None) | Err(_) => otherwise,
            },
        };
        Ok(self.sized(edition, edge).await?.or_else(|| self.kept(edition, Some(edge))))
    }

    /// What there is of [`Self::named`] without the server.
    pub fn kept_named(&self, of: Of, edge: u32) -> Option<PathBuf> {
        match of {
            Of::Edition(e) => self.kept(e, Some(edge)),
            Of::Artist { otherwise, .. } => self.cached(of).ok().flatten().or_else(|| self.kept(otherwise, Some(edge))),
        }
    }

    /// The cover of a song in hand: its edition's, whole, or the picture it came with, at `edge` pixels. A guest
    /// was told of no edition before 0.0.27: the song stands in its place, and the picture is a provider's.
    pub async fn of_song(&self, song: &TrackDto, edge: u32) -> Result<Option<PathBuf>, CoverError> {
        match own_picture(song) {
            Some(address) => self.picture(address, edge).await,
            None => Ok(self.file(Of::Edition(song.album_id)).await?.map(|(path, _)| path)),
        }
    }

    /// What there is of [`Self::of_song`] without the server.
    pub fn kept_of_song(&self, song: &TrackDto, edge: u32) -> Option<PathBuf> {
        match own_picture(song) {
            Some(address) => self.kept_picture(address, edge),
            None => self.kept(song.album_id, None),
        }
    }

    async fn bring_picture(&self, address: &str) -> Result<Option<PathBuf>, CoverError> {
        let Some(bytes) = self.api.fetch_signed(address).await? else { return Ok(None) };
        self.keep_picture(address, &bytes)?;
        Ok(self.shown_picture(address).map(|s| s.path))
    }

    fn shown_named(&self, name: &str) -> Option<Shown> {
        let path = EXTENSIONS.iter().map(|ext| self.dir.join(format!("{name}.{ext}"))).find(|p| p.is_file())?;
        Some(Shown { stale: is_old(&path), path })
    }

    /// A picture of `edition` there is without the server: at `edge` if it was shown so, else the
    /// whole cover, else the largest shown.
    pub fn kept(&self, edition: ReleaseUid, edge: Option<u32>) -> Option<PathBuf> {
        let shown = |edge: u32| {
            EXTENSIONS.iter().map(|ext| self.dir.join(format!("{edition}@{edge}.{ext}"))).find(|p| p.is_file())
        };
        let whole = || self.cached(Of::Edition(edition)).ok().flatten();
        edge.and_then(shown).or_else(whole).or_else(|| EDGES.iter().rev().copied().find_map(shown))
    }

    /// Forget what is kept of this picture, at every size: another was chosen. It is asked for when next shown.
    pub fn forget(&self, of: Of) -> std::io::Result<()> {
        let (whole, sized) = (format!("{of}."), format!("{of}@"));
        for entry in std::fs::read_dir(&self.dir)? {
            let entry = entry?;
            let name = entry.file_name();
            if name.to_str().is_some_and(|n| n.starts_with(&whole) || n.starts_with(&sized)) {
                std::fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    fn none_path(&self, of: Of) -> PathBuf {
        self.dir.join(format!("{of}.none"))
    }

    /// The cover: from the cache, else from the server (then cached). `Ok(None)`: the server has
    /// none. An artist without a portrait (or whose portrait can't be had now) gets the album's.
    pub async fn load(&self, of: Of) -> Result<Option<Cover>, CoverError> {
        match (of, self.load_own(of).await) {
            (Of::Artist { otherwise, .. }, Ok(None) | Err(_)) => {
                Ok(self.load_own(Of::Edition(otherwise)).await?.map(|c| Cover { of, ..c }))
            }
            (_, own) => own,
        }
    }

    /// The cover's file, undecoded: from the cache, else from the server (then cached). One kept for long is
    /// asked for again meanwhile, as in [`Self::sized`].
    /// `Ok(None)`: there is none.
    pub async fn file(&self, of: Of) -> Result<Option<(PathBuf, Source)>, CoverError> {
        if let Some(path) = self.cached(of)? {
            let this = self.clone();
            let bring = async move { this.bring(of).await.map(|b| b.map(|(path, _)| path)) };
            return Ok(Some((renewed(&Shown { stale: is_old(&path), path }, bring), Source::Disk)));
        }
        self.bring(of).await
    }

    async fn bring(&self, of: Of) -> Result<Option<(PathBuf, Source)>, CoverError> {
        let none = self.none_path(of);
        if believed(&none) {
            return Ok(None);
        }
        let Some(b) = self.fetch(of).await? else {
            say_none(&none)?;
            tracing::debug!(%of, "cover: the server has none");
            return Ok(None);
        };
        // Never cache what isn't an image (an HTML error page from a proxy): a decode error, so
        // the caller retries later instead of drawing nothing for good.
        let ext = extension(&b).ok_or_else(|| CoverError::Decode(of, "not a picture".into()))?;
        self.keep_named(&of.to_string(), &b)?;
        Ok(Some((self.dir.join(format!("{of}.{ext}")), Source::Server)))
    }

    /// Logs (debug) where it came from and how long each step took.
    async fn load_own(&self, of: Of) -> Result<Option<Cover>, CoverError> {
        let started = Instant::now();
        let (path, bytes, source) = match self.file(of).await? {
            Some((path, source)) => (path.clone(), std::fs::read(&path)?, source),
            None => return Ok(None),
        };
        let fetched = started.elapsed();
        let size = bytes.len();
        let decoding = Instant::now();
        let (image, pick) = tokio::task::spawn_blocking(move || decode(&bytes))
            .await
            .map_err(|e| CoverError::Task(e.to_string()))?
            .map_err(|e| CoverError::Decode(of, e))?;
        tracing::debug!(
            %of,
            ?source,
            bytes = size,
            fetch_ms = fetched.as_millis(),
            decode_ms = decoding.elapsed().as_millis(),
            width = image.width(),
            height = image.height(),
            "cover loaded"
        );
        Ok(Some(Cover { of, image, path, pick }))
    }

    /// A freshly signed URL. Something gone, or a server without portraits, has none.
    async fn url(&self, of: Of) -> Result<Option<String>, Failure> {
        let url = match of {
            Of::Edition(e) => self.api.release(e).await.map(|p| p.edition.cover_url),
            Of::Artist { artist, .. } => self.api.artist_info(artist).await.map(|i| i.picture.and_then(|p| p.url)),
        };
        match url {
            Err(f) if f.is_not_found() => Ok(None),
            other => other,
        }
    }

    async fn fetch(&self, of: Of) -> Result<Option<Vec<u8>>, Failure> {
        match self.url(of).await? {
            Some(url) => self.api.fetch_signed(&url).await,
            None => Ok(None),
        }
    }
}

/// Whether the server was last asked for the picture at `path` longer ago than [`SHOWN_FOR`].
fn is_old(path: &Path) -> bool {
    let asked = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    asked.and_then(|t| t.elapsed().ok()).is_some_and(|age| age > SHOWN_FOR)
}

/// The picture `shown`, which `bring` replaces when it is stale. Counted as asked for from the start, so that a
/// page full of the same cover asks once; without an answer the next one asks again.
fn renewed(
    shown: &Shown,
    bring: impl Future<Output = Result<Option<PathBuf>, CoverError>> + Send + 'static,
) -> PathBuf {
    let path = shown.path.clone();
    if shown.stale
        && let Ok(file) = std::fs::File::options().write(true).open(&path)
        && let Ok(was) = file.metadata().and_then(|m| m.modified())
        && file.set_modified(SystemTime::now()).is_ok()
    {
        tokio::spawn(async move {
            if let Err(e) = bring.await {
                tracing::debug!(error = %e, "cover: not asked for again now");
                let _ = file.set_modified(was);
            }
        });
    }
    path
}

/// [`Covers::cached`] in `dir`.
fn cached_in(dir: &Path, of: Of) -> std::io::Result<Option<PathBuf>> {
    for ext in EXTENSIONS {
        let p = dir.join(format!("{of}.{ext}"));
        if p.is_file() {
            return Ok(Some(p));
        }
    }
    let legacy = dir.join(format!("{of}.{LEGACY}"));
    let Some(bytes) = read_if_exists(&legacy)? else { return Ok(None) };
    let Some(ext) = extension(&bytes) else {
        // Not an image we read: drop it, the next load fetches the cover again.
        std::fs::remove_file(&legacy)?;
        return Ok(None);
    };
    let p = dir.join(format!("{of}.{ext}"));
    std::fs::rename(&legacy, &p)?;
    Ok(Some(p))
}

/// The cache extension for these bytes, sniffed from the magic numbers (not trusted from the
/// server's file name or headers); `None` for what is no picture.
pub fn extension(bytes: &[u8]) -> Option<&'static str> {
    extension_of(image::guess_format(bytes).ok()?.to_mime_type())
}

/// The image, shrunk to at most [`MAX_EDGE`] a side, and the colour picked from a small
/// thumbnail of it.
pub fn decode(bytes: &[u8]) -> Result<(DynamicImage, Option<Rgb>), String> {
    let image = cap(image::load_from_memory(bytes).map_err(|e| e.to_string())?);
    let pick = accent::pick(&sample(&image));
    Ok((image, pick))
}

/// `image` with its longest side at most [`MAX_EDGE`] (aspect kept; smaller ones untouched).
/// `thumbnail` averages areas in integer maths: much faster than a filtered resize, and as
/// sharp for a downscale.
fn cap(image: DynamicImage) -> DynamicImage {
    if image.width().max(image.height()) <= MAX_EDGE {
        return image;
    }
    image.thumbnail(MAX_EDGE, MAX_EDGE)
}

/// The thumbnail's pixels, for [`accent::pick`].
pub fn sample(image: &DynamicImage) -> Vec<Rgb> {
    image.thumbnail(SAMPLE, SAMPLE).to_rgb8().pixels().map(|p| Rgb(p[0], p[1], p[2])).collect()
}

pub(crate) fn read_if_exists(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Whether the `.none` at `path` still holds: each time it was said (a byte each) four times as long as before.
fn believed(path: &Path) -> bool {
    let Ok(m) = std::fs::metadata(path) else { return false };
    let Some(before) = m.len().checked_sub(1) else { return false };
    let holds = NEGATIVE_FIRST.saturating_mul(4_u32.saturating_pow(u32::try_from(before).unwrap_or(u32::MAX)));
    m.modified().is_ok_and(|t| SystemTime::now().duration_since(t).unwrap_or_default() < holds.min(NEGATIVE_FOR))
}

/// Write down, once more, that the server has none.
fn say_none(path: &Path) -> std::io::Result<()> {
    let said = std::fs::metadata(path).map_or(0, |m| m.len());
    write_atomically(path, &vec![b'.'; usize::try_from(said).unwrap_or(0).min(9) + 1])
}

/// Write to a temp file beside `path`, then rename: a reader never sees half a cover. Two that write the same
/// one at once each have their own: the second found its file gone, and a row stayed without its cover.
pub(crate) fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static WRITES: AtomicU64 = AtomicU64::new(0);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp{}-{}", std::process::id(), WRITES.fetch_add(1, Ordering::Relaxed)));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// Delete the oldest cached files until those that are of none of `kept` take at most `budget` bytes. Answers
/// how many were deleted. A missing directory is empty.
pub fn prune(dir: &Path, budget: u64, kept: &BTreeSet<ReleaseUid>) -> std::io::Result<usize> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    let mut files = Vec::new();
    for e in entries {
        let e = e?;
        let m = e.metadata()?;
        // `<edition>.jpg` and `<edition>@256.webp`: the cover of what is kept here is part of it.
        let name = e.file_name();
        let of = name.to_str().and_then(|n| n.split(['.', '@']).next()).and_then(|n| ReleaseUid::parse(n).ok());
        if m.is_file() && !of.is_some_and(|of| kept.contains(&of)) {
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
    use image::ImageFormat;

    use super::*;

    #[test]
    fn a_picture_shown_is_found_again_whatever_its_signature() {
        let dir = tempfile::tempdir().unwrap();
        let api = Api::new("http://127.0.0.1:9", "k".into()).unwrap();
        let covers = Covers::new(api, dir.path().to_path_buf());
        covers.keep_picture("artist-image/a?s=1&exp=2&sig=3&size=256", &png([1, 2, 3])).unwrap();
        let found = covers.shown_picture("artist-image/a?s=1&exp=9&sig=8&size=256").unwrap();
        assert!(!found.stale);
        assert_eq!(covers.shown_picture("artist-image/a?s=1&exp=2&sig=3&size=64"), None, "another size");
        assert_eq!(covers.shown_picture("artist-image/b?s=1&exp=2&sig=3&size=256"), None, "another artist");
        let old = SystemTime::now() - SHOWN_FOR - Duration::from_secs(60);
        std::fs::File::options().write(true).open(&found.path).unwrap().set_modified(old).unwrap();
        assert!(covers.shown_picture("artist-image/a?size=256").unwrap().stale);
    }

    #[test]
    fn another_picture_chosen_is_the_only_one_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let covers = Covers::new(Api::new("http://127.0.0.1:9", "k".into()).unwrap(), dir.path().to_path_buf());
        let [this, other] = [1, 2].map(|n| ReleaseUid::from_uuid(uuid::Uuid::from_u128(n)));
        for edition in [this, other] {
            covers.keep_shown(edition, 64, &png([1, 2, 3])).unwrap();
            covers.keep_shown(edition, 256, &png([1, 2, 3])).unwrap();
        }
        say_none(&covers.none_path(Of::Edition(this))).unwrap();
        covers.forget(Of::Edition(this)).unwrap();
        assert_eq!(covers.kept(this, None), None);
        assert!(!believed(&covers.none_path(Of::Edition(this))), "nor that there is none");
        assert!(covers.kept(other, None).is_some());
    }

    #[tokio::test]
    async fn an_old_picture_is_shown_and_asked_for_again() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (before, now) = (png([1, 2, 3]), png([200, 20, 20]));
        let answer = now.clone();
        let asked = std::sync::Arc::new(AtomicU64::new(0));
        let count = asked.clone();
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                count.fetch_add(1, Ordering::SeqCst);
                let _ = socket.read(&mut [0; 4096]).await;
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: image/png\r\nconnection: close\r\ncontent-length: {}\r\n\r\n",
                    answer.len()
                );
                socket.write_all(head.as_bytes()).await.unwrap();
                socket.write_all(&answer).await.unwrap();
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let covers = Covers::new(Api::new(&url, "k".into()).unwrap(), dir.path().to_path_buf());
        covers.keep_picture("/artist-image/a?size=256", &before).unwrap();
        let path = covers.picture("/artist-image/a", 256).await.unwrap().unwrap();
        assert_eq!((std::fs::read(&path).unwrap(), asked.load(Ordering::SeqCst)), (before, 0), "new enough");

        let old = SystemTime::now() - SHOWN_FOR - Duration::from_secs(60);
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(old).unwrap();
        for _ in 0..3 {
            assert_eq!(covers.picture("/artist-image/a", 256).await.unwrap().as_ref(), Some(&path));
        }
        for _ in 0..400 {
            if std::fs::read(&path).unwrap() == now {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(std::fs::read(&path).unwrap(), now);
        assert_eq!(asked.load(Ordering::SeqCst), 1, "once for them all");
    }

    /// A server that has no picture of anything (404), or takes no address any more (401).
    async fn refusing(status: u16) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let _ = socket.read(&mut [0; 4096]).await;
                let body = r#"{"error":"no"}"#;
                let head = format!("HTTP/1.1 {status} No\r\ncontent-type: application/json\r\nconnection: close");
                let _ = socket
                    .write_all(format!("{head}\r\ncontent-length: {}\r\n\r\n{body}", body.len()).as_bytes())
                    .await;
            }
        });
        url
    }

    #[tokio::test]
    async fn an_artist_nobody_pictured_is_shown_by_their_album() {
        let dir = tempfile::tempdir().unwrap();
        let covers = Covers::new(Api::new(&refusing(404).await, "k".into()).unwrap(), dir.path().into());
        let (artist, otherwise) = (ArtistUid::from_u128(1), ReleaseUid::from_u128(2));
        let of = Of::Artist { artist, otherwise };
        assert_eq!(covers.named(of, 128).await.unwrap(), None);
        covers.keep_shown(otherwise, 128, &png([1, 2, 3])).unwrap();
        let shown = covers.shown(otherwise, 128).unwrap().path;
        assert_eq!(covers.named(of, 128).await.unwrap(), Some(shown.clone()));
        assert_eq!(covers.kept_named(of, 512), Some(shown), "without the server too, whatever the size");
    }

    #[tokio::test]
    async fn an_address_that_ran_out_still_finds_its_editions_cover() {
        let dir = tempfile::tempdir().unwrap();
        let covers = Covers::new(Api::new(&refusing(401).await, "k".into()).unwrap(), dir.path().into());
        let edition = ReleaseUid::from_u128(2);
        let address = format!("/cover/{edition}?s=1&exp=2&sig=3");
        assert_eq!(edition_at(&address), Some(edition));
        assert_eq!(edition_at("/cover/found/abc.def"), None);
        assert!(covers.picture(&address, 128).await.is_err());
        covers.keep_shown(edition, 128, &png([1, 2, 3])).unwrap();
        let shown = covers.shown(edition, 128).map(|s| s.path);
        assert_eq!(covers.picture(&address, 128).await.unwrap(), shown);
        assert_eq!(covers.kept_picture(&address, 256), shown);
        // One of a search, shown small in a row, stands in for the large one of its menu.
        covers.keep_picture("/cover/found/abc.def?size=128", &png([1, 2, 3])).unwrap();
        assert!(covers.kept_picture("/cover/found/abc.def", 256).is_some());
    }

    #[tokio::test]
    async fn a_guests_song_is_shown_by_the_picture_it_came_with() {
        let dir = tempfile::tempdir().unwrap();
        let covers = Covers::new(Api::new(&refusing(403).await, "k".into()).unwrap(), dir.path().into());
        let song = |cover: Option<String>| -> TrackDto {
            let id = ReleaseUid::from_u128(2);
            serde_json::from_value(serde_json::json!({
                "id": id, "recording": id, "title": "Archangel", "artist": "Burial", "artist_id": null,
                "album": "Untrue", "album_id": id, "disc": null, "number": null, "year": null, "duration_ms": null,
                "codec": "opus", "codec_known": false, "bitrate_kbps": null, "streamed": null, "also_streams": null,
                "loudness": null, "cover_url": cover, "stream_url": null,
            }))
            .unwrap()
        };
        let found = song(Some("/cover/found/abc.def".into()));
        assert_eq!(covers.kept_of_song(&found, 512), None);
        assert!(covers.of_song(&song(None), 512).await.is_err(), "an older server told a guest of no edition");
        covers.keep_picture("/cover/found/abc.def?size=512", &png([1, 2, 3])).unwrap();
        let kept = covers.kept_of_song(&found, 512);
        assert!(kept.is_some());
        assert_eq!(covers.of_song(&found, 512).await.unwrap(), kept);

        let edition = ReleaseUid::from_u128(2);
        covers.keep_named(&edition.to_string(), &png([4, 5, 6])).unwrap();
        let owned = song(Some(format!("/cover/{edition}?s=1&exp=2&sig=3")));
        assert_eq!(
            covers.of_song(&owned, 512).await.unwrap(),
            covers.kept(edition, None),
            "a member's: the whole cover"
        );
    }

    #[test]
    fn none_is_believed_longer_each_time_it_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.none");
        let ago = |secs| {
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(secs)).unwrap();
        };
        assert!(!believed(&path));
        say_none(&path).unwrap();
        assert!(believed(&path));
        ago(40);
        assert!(!believed(&path), "a new song's cover may be here by now");
        say_none(&path).unwrap();
        ago(40);
        assert!(believed(&path));
        for _ in 0..20 {
            say_none(&path).unwrap();
        }
        ago(3_000);
        assert!(believed(&path));
        ago(3_700);
        assert!(!believed(&path), "never longer than an hour");
    }

    #[test]
    fn many_may_write_one_file_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.jpg");
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| (0..50).for_each(|_| write_atomically(&path, b"abc").unwrap()));
            }
        });
        assert_eq!(std::fs::read(&path).unwrap(), b"abc");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "nothing is left beside it");
    }

    fn encoded(colour: [u8; 3], side: (u32, u32), format: ImageFormat) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(side.0, side.1, image::Rgb(colour));
        let mut out = std::io::Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(img).write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    fn png(colour: [u8; 3]) -> Vec<u8> {
        encoded(colour, (8, 8), ImageFormat::Png)
    }

    #[test]
    fn what_was_shown_online_is_there_offline() {
        let dir = tempfile::tempdir().unwrap();
        let covers = Covers::new(Api::new("http://127.0.0.1:9", "k".into()).unwrap(), dir.path().into());
        let (a, b) = (ReleaseUid::from_u128(1), ReleaseUid::from_u128(2));
        assert_eq!(covers.kept(a, Some(128)), None);
        covers.keep_shown(a, 128, &png([1, 2, 3])).unwrap();
        covers.keep_shown(a, 512, &png([1, 2, 3])).unwrap();
        covers.keep_shown(b, 128, b"<html>502</html>").unwrap();
        let name = |p: Option<PathBuf>| p.unwrap().file_name().unwrap().to_str().unwrap().to_owned();
        assert_eq!(name(covers.kept(a, Some(128))), format!("{a}@128.png"));
        assert_eq!(name(covers.kept(a, Some(256))), format!("{a}@512.png"), "the largest shown");
        assert_eq!(covers.kept(b, None), None, "an error page is no cover");
        std::fs::write(dir.path().join(format!("{a}.png")), png([1, 2, 3])).unwrap();
        assert_eq!(name(covers.kept(a, None)), format!("{a}.png"), "the whole cover before a small one");
    }

    #[test]
    fn decode_picks_the_colour() {
        let (img, pick) = decode(&png([200, 20, 20])).unwrap();
        assert_eq!(img.width(), 8);
        assert_eq!(pick, Some(Rgb(200, 20, 20)));
        assert!(decode(b"not an image").is_err());
    }

    /// A 3000 px cover (the owner's library has some) is kept at `MAX_EDGE`, aspect intact; a
    /// small one is untouched. The accent's 48 px sample is never what's kept.
    #[test]
    fn big_covers_are_shrunk_once_when_decoded() {
        let (img, pick) = decode(&encoded([20, 120, 200], (3000, 1500), ImageFormat::Jpeg)).unwrap();
        assert_eq!((img.width(), img.height()), (MAX_EDGE, MAX_EDGE / 2));
        assert!(pick.is_some(), "the accent still comes from the cover");
        let (small, _) = decode(&encoded([20, 120, 200], (600, 600), ImageFormat::Png)).unwrap();
        assert_eq!((small.width(), small.height()), (600, 600));
    }

    #[test]
    fn the_extension_is_sniffed_from_the_bytes() {
        assert_eq!(extension(&encoded([1, 2, 3], (4, 4), ImageFormat::Jpeg)), Some("jpg"));
        assert_eq!(extension(&png([1, 2, 3])), Some("png"));
        assert_eq!(extension(&encoded([1, 2, 3], (4, 4), ImageFormat::WebP)), Some("webp"));
        assert_eq!(extension(b"<html>not found</html>"), None);
    }

    /// The first cache wrote `<edition>.img`; a lookup renames it to its real extension (so
    /// MPRIS gets `.jpg`), and drops one that isn't an image.
    #[test]
    fn legacy_img_files_get_their_real_extension() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (Of::Edition(ReleaseUid::from_u128(1)), Of::Edition(ReleaseUid::from_u128(2)));
        std::fs::write(dir.path().join(format!("{a}.img")), encoded([9, 9, 9], (4, 4), ImageFormat::Jpeg)).unwrap();
        std::fs::write(dir.path().join(format!("{b}.img")), b"junk").unwrap();
        let found = cached_in(dir.path(), a).unwrap().unwrap();
        assert_eq!(found, dir.path().join(format!("{a}.jpg")));
        assert!(!dir.path().join(format!("{a}.img")).exists());
        assert_eq!(cached_in(dir.path(), a).unwrap(), Some(found), "found again under the new name");
        assert_eq!(cached_in(dir.path(), b).unwrap(), None);
        assert!(!dir.path().join(format!("{b}.img")).exists(), "junk is dropped, to be fetched again");
    }

    #[test]
    fn prune_deletes_the_oldest_first() {
        let dir = tempfile::tempdir().unwrap();
        let none = BTreeSet::new();
        for (n, name) in ["a", "b", "c"].iter().enumerate() {
            let p = dir.path().join(name);
            std::fs::write(&p, vec![0u8; 100]).unwrap();
            let t = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000 + n as u64);
            std::fs::File::options().write(true).open(&p).unwrap().set_modified(t).unwrap();
        }
        assert_eq!(prune(dir.path(), 250, &none).unwrap(), 1);
        assert!(!dir.path().join("a").exists() && dir.path().join("c").exists());
        assert_eq!(prune(dir.path(), 1_000, &none).unwrap(), 0);
        assert_eq!(prune(&dir.path().join("missing"), 0, &none).unwrap(), 0);
        // What is kept here has its cover, however old it is and however little room there is.
        let album = ReleaseUid::from_u128(7);
        let [whole, small] = [format!("{album}.jpg"), format!("{album}@256.webp")].map(|n| dir.path().join(n));
        for p in [&whole, &small] {
            std::fs::write(p, vec![0u8; 100]).unwrap();
        }
        assert_eq!(prune(dir.path(), 0, &[album].into()).unwrap(), 2);
        assert!(whole.exists() && small.exists());
    }

    #[test]
    fn writes_are_atomic() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x/y.img");
        write_atomically(&p, b"abc").unwrap();
        assert_eq!(read_if_exists(&p).unwrap().as_deref(), Some(&b"abc"[..]));
        assert!(read_if_exists(&dir.path().join("nope")).unwrap().is_none());
    }
}
