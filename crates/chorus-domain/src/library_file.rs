//! What a file in the library is to chorus, by its extension: one list for the scanner's walk, the
//! watcher's "does this change need a scan" and the playlist import.

use std::path::Path;

use crate::playlist::FileFormat;

/// A file a library scan reads. Cover images are none: they are looked up on disk when asked for,
/// never indexed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryFile {
    /// Worth opening as audio; its real format comes from its content.
    Audio,
    Lyrics(Sidecar),
    /// A CUE sheet: the songs that one audio file beside it holds ([`crate::cue`]).
    Cue,
    /// Imported after the scan.
    Playlist(FileFormat),
}

/// A lyrics file beside the music. What isn't LRC or plain text is turned into LRC as it is read
/// ([`as_lrc`](crate::lyrics_file::as_lrc)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sidecar {
    /// `.lrc`, and `.elrc` (LRC with a time for each word).
    Lrc,
    /// YouTube Music downloaders write the lyrics as `song.txt`, but a `.txt` is also any note or
    /// readme: one that names no song is dropped quietly, where an orphan `.lrc` is worth a warning.
    PlainText,
    /// `SubRip` subtitles.
    Srt,
    /// Timed text in XML, as Apple Music has it.
    Ttml,
}

impl LibraryFile {
    /// What the name of `path` says, in any letter case; `None`: nothing a scan reads.
    pub fn of_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "flac" | "mp3" | "ogg" | "oga" | "opus" | "m4a" | "mp4" | "aac" | "wav" | "aif" | "aiff" | "wv" | "ape"
            | "mpc" | "spx" => Some(Self::Audio),
            "lrc" | "elrc" => Some(Self::Lyrics(Sidecar::Lrc)),
            "txt" => Some(Self::Lyrics(Sidecar::PlainText)),
            "srt" => Some(Self::Lyrics(Sidecar::Srt)),
            "ttml" => Some(Self::Lyrics(Sidecar::Ttml)),
            "cue" => Some(Self::Cue),
            _ => FileFormat::of_path(path).map(Self::Playlist),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_says_what_a_scan_reads() {
        let of = |name: &str| LibraryFile::of_path(Path::new(name));
        assert_eq!(of("A/01 Song.FLAC"), Some(LibraryFile::Audio));
        assert_eq!(of("A/01 Song.lrc"), Some(LibraryFile::Lyrics(Sidecar::Lrc)));
        assert_eq!(of("A/01 Song.txt"), Some(LibraryFile::Lyrics(Sidecar::PlainText)));
        assert_eq!(of("A/01 Song.elrc"), Some(LibraryFile::Lyrics(Sidecar::Lrc)));
        assert_eq!(of("A/01 Song.SRT"), Some(LibraryFile::Lyrics(Sidecar::Srt)));
        assert_eq!(of("A/01 Song.ttml"), Some(LibraryFile::Lyrics(Sidecar::Ttml)));
        assert_eq!(of("A/Album.CUE"), Some(LibraryFile::Cue));
        assert_eq!(of("Evening.m3u"), Some(LibraryFile::Playlist(FileFormat::M3u8)));
        for none in ["cover.jpg", "notes.pdf", "Vol. 2", "R.E.M.", "flac", "x.part"] {
            assert_eq!(of(none), None, "{none}");
        }
    }
}
