//! Cover art: which picture a release shows, and the server's cache of it
//! (docs/design/COVER-ART.md).
//!
//! **Precedence (the owner's rule):** the cover embedded in the tracks' tags wins over an image
//! file beside them. In order: an embedded front cover (picture type 3) of the release's tracks in
//! track order → any other embedded picture → `cover|folder|front.(jpg|jpeg|png|webp)` in the
//! release's folder → a picture fetched for the edition, then for its album → no cover. Which tracks
//! carry which pictures is known from the scan (the raw tags' `pictures`, stored per file version),
//! so choosing opens no audio file.
//!
//! **Cache:** every cover served (embedded or sidecar) is copied once into [`ArtCache`]'s
//! directory, in chorus's own data directory, never the library, and clients get that copy. An
//! embedded picture's entry is named by the blake3 hash the scan recorded, a sidecar's by its path,
//! size and mtime: a changed file names a new entry, a removed file is no longer a candidate, and
//! stale entries age out of the byte budget (least recently used first, [`crate::disk_cache`]).
//! Thumbnails (`size`) are cached beside their original, one per edge in [`THUMB_EDGES`].

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use chorus_domain::entity::{Artist, Release};
use chorus_domain::id::Id;
use chorus_domain::path::LibPath;
use chorus_store::{ArtFile, Store, StoreError};
use image::ImageFormat;
use lofty::config::{ParseOptions, ParsingMode};
use lofty::file::TaggedFileExt;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use serde::Deserialize;
use tokio::sync::Semaphore;
use tracing::{debug, warn};

use crate::disk_cache;

/// The edges live in the domain: clients round their wishes the same way.
pub use chorus_domain::picture::{THUMB_EDGES, thumb_edge};

/// The image types a cache entry can be (its extension; `ServeFile` derives the content type).
const ENTRY_EXTS: [&str; 6] = ["jpg", "png", "webp", "gif", "bmp", "avif"];

/// Sidecar names, in precedence order.
const SIDECAR_STEMS: [&str; 3] = ["cover", "folder", "front"];
const SIDECAR_EXTS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];

/// Thumbnails decoded at once: a 3000² cover is 36 MB decoded, and the server's budget is small.
const THUMB_WORKERS: usize = 2;

/// The art cache directory and its budget. Cheap to clone (one per adapter state).
#[derive(Debug, Clone)]
pub struct ArtCache {
    dir: PathBuf,
    /// The directory's byte budget, its size kept in memory (`disk_cache::Budget`).
    budget: Arc<disk_cache::Budget>,
    thumbs: Arc<Semaphore>,
}

/// Where a cover comes from, in precedence order (see the module docs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A picture in an audio file's tags; `hash` is the blake3 (hex) the scan recorded for it.
    Embedded { file: PathBuf, hash: String, front: bool },
    /// An image file beside the music.
    Sidecar(PathBuf),
    /// A picture fetched from outside ([`ArtCache::keep`]), by its hash in hex.
    Fetched(String),
}

/// A fetched picture as kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub hash: [u8; 32],
    pub mime: &'static str,
    pub size: Option<(u32, u32)>,
}

/// One picture as the scan recorded it (`rawtags`: `{"kind","mime","hash","size"}`).
#[derive(Debug, Deserialize)]
struct Recorded {
    kind: String,
    hash: String,
}

impl Recorded {
    /// `rawtags` writes lofty's `PictureType` in lower case: `CoverFront` → `coverfront`.
    fn is_front(&self) -> bool {
        self.kind == "coverfront"
    }

    /// A hash fit for a file name (the JSON is ours, but a cache path is built from it).
    fn valid(&self) -> bool {
        self.hash.len() >= 32 && self.hash.bytes().all(|b| b.is_ascii_hexdigit())
    }
}

