//! Playlist files: the two-way mirror of the playlists in the DB (REFACTOR-base-schema.md §10,
//! research/09 §B7, research/11).
//!
//! Every format reads into and writes from one [`Doc`]: a title and entries, each entry its
//! [`EntryHints`] plus the chorus ids we wrote (so an edit made outside maps back onto the same
//! entries). Formats: [`m3u8`] (ours), [`xspf`] (the `xspf` crate), [`jspf`] (ours, serde).

pub mod jspf;
pub mod m3u8;
pub mod xspf;

use chorus_domain::playlist::EntryHints;

/// A playlist as a file holds it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Doc {
    pub title: Option<String>,
    pub entries: Vec<DocEntry>,
}

/// One entry of a file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocEntry {
    pub hints: EntryHints,
    /// Our entry's uuid, when we wrote this entry.
    pub entry_uuid: Option<String>,
    /// The recording's uuid, when it was matched as we wrote it.
    pub recording_uuid: Option<String>,
}

chorus_domain::wire_enum! {
    /// A playlist file format (`playlist_file.format`).
    pub enum Format {
        M3u8 = "m3u8",
        Xspf = "xspf",
        Jspf = "jspf",
    }
}

impl Format {
    /// The format a file name says (`.m3u` is read as M3U8: UTF-8 is the safe guess today).
    pub fn of_path(path: &std::path::Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "m3u8" | "m3u" => Some(Self::M3u8),
            "xspf" => Some(Self::Xspf),
            "jspf" => Some(Self::Jspf),
            _ => None,
        }
    }

    pub const fn extension(self) -> &'static str {
        self.as_str()
    }

    pub fn write(self, doc: &Doc) -> String {
        match self {
            Self::M3u8 => m3u8::write(doc),
            Self::Xspf => xspf::write(doc),
            Self::Jspf => jspf::write(doc),
        }
    }

    /// `None` when the bytes aren't this format (an M3U is always readable).
    pub fn read(self, bytes: &[u8]) -> Option<Doc> {
        match self {
            Self::M3u8 => Some(m3u8::read(&String::from_utf8_lossy(bytes))),
            Self::Xspf => xspf::read(bytes),
            Self::Jspf => jspf::read(bytes),
        }
    }
}

/// The recording MBID in a MusicBrainz URL (`https://musicbrainz.org/recording/<mbid>`).
pub(crate) fn mbid_from_identifier(id: &str) -> Option<String> {
    let rest = id.trim().trim_end_matches('/');
    let mbid = rest.rsplit_once("/recording/")?.1;
    (mbid.len() == 36 && mbid.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')).then(|| mbid.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_and_mbids_are_recognised() {
        assert_eq!(Format::of_path("a/b.M3U".as_ref()), Some(Format::M3u8));
        assert_eq!(Format::of_path("a/b.jspf".as_ref()), Some(Format::Jspf));
        assert_eq!(Format::of_path("a/b.txt".as_ref()), None);
        assert_eq!(
            mbid_from_identifier("https://musicbrainz.org/recording/3A3B1D4E-5F60-4A7B-8C9D-0E1F2A3B4C5D/").as_deref(),
            Some("3a3b1d4e-5f60-4a7b-8c9d-0e1f2a3b4c5d")
        );
        assert_eq!(mbid_from_identifier("https://example.org/recording/nope"), None);
    }
}
