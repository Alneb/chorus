//! An album's cover, to be written into its files that have no picture
//! (docs/design/TAGS-AND-RENAMER.md §Covers). A plan names it by its hash; the bytes are looked up
//! again when the file is written, and must still be the ones the person saw.

use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;

use chorus_domain::entity::Release;
use chorus_domain::id::Id;
use chorus_store::{Store, StoreError};
use image::codecs::jpeg::JpegEncoder;
use lofty::picture::{MimeType, Picture, PictureType};
use tracing::debug;

use crate::art::{self, ArtCache};

/// A picture larger than this is made smaller: every song of the album carries it, and a FLAC block
/// holds 16 MiB at most.
const LARGEST: usize = 8 * 1024 * 1024;
/// The longest side of one that is made anew.
const EDGE: u32 = 1500;
const JPEG_QUALITY: u8 = 90;

/// Where the library and its covers are.
#[derive(Debug, Clone, Copy)]
pub struct Shelf<'a> {
    pub store: &'a Store,
    pub art: &'a ArtCache,
}

/// A front cover as it goes into a file.
#[derive(Debug, Clone)]
pub(super) struct Cover {
    /// Blake3 in hex, as the raw tags name a picture.
    pub hash: String,
    pub picture: Picture,
}

impl Cover {
    /// JPEG and PNG, which every player shows, stay as they are; another kind becomes a JPEG.
    pub(super) fn of(bytes: Vec<u8>) -> Option<Self> {
        let (bytes, mime) = match art::mime_of(&bytes) {
            Some("image/jpeg") if bytes.len() <= LARGEST => (bytes, MimeType::Jpeg),
            Some("image/png") if bytes.len() <= LARGEST => (bytes, MimeType::Png),
            Some(_) => (as_jpeg(&bytes)?, MimeType::Jpeg),
            None => return None,
        };
        let picture = Picture::unchecked(bytes).pic_type(PictureType::CoverFront).mime_type(mime).build();
        Some(Self { hash: hash_of(&picture), picture })
    }
}

/// The name of a picture in the raw tags and in a plan.
pub(super) fn hash_of(p: &Picture) -> String {
    blake3::hash(p.data()).to_hex().to_string()
}

fn as_jpeg(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut img = art::decoded(bytes).map_err(|e| debug!(error = %e, "a cover can't be decoded")).ok()?;
    if img.width().max(img.height()) > EDGE {
        img = img.resize(EDGE, EDGE, image::imageops::FilterType::CatmullRom);
    }
    let mut out = Cursor::new(Vec::new());
    JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY).encode_image(&img.to_rgb8()).ok()?;
    Some(out.into_inner())
}

/// The covers of the albums a change goes through; the last is kept, as its songs follow each other.
#[derive(Debug, Default)]
pub(super) struct Covers(Option<(Id<Release>, Option<Arc<Cover>>)>);

impl Covers {
    /// The cover `album` shows of its own; another edition's is not written into its files.
    pub(super) async fn of(&mut self, shelf: Shelf<'_>, album: Id<Release>) -> Result<Option<Arc<Cover>>, StoreError> {
        if let Some((of, cover)) = &self.0
            && *of == album
        {
            return Ok(cover.clone());
        }
        let shown = art::cover_of_its_own(shelf.store, shelf.art, album, None).await?;
        let read = move |path: PathBuf| Cover::of(std::fs::read(path).ok()?).map(Arc::new);
        let cover = match shown {
            Some(path) => tokio::task::spawn_blocking(move || read(path)).await.ok().flatten(),
            None => None,
        };
        self.0 = Some((album, cover.clone()));
        Ok(cover)
    }
}
