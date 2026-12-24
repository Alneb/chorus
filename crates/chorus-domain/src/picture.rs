//! Pictures (covers, artists' portraits) as every layer names them: the thumbnail edges the server
//! makes, which clients round their wishes to as well (COVER-ART.md §Thumbnails), so one picture at
//! one edge has one URL and one cache entry everywhere.

/// Thumbnail edges (the longest side, pixels). A request is rounded up to the next one, so a
/// client asking for every size in between costs at most five entries per cover; above the
/// largest, the original is served. Never upscaled.
pub const THUMB_EDGES: [u32; 5] = [64, 128, 256, 512, 1024];

/// The edge to serve for a requested size: `None` means the original.
pub fn thumb_edge(size: Option<u32>) -> Option<u32> {
    let want = size.filter(|s| *s > 0)?;
    THUMB_EDGES.into_iter().find(|e| *e >= want)
}

/// The file ending of a picture type chorus shows; `None` for another. GIF, BMP and AVIF are the few handed on
/// as they are: a browser and a phone show them.
pub fn extension_of(mime: &str) -> Option<&'static str> {
    match mime {
        "image/jpeg" => Some("jpg"),
        "image/png" => Some("png"),
        "image/webp" => Some("webp"),
        "image/gif" => Some("gif"),
        "image/bmp" => Some("bmp"),
        "image/avif" => Some("avif"),
        _ => None,
    }
}
