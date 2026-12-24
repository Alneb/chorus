//! Cover art: which picture a release shows, and the server's cache of it
//! (docs/design/COVER-ART.md).
//!
//! **Precedence (the owner's rule):** a cover a person chose for the album goes before all; the one
//! embedded in the tracks' tags wins over an image
//! file beside them. In order: the chosen one → an embedded front cover (picture type 3) of the release's tracks in
//! track order → any other embedded picture → `cover|folder|front.(jpg|jpeg|png|webp)` in the
//! release's folder → a picture fetched for the edition, then for its album → another
//! edition's cover → no cover. Which tracks carry which pictures is known from the scan (the raw
//! tags' `pictures`, stored per file version), so choosing opens no audio file.
//!
//! **Cache:** every cover served (embedded or sidecar) is copied once into [`ArtCache`]'s
//! directory, in chorus's own data directory, never the library, and clients get that copy. An
//! embedded picture's entry is named by the blake3 hash the scan recorded, a sidecar's by its path,
//! size and mtime: a changed file names a new entry, a removed file is no longer a candidate, and
//! stale entries age out of the byte budget (least recently used first, [`crate::disk_cache`]).
//! Thumbnails (`size`) are WebP, cached beside their original, one per edge in [`THUMB_EDGES`].
//! A picture for something that isn't in the library is kept as WebP too. A library's own covers stay
//! as they came: a downloaded song's file gets one of them.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use chorus_domain::entity::{Artist, Playlist, Release};
use chorus_domain::id::Id;
use chorus_domain::picture::extension_of;
use chorus_store::{ArtFile, Store, StoreError};
use lofty::config::{ParseOptions, ParsingMode};
use lofty::file::TaggedFileExt;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use serde::Deserialize;
use tokio::sync::Semaphore;
use tracing::{debug, warn};

use crate::disk_cache;
use crate::rawtags::ape_pictures;

pub mod marks;
pub mod portraits;
mod sidecar;

/// The edges live in the domain: clients round their wishes the same way.
pub use chorus_domain::picture::{THUMB_EDGES, thumb_edge};

/// The image types a cache entry can be (its extension; `ServeFile` derives the content type).
const ENTRY_EXTS: [&str; 6] = ["jpg", "png", "webp", "gif", "bmp", "avif"];

/// The quality of the WebP copies (0–100). At 80 a cover looks like the JPEG of 85 it replaced, in
/// about two thirds of the bytes.
const WEBP_QUALITY: f32 = 80.0;

/// The longest side of a picture kept for a page about something that isn't in the library.
const PASSING_EDGE: u32 = 1000;

/// The side of each of the four covers in a playlist's picture.
const QUARTER: u32 = 512;

/// Thumbnails decoded at once: a 3000² cover is 36 MB decoded, and the server's budget is small.
const THUMB_WORKERS: usize = 2;

/// A kept picture smaller than this isn't worth making lighter.
const LIGHT_ENOUGH: u64 = 60 * 1024;

