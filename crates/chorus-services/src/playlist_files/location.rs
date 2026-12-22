//! How a playlist file names its songs, and what a name in it points at: relative paths, URIs, and the
//! portable form entries are stored with.

use std::path::{Component, Path, PathBuf};

use chorus_domain::id::LibraryDirId;
use chorus_domain::playlist::EntryHints;

use super::places::Places;
use super::{DocEntry, Format};

/// A song (absolute) as the playlist file at `file` names it: relative to the file's folder
/// when the song's library directory also holds the file (so the tree can move, and a phone
/// with the same layout plays it), else absolute (places.rs). XSPF locations are URIs, so they
/// are percent-encoded (an absolute one as `file://`); M3U8 lines are plain paths.
pub(super) fn location_of(format: Format, file: &Path, song: &Path) -> String {
    let rel = file.parent().map_or_else(|| song.to_owned(), |from| relative_to(from, song));
    let p = rel.to_string_lossy();
    match format {
        Format::Xspf | Format::Jspf => encode_uri_path(&p),
        Format::M3u8 | Format::Nsp | Format::Csv => p.into_owned(),
    }
}

/// `to` as seen from the directory `from`, both absolute and clean (`../` where they part).
/// Always relative (the owner, session 009): a playlist folder and the music can then move
/// together. Purely lexical; a dozen lines, so no crate (`pathdiff` does the same).
pub(super) fn relative_to(from: &Path, to: &Path) -> PathBuf {
    let (a, b): (Vec<_>, Vec<_>) = (from.components().collect(), to.components().collect());
    let shared = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut out = PathBuf::new();
    for _ in shared..a.len() {
        out.push("..");
    }
    for c in &b[shared..] {
        out.push(c);
    }
    out
}

fn encode_uri_path(p: &str) -> String {
    let mut out = String::with_capacity(p.len());
    for b in p.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/!$&'()*+,;=:@".contains(&b) {
            out.push(char::from(b));
        } else {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            out.extend(['%', char::from(HEX[usize::from(b >> 4)]), char::from(HEX[usize::from(b & 15)])]);
        }
    }
    out
}

fn decode_uri_path(p: &str) -> String {
    let bytes = p.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(h) = p.get(i + 1..i + 3)
            && let Ok(b) = u8::from_str_radix(h, 16)
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The library file a location points at (its directory and the path inside it), if it points
/// inside a library directory. XSPF and JSPF locations are URIs (percent-decoded); an M3U line
/// is a plain path unless it says `file://`.
pub fn library_path_of(
    location: &str,
    format: Format,
    playlist_file: &Path,
    places: &Places,
) -> Option<(LibraryDirId, String)> {
    places.locate(&absolute_location(location, format, playlist_file)?)
}

/// Where a file's location points, as a clean absolute path; `None` for a URL.
fn absolute_location(location: &str, format: Format, playlist_file: &Path) -> Option<PathBuf> {
    let loc = match (location.strip_prefix("file://"), format) {
        (Some(rest), _) => decode_uri_path(rest),
        (None, Format::Xspf | Format::Jspf) => decode_uri_path(location),
        (None, Format::M3u8 | Format::Nsp | Format::Csv) => location.to_owned(),
    };
    if loc.contains("://") {
        return None;
    }
    let joined = playlist_file.parent()?.join(&loc);
    let mut clean = PathBuf::new();
    for c in joined.components() {
        match c {
            Component::ParentDir => {
                clean.pop();
            }
            Component::CurDir => {}
            other => clean.push(other),
        }
    }
    Some(clean)
}

/// A playlist file being read: its format, where it is (absolute), and the library
/// directories its locations may point into.
#[derive(Debug, Clone, Copy)]
pub struct FileAt<'a> {
    pub format: Format,
    pub file: &'a Path,
    pub places: &'a Places,
}

impl FileAt<'_> {
    pub(super) fn library_path(&self, location: &str) -> Option<(LibraryDirId, String)> {
        library_path_of(location, self.format, self.file, self.places)
    }
}

/// The hints kept for an entry read from a file. A location's relative form depends on where
/// the file is, so it is stored without one ([`Places::portable`]). URLs are kept as written.
/// ([`written_location`] turns it back for another file.)
pub(super) fn stored_hints(e: &DocEntry, at: FileAt<'_>) -> EntryHints {
    let mut h = e.hints.clone();
    if let Some(loc) = &h.location
        && let Some(abs) = absolute_location(loc, at.format, at.file)
    {
        h.location = Some(at.places.portable(&abs));
    }
    h
}