/// The embedded candidates of a release's files (in track order), front covers first. Each file
/// offers its front cover, else its first picture; a file listed twice (a CUE image) counts once.
pub fn embedded_candidates(files: &[ArtFile]) -> Vec<Source> {
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<Source> = Vec::new();
    for f in files {
        let abs = f.abs();
        if !seen.insert(abs.clone()) {
            continue;
        }
        let Some(json) = &f.pictures else { continue };
        let pictures: Vec<Recorded> = serde_json::from_str(json).unwrap_or_default();
        let pictures: Vec<&Recorded> = pictures.iter().filter(|p| p.valid()).collect();
        let Some(best) = pictures.iter().find(|p| p.is_front()).or_else(|| pictures.first()) else { continue };
        out.push(Source::Embedded { file: abs, hash: best.hash.clone(), front: best.is_front() });
    }
    // Stable: track order is kept within each class.
    out.sort_by_key(|s| !matches!(s, Source::Embedded { front: true, .. }));
    out
}

/// How long a picture found missing stays missing ([`ArtCache::miss`]).
const MISS_KEPT: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

/// The image file beside the music: `cover|folder|front` × `jpg|jpeg|png|webp`, any letter case
/// ("Folder.JPG"), in the folder of one of the release's files, or one level up when that folder is
/// a disc's ("Album/CD1/…" with "Album/cover.jpg"). Exact-case names in one folder missed both.
pub async fn sidecar(store: &Store, album: Id<Release>) -> Result<Option<PathBuf>, StoreError> {
    let Some((root, file)) = store.release_folder_file(album).await? else { return Ok(None) };
    let Some(folder) = file.as_path().parent() else { return Ok(None) };
    let mut look = vec![folder];
    // Never the library's root itself: a cover there isn't this album's.
    if let Some(up) = folder.parent().filter(|up| is_disc_folder(folder) && !up.as_os_str().is_empty()) {
        look.push(up);
    }
    for dir in look {
        let Ok(rel) = LibPath::existing(dir) else { continue };
        if let Some(found) = sidecar_in(&root.join(&rel)).await {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// The picture in `dir` named like a cover, the best by stem then extension precedence.
async fn sidecar_in(dir: &Path) -> Option<PathBuf> {
    let mut entries = tokio::fs::read_dir(dir).await.ok()?;
    let mut best: Option<((usize, usize), PathBuf)> = None;
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        let Some(rank) = sidecar_rank(&path) else { continue };
        if best.as_ref().is_some_and(|(r, _)| *r <= rank) {
            continue;
        }
        if tokio::fs::metadata(&path).await.is_ok_and(|m| m.is_file()) {
            best = Some((rank, path));
        }
    }
    best.map(|(_, p)| p)
}

/// Where a file name stands among the sidecar names (lower is better); `None`: not one.
fn sidecar_rank(path: &Path) -> Option<(usize, usize)> {
    let stem = path.file_stem()?.to_str()?.to_lowercase();
    let ext = path.extension()?.to_str()?.to_lowercase();
    Some((SIDECAR_STEMS.iter().position(|s| *s == stem)?, SIDECAR_EXTS.iter().position(|e| *e == ext)?))
}

/// A disc's own folder: "CD1", "Disc 2", "disk-03" (a word, then only a number).
fn is_disc_folder(folder: &Path) -> bool {
    let Some(name) = folder.file_name().and_then(|n| n.to_str()) else { return false };
    let lower = name.to_lowercase();
    let number = ["cd", "disc", "disk"].iter().find_map(|w| lower.strip_prefix(w));
    number
        .map(|n| n.trim_start_matches([' ', '-', '_', '.']))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The covers the library itself has for `album` (in its files, beside them), in precedence order.
pub async fn sources(store: &Store, album: Id<Release>) -> Result<Vec<Source>, StoreError> {
    let mut out = embedded_candidates(&store.release_art_files(album).await?);
    out.extend(sidecar(store, album).await?.map(Source::Sidecar));
    Ok(out)
}

/// `album`'s cover as a file in the art cache (`size`: a thumbnail's longest edge), or `None` when
/// it has none. A source that can't be read (a file changed or removed since the scan) is skipped.
pub async fn cover(
    store: &Store,
    art: &ArtCache,
    album: Id<Release>,
    size: Option<u32>,
) -> Result<Option<PathBuf>, StoreError> {
    let mut all = sources(store, album).await?;
    all.extend(store.release_pictures(album).await?.into_iter().map(|p| Source::Fetched(p.hash)));
    for source in all {
        if let Some(original) = art.original(&source).await {
            return Ok(Some(art.sized(original, thumb_edge(size)).await));
        }
    }
    Ok(None)
}

/// `artist`'s portrait as a file in the art cache, or `None` when none was fetched.
pub async fn portrait(
    store: &Store,
    art: &ArtCache,
    artist: Id<Artist>,
    size: Option<u32>,
) -> Result<Option<PathBuf>, StoreError> {
    let kept = store.pictures(chorus_store::PictureOf::Artist(artist)).await?;
    let Some(original) = kept.iter().find_map(|p| art.kept(&p.hash)) else { return Ok(None) };
    Ok(Some(art.sized(original, thumb_edge(size)).await))
}

impl ArtCache {
    /// The cover cache (its size, emptying it: the Server page).
    pub fn cache(&self) -> &disk_cache::Budget {
        &self.budget
    }

    /// Use (creating if needed) `dir`, trimmed to `budget_bytes`.
    pub fn new(dir: impl Into<PathBuf>, budget_bytes: u64) -> std::io::Result<Self> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)?;
        let budget = Arc::new(disk_cache::Budget::new(dir.clone(), budget_bytes, "art"));
        Ok(Self { dir, budget, thumbs: Arc::new(Semaphore::new(THUMB_WORKERS)) })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Where fetched originals stay: beside the entries, outside the byte budget. Trimming one would
    /// mean asking its source for it again, so they go only with their rows.
    fn kept_dir(&self) -> PathBuf {
        self.dir.join("fetched")
    }

    /// The file of a fetched picture (`hash` in hex), if it is there.
    pub fn kept(&self, hash: &str) -> Option<PathBuf> {
        let dir = self.kept_dir();
        ENTRY_EXTS.iter().map(|ext| dir.join(format!("f-{hash}.{ext}"))).find(|p| p.is_file())
    }

    /// Keep a fetched picture. `None`: the bytes are no image a browser shows (an error page), or
    /// they can't be written (logged).
    pub async fn keep(&self, bytes: &[u8]) -> Option<Kept> {
        let format = image::guess_format(bytes).ok()?;
        let ext = sniff(bytes)?;
        let hash = blake3::hash(bytes);
        let entry = self.kept_dir().join(format!("f-{}.{ext}", hash.to_hex()));
        let owned = bytes.to_vec();
        let written = tokio::task::spawn_blocking(move || {
            let size = image::ImageReader::with_format(Cursor::new(&owned), format).into_dimensions().ok();
            let dir = entry.parent().map_or(Ok(()), std::fs::create_dir_all);
            dir.and_then(|()| disk_cache::write_entry(&entry, &owned)).map(|()| size)
        })
        .await
        .ok()?;
        match written {
            Ok(size) => Some(Kept { hash: *hash.as_bytes(), mime: format.to_mime_type(), size }),
            Err(e) => {
                warn!(error = %e, "a fetched picture can't be kept");
                None
            }
        }
    }

    /// A picture fetched for something not in the library (an album or artist page from
    /// MusicBrainz or the catalogue), kept under `key` with the cache's other entries: trimmed
    /// least recently used first, since its source can be asked again.
    pub fn remembered(&self, key: &str) -> Option<PathBuf> {
        self.find(&remembered_stem(key))
    }

    /// Keep `bytes` as the picture for `key` ([`ArtCache::remembered`]). `None`: no image a
    /// browser shows, or it can't be written (logged).
    pub async fn remember(&self, key: &str, bytes: &[u8]) -> Option<PathBuf> {
        let ext = sniff(bytes)?;
        self.put(&remembered_stem(key), ext, bytes).await
    }

    /// Whether `key` was found to have no picture less than `MISS_KEPT` ago ([`ArtCache::miss`]).
    pub fn missed(&self, key: &str) -> bool {
        let marker = self.dir.join(format!("{}.miss", remembered_stem(key)));
        let age = std::fs::metadata(&marker).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        age.is_some_and(|a| a < MISS_KEPT)
    }

    /// Remember that `key` has no picture (its server said it's gone), so a page shown again asks
    /// nobody for a day. An empty marker file: it costs no budget.
    pub fn miss(&self, key: &str) {
        let marker = self.dir.join(format!("{}.miss", remembered_stem(key)));
        if let Err(e) = std::fs::write(&marker, b"") {
            warn!(entry = %marker.display(), error = %e, "art cache: the miss marker can't be written");
        }
    }

    /// The entry named `stem` (any image extension), marked as used.
    fn find(&self, stem: &str) -> Option<PathBuf> {
        let hit = ENTRY_EXTS.iter().map(|ext| self.dir.join(format!("{stem}.{ext}"))).find(|p| p.is_file())?;
        disk_cache::touch(&hit);
        Some(hit)
    }

    /// Store `bytes` as `stem.ext`, then trim the cache.
    async fn put(&self, stem: &str, ext: &str, bytes: &[u8]) -> Option<PathBuf> {
        let entry = self.dir.join(format!("{stem}.{ext}"));
        if let Err(e) = disk_cache::write_entry(&entry, bytes) {
            warn!(entry = %entry.display(), error = %e, "art cache write failed");
            return None;
        }
        self.budget.added(u64::try_from(bytes.len()).unwrap_or(u64::MAX)).await;
        Some(entry)
    }

    /// The cached copy of `source`, extracting or copying it on a miss. `None`: the source has no
    /// usable image (any failure is logged).
    pub async fn original(&self, source: &Source) -> Option<PathBuf> {
        match source {
            Source::Embedded { file, hash, .. } => {
                if let Some(hit) = self.find(&embedded_stem(hash)) {
                    return Some(hit);
                }
                let (file2, want) = (file.clone(), hash.clone());
                let got = tokio::task::spawn_blocking(move || extract(&file2, &want)).await.ok()?;
                match got {
                    Ok(Some(x)) => self.put(&embedded_stem(&x.hash), x.ext, &x.bytes).await,
                    Ok(None) => {
                        debug!(file = %file.display(), "the picture the scan saw is gone");
                        None
                    }
                    Err(e) => {
                        warn!(file = %file.display(), error = %e, "embedded art unreadable");
                        None
                    }
                }
            }
            Source::Fetched(hash) => self.kept(hash),
            Source::Sidecar(path) => {
                let meta = tokio::fs::metadata(path).await.ok()?;
                let mtime = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).unwrap_or_default();
                let mut h = blake3::Hasher::new();
                h.update(path.as_os_str().as_encoded_bytes());
                h.update(&meta.len().to_le_bytes());
                h.update(&mtime.as_millis().to_le_bytes());
                let stem = format!("s-{}", &h.finalize().to_hex()[..32]);
                if let Some(hit) = self.find(&stem) {
                    return Some(hit);
                }
                let bytes = tokio::fs::read(path).await.ok()?;
                let ext = sniff(&bytes).or_else(|| sidecar_ext(path))?;
                self.put(&stem, ext, &bytes).await
            }
        }
    }

    /// `original`, or its thumbnail with longest side `edge`. A cover already that small, or one
    /// that can't be decoded, is its own thumbnail (a hard link, so it's decided once).
    pub async fn sized(&self, original: PathBuf, edge: Option<u32>) -> PathBuf {
        let Some(edge) = edge else { return original };
        let Some(stem) = original.file_stem().and_then(|s| s.to_str()).map(|s| format!("{s}-{edge}")) else {
            return original;
        };
        if let Some(hit) = self.find(&stem) {
            return hit;
        }
        let Ok(_permit) = self.thumbs.acquire().await else { return original };
        let src = original.clone();
        let made = tokio::task::spawn_blocking(move || thumbnail(&src, edge)).await.ok().flatten();
        if let Some(jpeg) = made {
            return self.put(&stem, "jpg", &jpeg).await.unwrap_or(original);
        }
        self.alias(&original, &stem).unwrap_or(original)
    }

    /// `original` under the name `stem` too (a hard link, else a copy).
    fn alias(&self, original: &Path, stem: &str) -> Option<PathBuf> {
        let ext = original.extension().and_then(|x| x.to_str()).unwrap_or("jpg");
        let entry = self.dir.join(format!("{stem}.{ext}"));
        let part = disk_cache::part_path(&entry);
        let linked = std::fs::hard_link(original, &part)
            .or_else(|_| std::fs::copy(original, &part).map(drop))
            .and_then(|()| std::fs::rename(&part, &entry));
        if linked.is_err() {
            let _ = std::fs::remove_file(&part);
            return None;
        }
        Some(entry)
    }
}

fn remembered_stem(key: &str) -> String {
    format!("o-{}", &blake3::hash(key.as_bytes()).to_hex()[..32])
}

fn embedded_stem(hash: &str) -> String {
    format!("e-{}", &hash[..32.min(hash.len())])
}

/// What [`extract`] found.
struct Extracted {
    bytes: Vec<u8>,
    ext: &'static str,
    hash: String,
}

/// The picture of `file` whose hash is `want`; else (the file changed since the scan) its front
/// cover, else its first image. `Ok(None)`: no image at all.
fn extract(file: &Path, want: &str) -> Result<Option<Extracted>, String> {
    let opts = ParseOptions::new().read_properties(false).read_cover_art(true).parsing_mode(ParsingMode::Relaxed);
    let tagged = Probe::open(file).and_then(|p| p.options(opts).read()).map_err(|e| e.to_string())?;
    let pictures: Vec<(&Picture, &'static str)> =
        tagged.tags().iter().flat_map(lofty::tag::Tag::pictures).filter_map(|p| Some((p, picture_ext(p)?))).collect();
    let hash_of = |p: &Picture| blake3::hash(p.data()).to_hex().to_string();
    let chosen = pictures
        .iter()
        .find(|(p, _)| hash_of(p) == want)
        .or_else(|| pictures.iter().find(|(p, _)| p.pic_type() == PictureType::CoverFront))
        .or_else(|| pictures.first());
    Ok(chosen.map(|(p, ext)| Extracted { bytes: p.data().to_vec(), ext, hash: hash_of(p) }))
}

/// The extension of an image by its bytes, for the types a browser shows.
/// The type of a picture chorus shows, by its bytes.
pub(crate) fn mime_of(bytes: &[u8]) -> Option<&'static str> {
    sniff(bytes)?;
    Some(image::guess_format(bytes).ok()?.to_mime_type())
}

fn sniff(bytes: &[u8]) -> Option<&'static str> {
    match image::guess_format(bytes).ok()? {
        ImageFormat::Jpeg => Some("jpg"),
        ImageFormat::Png => Some("png"),
        ImageFormat::WebP => Some("webp"),
        ImageFormat::Gif => Some("gif"),
        ImageFormat::Bmp => Some("bmp"),
        ImageFormat::Avif => Some("avif"),
        _ => None,
    }
}