/// The art cache directory and its budget. Cheap to clone (one per adapter state).
#[derive(Debug, Clone)]
pub struct ArtCache {
    dir: PathBuf,
    /// The directory's byte budget, its size kept in memory (`disk_cache::Budget`).
    budget: Arc<disk_cache::Budget>,
    thumbs: Arc<Semaphore>,
    /// Which cover lies in which library folder.
    folders: Arc<sidecar::Folders>,
    /// Which picture each edition shows.
    marks: Arc<marks::Marks>,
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
        let abs = f.at.abs();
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

/// The covers the library itself has for `album` (chosen by a person, in its files, beside them), in
/// precedence order.
pub async fn sources(store: &Store, art: &ArtCache, album: Id<Release>) -> Result<Vec<Source>, StoreError> {
    let mut out: Vec<Source> = store.chosen_cover(album).await?.map(Source::Fetched).into_iter().collect();
    out.extend(embedded_candidates(&store.release_art_files(album).await?));
    out.extend(art.folders.beside(store, album).await?.map(Source::Sidecar));
    Ok(out)
}

/// `album`'s cover as a file in the art cache (`size`: a thumbnail's longest edge), or `None` when
/// it has none. A source that can't be read (a file changed or removed since the scan) is skipped.
/// With no picture of its own it shows another edition's of the same album.
pub async fn cover(
    store: &Store,
    art: &ArtCache,
    album: Id<Release>,
    size: Option<u32>,
) -> Result<Option<PathBuf>, StoreError> {
    if let Some(found) = cover_of_its_own(store, art, album, size).await? {
        return Ok(Some(found));
    }
    let size = thumb_edge(size);
    for beside in store.editions_beside(album).await? {
        if let Some(found) = own_cover(store, art, beside, size).await? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// [`cover`] without the other editions': whether this one still needs a picture.
pub async fn cover_of_its_own(
    store: &Store,
    art: &ArtCache,
    album: Id<Release>,
    size: Option<u32>,
) -> Result<Option<PathBuf>, StoreError> {
    let size = thumb_edge(size);
    if let Some(found) = art.first(store.chosen_cover(album).await?.map(Source::Fetched), size).await {
        return Ok(Some(found));
    }
    // Each step only when the one before has nothing: most covers are in the tags, and their
    // folder is never looked at.
    if let Some(found) = art.first(embedded_candidates(&store.release_art_files(album).await?), size).await {
        return Ok(Some(found));
    }
    let beside = art.folders.beside(store, album).await?.map(Source::Sidecar);
    if let Some(found) = art.first(beside, size).await {
        return Ok(Some(found));
    }
    // An upload of a song that is on an album shows that album's cover, not a frame of its video.
    if let Some(of) = store.cover_of_the_song(album).await?
        && let Some(found) = own_cover(store, art, of, size).await?
    {
        return Ok(Some(found));
    }
    let fetched = store.release_pictures(album).await?.into_iter().map(|p| Source::Fetched(p.hash));
    Ok(art.first(fetched, size).await)
}

/// `album`'s cover from its files, its folder or what was fetched for it.
async fn own_cover(
    store: &Store,
    art: &ArtCache,
    album: Id<Release>,
    size: Option<u32>,
) -> Result<Option<PathBuf>, StoreError> {
    let own = sources(store, art, album).await?;
    let fetched = store.release_pictures(album).await?.into_iter().map(|p| Source::Fetched(p.hash));
    Ok(art.first(own.into_iter().chain(fetched), size).await)
}

/// How many of a playlist's songs are looked at for its picture.
const PICTURED_ENTRIES: u32 = 60;
/// How many of their albums are asked for a cover before the picture is made of what there is.
const PICTURED_ALBUMS: usize = 12;

/// A playlist's picture: the covers of its first four albums that have one, or the first alone when
/// there are fewer. Made once for these four, whatever playlist and whoever asks. `None`: no covers.
pub async fn playlist_cover(
    store: &Store,
    art: &ArtCache,
    playlist: Id<Playlist>,
    size: Option<u32>,
) -> Result<Option<PathBuf>, StoreError> {
    let songs = store.playlist_first(playlist, PICTURED_ENTRIES).await?;
    let tracks = store.playable_tracks(&songs).await?;
    let mut albums: Vec<Id<Release>> = Vec::new();
    for album in songs.iter().filter_map(|r| Some(tracks.get(r)?.album_id)) {
        if !albums.contains(&album) {
            albums.push(album);
        }
    }
    let (mut first, mut four) = (None, Vec::with_capacity(4));
    for album in albums.into_iter().take(PICTURED_ALBUMS) {
        if let Some(path) = cover(store, art, album, Some(QUARTER)).await? {
            first.get_or_insert(album);
            four.push(path);
            if four.len() == 4 {
                break;
            }
        }
    }
    if let Ok(four) = <[PathBuf; 4]>::try_from(four)
        && let Some(whole) = art.four_in_one(four).await
    {
        return Ok(Some(art.sized(whole, thumb_edge(size)).await));
    }
    match first {
        Some(album) => cover(store, art, album, size).await,
        None => Ok(None),
    }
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
        Ok(Self {
            dir,
            budget,
            thumbs: Arc::new(Semaphore::new(THUMB_WORKERS)),
            folders: Arc::default(),
            marks: Arc::default(),
        })
    }

    /// The first of `sources` with a usable image, at `edge`.
    async fn first(&self, sources: impl IntoIterator<Item = Source>, edge: Option<u32>) -> Option<PathBuf> {
        for source in sources {
            if let Some(original) = self.original(&source).await {
                return Some(self.sized(original, edge).await);
            }
        }
        None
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

    /// Make the pictures kept before they were WebP lighter: the fetched ones (shown only; a
    /// downloaded song's file asks its provider for the largest again) and the copies of the covers
    /// in the files. Each keeps its name. One at a time, so pages are served meanwhile. Answers how
    /// many, and the bytes saved.
    pub async fn lighten(&self) -> (usize, u64) {
        let (mut made, mut saved) = (0, 0);
        for dir in [self.kept_dir(), self.dir.clone()] {
            for entry in heavy(&dir) {
                let one = tokio::task::spawn_blocking(move || lighten_one(&entry)).await.unwrap_or(Ok(0));
                match one {
                    Ok(0) => {}
                    Ok(n) => {
                        made += 1;
                        saved += n;
                    }
                    Err(e) => debug!(error = %e, "a kept picture stays as it is"),
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        }
        (made, saved)
    }

    /// A picture fetched for something not in the library (an album or artist page from
    /// MusicBrainz or the catalogue), kept under `key` with the cache's other entries: trimmed
    /// least recently used first, since its source can be asked again.
    pub async fn remembered(&self, key: &str) -> Option<PathBuf> {
        self.find(&remembered_stem(key)).await
    }

    /// Keep `bytes` as the picture for `key` ([`ArtCache::remembered`]). `None`: no image a
    /// browser shows, or it can't be written (logged).
    pub async fn remember(&self, key: &str, bytes: &[u8]) -> Option<PathBuf> {
        let ext = sniff(bytes)?;
        let owned = bytes.to_vec();
        let light = tokio::task::spawn_blocking(move || lighter(&owned)).await.ok().flatten();
        match light {
            Some(webp) => self.put(&remembered_stem(key), "webp", &webp).await,
            None => self.put(&remembered_stem(key), ext, bytes).await,
        }
    }

    /// Whether `key` was found to have no picture less than `MISS_KEPT` ago ([`ArtCache::miss`]).
    pub fn missed(&self, key: &str) -> bool {
        self.missed_within(key, MISS_KEPT)
    }

    /// [`ArtCache::missed`], for a memory of another length.
    pub fn missed_within(&self, key: &str, kept: std::time::Duration) -> bool {
        let marker = self.dir.join(format!("{}.miss", remembered_stem(key)));
        let age = std::fs::metadata(&marker).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        age.is_some_and(|a| a < kept)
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
    async fn find(&self, stem: &str) -> Option<PathBuf> {
        let mut names = ENTRY_EXTS.map(|ext| self.dir.join(format!("{stem}.{ext}"))).into_iter();
        // The disk may be asleep: off the runtime.
        let look = move || names.find(|p| p.is_file()).inspect(|hit| disk_cache::touch(hit));
        tokio::task::spawn_blocking(look).await.ok().flatten()
    }

    /// Store `bytes` as `stem.ext`, then trim the cache.
    async fn put(&self, stem: &str, ext: &str, bytes: &[u8]) -> Option<PathBuf> {
        let entry = self.dir.join(format!("{stem}.{ext}"));
        let (to, owned) = (entry.clone(), bytes.to_vec());
        let written = tokio::task::spawn_blocking(move || disk_cache::write_entry(&to, &owned)).await;
        if let Err(e) = written.unwrap_or_else(|e| Err(std::io::Error::other(e))) {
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
                if let Some(hit) = self.find(&embedded_stem(hash)).await {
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
                if let Some(hit) = self.find(&stem).await {
                    return Some(hit);
                }
                let bytes = tokio::fs::read(path).await.ok()?;
                let ext = sniff(&bytes).or_else(|| sidecar_ext(path))?;
                self.put(&stem, ext, &bytes).await
            }
        }
    }

    /// Four covers as one square picture, two by two. `None`: one can't be decoded, or it can't be kept.
    async fn four_in_one(&self, four: [PathBuf; 4]) -> Option<PathBuf> {
        let mut h = blake3::Hasher::new();
        for path in &four {
            // An entry's name says which picture it is.
            h.update(path.file_name()?.as_encoded_bytes());
            h.update(b"/");
        }
        let stem = format!("q-{}", &h.finalize().to_hex()[..32]);
        if let Some(hit) = self.find(&stem).await {
            return Some(hit);
        }
        let _permit = self.thumbs.acquire().await.ok()?;
        let made = tokio::task::spawn_blocking(move || quarters(&four)).await.ok().flatten()?;
        self.put(&stem, "webp", &made).await
    }

    /// `original`, or its thumbnail with longest side `edge`. A cover already that small, or one
    /// that can't be decoded, is its own thumbnail (a hard link, so it's decided once).
    pub async fn sized(&self, original: PathBuf, edge: Option<u32>) -> PathBuf {
        let Some(edge) = edge else { return original };
        let Some(stem) = original.file_stem().and_then(|s| s.to_str()).map(|s| format!("{s}-{edge}")) else {
            return original;
        };
        if let Some(hit) = self.find(&stem).await {
            return hit;
        }
        let Ok(_permit) = self.thumbs.acquire().await else { return original };
        let src = original.clone();
        let made = tokio::task::spawn_blocking(move || thumbnail(&src, edge)).await.ok().flatten();
        if let Some(webp) = made {
            return self.put(&stem, "webp", &webp).await.unwrap_or(original);
        }
        let ext = original.extension().and_then(|x| x.to_str()).unwrap_or("jpg");
        let (from, entry) = (original.clone(), self.dir.join(format!("{stem}.{ext}")));
        tokio::task::spawn_blocking(move || alias(&from, entry)).await.ok().flatten().unwrap_or(original)
    }
}

/// `original` under the name `entry` too (a hard link, else a copy).
fn alias(original: &Path, entry: PathBuf) -> Option<PathBuf> {
    let part = disk_cache::Part::of(&entry);
    std::fs::hard_link(original, &part.0).or_else(|_| std::fs::copy(original, &part.0).map(drop)).ok()?;
    std::fs::rename(&part.0, &entry).ok()?;
    Some(entry)
}

/// The originals in `dir` still in an older, heavier format.
fn heavy(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let old = |p: &Path| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let original = name.matches('-').count() == 1 && ["f-", "e-", "s-", "o-"].iter().any(|k| name.starts_with(k));
        original && p.extension().is_some_and(|x| x == "jpg" || x == "png")
    };
    entries
        .flatten()
        .filter(|e| e.metadata().is_ok_and(|m| m.is_file() && m.len() > LIGHT_ENOUGH))
        .map(|e| e.path())
        .filter(|p| old(p))
        .collect()
}

/// The bytes saved. The WebP is in place before the old file goes, so a reader always finds one.
fn lighten_one(entry: &Path) -> std::io::Result<u64> {
    let bytes = std::fs::read(entry)?;
    let Some(webp) = lighter(&bytes) else { return Ok(0) };
    disk_cache::write_entry(&entry.with_extension("webp"), &webp)?;
    std::fs::remove_file(entry)?;
    Ok((bytes.len() - webp.len()) as u64)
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
    let in_ape = ape_pictures(file, tagged.file_type(), opts)?;
    let pictures: Vec<(&Picture, &'static str)> = tagged
        .tags()
        .iter()
        .flat_map(lofty::tag::Tag::pictures)
        .chain(&in_ape)
        .filter_map(|p| Some((p, picture_ext(p)?)))
        .collect();
    let hash_of = |p: &Picture| blake3::hash(p.data()).to_hex().to_string();
    let chosen = pictures
        .iter()
        .find(|(p, _)| hash_of(p) == want)
        .or_else(|| pictures.iter().find(|(p, _)| p.pic_type() == PictureType::CoverFront))
        .or_else(|| pictures.first());
    Ok(chosen.map(|(p, ext)| Extracted { bytes: p.data().to_vec(), ext, hash: hash_of(p) }))
}

/// The type of a picture chorus shows, by its bytes.
pub(crate) fn mime_of(bytes: &[u8]) -> Option<&'static str> {
    sniff(bytes)?;
    Some(image::guess_format(bytes).ok()?.to_mime_type())
}

/// The extension of an image by its bytes, for the types a browser shows.
fn sniff(bytes: &[u8]) -> Option<&'static str> {
    extension_of(image::guess_format(bytes).ok()?.to_mime_type())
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

/// A WebP of `original` with longest side `edge`; `None` when it is already that small or can't
/// be decoded (then the original serves).
fn thumbnail(original: &Path, edge: u32) -> Option<Vec<u8>> {
    let bytes = std::fs::read(original).ok()?;
    let img =
        decoded(&bytes).map_err(|e| debug!(file = %original.display(), error = %e, "cover not decodable")).ok()?;
    (img.width().max(img.height()) > edge).then(|| as_webp(&img, edge))?
}

/// A picture that only passes by (`ArtCache::remember`), as a WebP no larger than [`PASSING_EDGE`].
/// `None` when that saves nothing, or it can't be decoded.
fn lighter(bytes: &[u8]) -> Option<Vec<u8>> {
    let webp = as_webp(&decoded(bytes).ok()?, PASSING_EDGE)?;
    (webp.len() < bytes.len()).then_some(webp)
}

/// Four pictures cropped to squares, two by two, as a WebP.
fn quarters(four: &[PathBuf; 4]) -> Option<Vec<u8>> {
    let mut whole = image::RgbImage::new(QUARTER * 2, QUARTER * 2);
    for (path, (x, y)) in four.iter().zip([(0, 0), (QUARTER, 0), (0, QUARTER), (QUARTER, QUARTER)]) {
        let img = decoded(&std::fs::read(path).ok()?).ok()?;
        let tile = img.resize_to_fill(QUARTER, QUARTER, image::imageops::FilterType::CatmullRom).to_rgb8();
        image::imageops::replace(&mut whole, &tile, i64::from(x), i64::from(y));
    }
    as_webp(&whole.into(), QUARTER * 2)
}

pub(crate) fn decoded(bytes: &[u8]) -> Result<image::DynamicImage, String> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().map_err(|e| e.to_string())
}

/// `img` as a WebP with its longest side at most `edge`.
fn as_webp(img: &image::DynamicImage, edge: u32) -> Option<Vec<u8>> {
    let small = if img.width().max(img.height()) > edge {
        img.resize(edge, edge, image::imageops::FilterType::CatmullRom).to_rgb8()
    } else {
        img.to_rgb8()
    };
    let made = webp::Encoder::from_rgb(&small, small.width(), small.height()).encode(WEBP_QUALITY);
    (!made.is_empty()).then(|| made.to_vec())
}

#[cfg(test)]
mod tests;
