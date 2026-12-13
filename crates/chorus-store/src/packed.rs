//! Kept text, deflated: a source's JSON answer shrinks about eightfold. Deflate and not zstd
//! (METADATA.md §10 said zstd): `flate2` is already in the binary for archives and tags, and these
//! rows are read one at a time, where the ratio's difference doesn't show.

use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;

pub(crate) fn pack(text: &str) -> Vec<u8> {
    let mut e = DeflateEncoder::new(Vec::new(), Compression::default());
    // Writing into memory can't fail.
    let _ = e.write_all(text.as_bytes());
    e.finish().unwrap_or_default()
}

/// `None` for bytes that aren't a packed text.
pub(crate) fn unpack(bytes: &[u8]) -> Option<String> {
    let mut out = String::new();
    DeflateDecoder::new(bytes).read_to_string(&mut out).ok()?;
    Some(out)
}
