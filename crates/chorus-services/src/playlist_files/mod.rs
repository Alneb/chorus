//! Playlist files: the two-way mirror of the playlists in the DB.
//!
//! Every format reads into and writes from one [`Doc`]: a title and entries, each entry its
//! [`EntryHints`] plus the chorus ids we wrote (so an edit made outside maps back onto the same
//! entries). Formats: [`m3u8`] (ours), [`xspf`] (the `xspf` crate), [`jspf`] (ours, serde), and only read:
//! [`csv`] (Spotify's, by Exportify) and [`nsp`] (Navidrome's rules).

pub(crate) mod bring;
mod csv;
pub mod erase;
pub mod exports;
pub mod import;
pub mod jspf;
mod links;
pub mod location;
pub mod m3u8;
pub mod made;
mod named;
mod nsp;
mod otherwise;
pub mod places;
pub mod relocate;
mod rules;
pub mod sync;
pub mod xspf;

use chorus_domain::playlist::EntryHints;
use chorus_domain::stream::StreamRef;
use chorus_domain::time::UnixMs;

/// A playlist as a file holds it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Doc {
    pub title: Option<String>,
    /// Where the playlist itself comes from (a ListenBrainz playlist URL), when the file says.
    pub identifier: Option<String>,
    /// When it was made, when the file says so (JSPF).
    pub made_at: Option<UnixMs>,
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
    /// The stream this entry plays, when it isn't a file: an entry that is a URL on purpose, not a
    /// broken path (DISCOVERY.md §14). Its location is that stream's URL.
    pub remote: Option<StreamRef>,
    /// When the song was added to the playlist, when the file says so (JSPF).
    pub added_at: Option<UnixMs>,
}

pub use chorus_domain::playlist::FileFormat as Format;

/// Render a playlist in a format.
pub fn write(format: Format, doc: &Doc) -> String {
    match format {
        Format::M3u8 => m3u8::write(doc),
        Format::Xspf => xspf::write(doc),
        Format::Jspf => jspf::write(doc),
        // One holds rules, not songs, and one is Spotify's: no playlist is written as either (`Format::MIRRORED`).
        Format::Nsp | Format::Csv => String::new(),
    }
}

/// Read a playlist; `None` when the bytes aren't this format (an M3U is always readable).
pub fn read(format: Format, bytes: &[u8]) -> Option<Doc> {
    // An empty file is one that was cut short (a full disk, a sync tool part-way), not a playlist whose
    // every song was taken out: M3U8 alone would read as that.
    if bytes.trim_ascii().is_empty() {
        return None;
    }
    match format {
        Format::M3u8 => Some(m3u8::read(&String::from_utf8_lossy(bytes))),
        Format::Xspf => xspf::read(bytes),
        Format::Jspf => jspf::read(bytes),
        Format::Csv => csv::read(bytes),
        Format::Nsp => None,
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

/// Reads every playlist under `CHORUS_PLAYLIST_SAMPLES` (the owner's real files; skipped when
/// unset) and prints what each reader got, so a regression on real shapes shows up.
#[cfg(test)]
mod real_files {
    use super::*;

    #[test]
    fn real_playlists_read() {
        let Ok(root) = std::env::var("CHORUS_PLAYLIST_SAMPLES") else { return };
        let mut seen = 0;
        for e in walkdir::WalkDir::new(&root).into_iter().filter_map(Result::ok) {
            let Some(format) = Format::of_path(e.path()) else { continue };
            let bytes = std::fs::read(e.path()).unwrap();
            let doc =
                read(format, &bytes).unwrap_or_else(|| panic!("{} did not read as {format:?}", e.path().display()));
            let with = |f: fn(&DocEntry) -> bool| doc.entries.iter().filter(|x| f(x)).count();
            println!(
                "{:?} {} entries={} mbid={} location={} title={}",
                format,
                e.path().strip_prefix(&root).unwrap().display(),
                doc.entries.len(),
                with(|x| x.hints.recording_mbid.is_some()),
                with(|x| x.hints.location.is_some()),
                with(|x| x.hints.title.is_some()),
            );
            assert!(!doc.entries.is_empty(), "{} read as empty", e.path().display());
            seen += 1;
        }
        assert!(seen > 0, "no playlists under {root}");
    }
}