/// A stored location as the file at `file` writes it ([`location_of`]); a URL as it is.
pub(super) fn written_location(format: Format, places: &Places, file: &Path, stored: &str) -> String {
    if stored.contains("://") {
        return stored.to_owned();
    }
    // A song in a directory that is gone keeps its stored text.
    places.portable_file(stored).map_or_else(|| stored.to_owned(), |abs| location_of(format, file, &abs))
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Id;

    use super::super::places::test_support::dir;
    use super::*;

    fn lib_places(playlist_dir: Option<&str>) -> Places {
        let dirs = vec![dir(1, "/lib"), dir(2, "/more")];
        Places::new(dirs, playlist_dir.map(PathBuf::from)).unwrap()
    }

    #[test]
    fn locations_point_back_into_the_library() {
        let places = lib_places(None);
        let lib = |rel: &str| Some((Id::from_raw(1), rel.to_owned()));
        let file = Path::new("/lib/Playlists/owner/Moods/Late.m3u8");
        let song = Path::new("/lib/Sync/Burial/Untrue/02 Archangel #1.opus");
        let m3u = location_of(Format::M3u8, file, song);
        assert_eq!(m3u, "../../../Sync/Burial/Untrue/02 Archangel #1.opus");
        let xspf = location_of(Format::Xspf, file, song);
        assert_eq!(xspf, "../../../Sync/Burial/Untrue/02%20Archangel%20%231.opus");
        for (loc, f) in [(m3u, Format::M3u8), (xspf, Format::Xspf)] {
            assert_eq!(library_path_of(&loc, f, file, &places), lib("Sync/Burial/Untrue/02 Archangel #1.opus"));
        }
        assert_eq!(library_path_of("../../../Sync/100%25.opus", Format::M3u8, file, &places), lib("Sync/100%25.opus"));
        assert_eq!(library_path_of("https://www.youtube.com/watch?v=x", Format::M3u8, file, &places), None);
        assert_eq!(library_path_of("../../../../etc/passwd", Format::M3u8, file, &places), None, "outside the library");
        assert_eq!(library_path_of("file:///lib/Sync/a%C3%A9.opus", Format::M3u8, file, &places), lib("Sync/aé.opus"));
    }

    /// A song in another directory than the playlist file is still named relative (the owner,
    /// session 009), and read back into that directory, as is an absolute location another
    /// player wrote; so is a song seen from a playlist folder outside every directory.
    #[test]
    fn songs_in_another_directory_are_named_relative() {
        let places = lib_places(None);
        let file = Path::new("/lib/Playlists/owner/Late.m3u8");
        let song = Path::new("/more/Burial/1 a.opus");
        assert_eq!(location_of(Format::M3u8, file, song), "../../../more/Burial/1 a.opus");
        assert_eq!(location_of(Format::Xspf, file, song), "../../../more/Burial/1%20a.opus");
        for (loc, f) in
            [("../../../more/Burial/1%20a.opus", Format::Xspf), ("file:///more/Burial/1%20a.opus", Format::Xspf)]
        {
            assert_eq!(
                library_path_of(loc, f, file, &places),
                Some((Id::from_raw(2), "Burial/1 a.opus".into())),
                "{loc}"
            );
        }
        let file = Path::new("/srv/playlists/owner/Late.m3u8");
        assert_eq!(location_of(Format::M3u8, file, Path::new("/lib/A/1.flac")), "../../../lib/A/1.flac");
        // Stored song locations don't depend on the playlist file, nor on which directory is first.
        let (lib, more) = (dir(1, "/lib").uid, dir(2, "/more").uid);
        assert_eq!(places.portable(Path::new("/lib/A/1.flac")), format!("chorus-dir:{lib}/A/1.flac"));
        assert_eq!(places.portable(song), format!("chorus-dir:{more}/Burial/1 a.opus"));
        assert_eq!(places.portable_file(&format!("chorus-dir:{lib}/A/1.flac")).unwrap(), Path::new("/lib/A/1.flac"));
        assert_eq!(places.portable_file("/elsewhere/1 a.opus").unwrap(), Path::new("/elsewhere/1 a.opus"));
    }

    fn places_dir_uid() -> chorus_domain::id::LibraryDirUid {
        super::super::places::test_support::dir(1, "/lib").uid
    }

    /// research/12: an unmatched entry's location is re-based for the file it is written to.
    #[test]
    fn stored_locations_are_rebased_per_file() {
        let places = Places::new(vec![super::super::places::test_support::dir(1, "/lib")], None).unwrap();
        let src = Path::new("/lib/Sync/Spotify/M3U/a.m3u8");
        let at = FileAt { format: Format::M3u8, file: src, places: &places };
        let mut e = DocEntry::default();
        e.hints.location = Some("../Tracks/X/Gone.ogg".into());
        let stored = format!("chorus-dir:{}/Sync/Spotify/Tracks/X/Gone.ogg", places_dir_uid());
        assert_eq!(stored_hints(&e, at).location, Some(stored.clone()));
        e.hints.location = Some("../../../../elsewhere/b.ogg".into());
        assert_eq!(stored_hints(&e, at).location.as_deref(), Some("/elsewhere/b.ogg"), "outside: absolute");
        // Written into a file two folders down.
        let to = Path::new("/lib/Playlists/owner/b.m3u8");
        assert_eq!(written_location(Format::M3u8, &places, to, &stored), "../../Sync/Spotify/Tracks/X/Gone.ogg");
        // A song in a directory that is gone keeps its stored text.
        let gone = "chorus-dir:00000000-0000-7000-8000-000000000000/x.ogg";
        assert_eq!(written_location(Format::M3u8, &places, to, gone), gone);
        // Outside the library too: relative, always (the owner, session 009).
        assert_eq!(written_location(Format::Xspf, &places, to, "/elsewhere/b c.ogg"), "../../../elsewhere/b%20c.ogg");
        assert_eq!(written_location(Format::M3u8, &places, to, "https://y.t/x"), "https://y.t/x");
    }
}