/// An embedded picture's extension: by its bytes, else the MIME type its tag declares.
fn picture_ext(p: &Picture) -> Option<&'static str> {
    sniff(p.data()).or_else(|| match p.mime_type()? {
        MimeType::Jpeg => Some("jpg"),
        MimeType::Png => Some("png"),
        MimeType::Gif => Some("gif"),
        MimeType::Bmp => Some("bmp"),
        _ => None,
    })
}

/// A sidecar whose bytes don't say what they are keeps its name's type.
fn sidecar_ext(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => Some("jpg"),
        "png" => Some("png"),
        "webp" => Some("webp"),
        _ => None,
    }
}

/// A JPEG of `original` with longest side `edge`; `None` when it is already that small or can't
/// be decoded (then the original serves).
fn thumbnail(original: &Path, edge: u32) -> Option<Vec<u8>> {
    let bytes = std::fs::read(original).ok()?;
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let img =
        reader.decode().map_err(|e| debug!(file = %original.display(), error = %e, "cover not decodable")).ok()?;
    if img.width().max(img.height()) <= edge {
        return None;
    }
    let small =
        image::DynamicImage::ImageRgb8(img.resize(edge, edge, image::imageops::FilterType::CatmullRom).to_rgb8());
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85).encode_image(&small).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests;
