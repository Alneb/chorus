//! An album or a playlist as one ZIP archive, made while it is sent: nothing is written to disk, and no more than
//! a few pieces are in memory.
//!
//! The originals as they are (a song that is part of a longer file is cut out when its turn comes), stored without
//! compression (music doesn't get smaller). Songs that only stream have no file to give and are left out. A file that
//! can't be read breaks the transfer off, so that nobody takes half an album for a whole one.

use std::collections::HashSet;
use std::io::{self, Write};
use std::path::PathBuf;

use chorus_domain::copy_rule::Network;
use chorus_domain::id::UserId;
use chorus_domain::name::SafeName;
use chorus_store::{PlaySource, PlayableFile, Store, StoreError, TrackRow};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tracing::{info, warn};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::song_file::SongFile;
use crate::transcode::Transcoder;

/// The size of a piece, and how many wait for a slow client.
const PIECE: usize = 256 * 1024;
const WAITING: usize = 4;
/// A song's name without its ending, in UTF-16 units.
const LONGEST: usize = 100;
/// The same in bytes, as Linux counts a name (255 with its ending): 100 kanji are 300.
const LONGEST_UTF8: usize = 225;

/// How the songs are numbered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Numbers {
    /// As on the album: disc and track.
    Album,
    /// By their place in the list.
    List,
}

/// Where a song's bytes are.
#[derive(Debug, Clone)]
enum Bytes {
    File(PathBuf),
    /// In a longer file, to be cut out with this.
    Part(Box<(Transcoder, PlayableFile)>),
}

impl Bytes {
    /// On a thread that may block.
    fn file(&self) -> io::Result<std::fs::File> {
        match self {
            Self::File(path) => std::fs::File::open(path),
            Self::Part(part) => {
                let song = Handle::current().block_on(SongFile::of(&part.0, &part.1)).map_err(io::Error::other)?;
                std::fs::File::open(song.path)
            }
        }
    }
}

/// What goes into an archive.
#[derive(Debug, Clone)]
pub struct Archive {
    /// Its one folder's name, and its own without the `.zip`.
    pub name: String,
    songs: Vec<(Bytes, String)>,
}

impl Archive {
    /// The songs of `rows` that have a file here, by the copy `user` would hear.
    pub async fn of(
        (store, transcoder): (&Store, &Transcoder),
        user: Option<UserId>,
        title: &str,
        rows: &[TrackRow],
        numbers: Numbers,
    ) -> Result<Self, StoreError> {
        let name = SafeName::component(title).truncate_utf8(LONGEST_UTF8).as_str().to_owned();
        let discs = rows.iter().filter_map(|r| r.disc).max().unwrap_or(1);
        let width = rows.len().to_string().len().max(2);
        let (mut songs, mut taken) = (Vec::with_capacity(rows.len()), HashSet::new());
        for (i, row) in rows.iter().enumerate() {
            let Some(PlaySource::File(file)) = store.best_source(row.id, user, Network::Any).await? else { continue };
            let path = file.at.abs();
            let number = match (numbers, row.number) {
                (Numbers::List, _) => format!("{:0width$} {} - ", i + 1, row.artist),
                (Numbers::Album, Some(n)) if discs > 1 => format!("{}-{n:02} ", row.disc.unwrap_or(1)),
                (Numbers::Album, Some(n)) => format!("{n:02} "),
                (Numbers::Album, None) => String::new(),
            };
            let (bytes, ending) = if file.part.is_some() {
                (Bytes::Part(Box::new((transcoder.clone(), file))), ".flac".to_owned())
            } else {
                let ending = path.extension().map_or(String::new(), |e| format!(".{}", e.to_string_lossy()));
                (Bytes::File(path), ending)
            };
            songs.push((bytes, free(&mut taken, &format!("{number}{}", row.title), &ending)));
        }
        Ok(Self { name, songs })
    }

    /// `None` when no song of it has a file.
    pub(crate) fn with_songs(self) -> Option<Self> {
        (!self.songs.is_empty()).then_some(self)
    }

    /// Its bytes, made as they are taken. Nobody taking them any more ends it.
    pub fn send(self) -> mpsc::Receiver<io::Result<Vec<u8>>> {
        info!(name = self.name, songs = self.songs.len(), "archive: sending");
        sent(self.name.clone(), move |to| self.write(to))
    }

    fn write(&self, to: Pieces) -> io::Result<()> {
        let mut zip = ZipWriter::new_stream(to);
        for (bytes, name) in &self.songs {
            let mut file = bytes.file()?;
            let large = file.metadata()?.len() >= u64::from(u32::MAX);
            let how = SimpleFileOptions::default().compression_method(CompressionMethod::Stored).large_file(large);
            zip.start_file(format!("{}/{name}", self.name), how)?;
            io::copy(&mut file, &mut zip)?;
        }
        zip.finish()?.into_inner().flush()
    }
}

/// What `write` writes on a thread that may block, as it is taken.
pub(crate) fn sent(
    name: String,
    write: impl FnOnce(Pieces) -> io::Result<()> + Send + 'static,
) -> mpsc::Receiver<io::Result<Vec<u8>>> {
    let (tx, rx) = mpsc::channel(WAITING);
    tokio::task::spawn_blocking(move || {
        if let Err(e) = write(Pieces { tx: tx.clone(), piece: Vec::with_capacity(PIECE) })
            && !tx.is_closed()
        {
            warn!(name, error = %e, "archive: broke off");
            let _ = tx.blocking_send(Err(e));
        }
    });
    rx
}

/// `name` and `ending` as a file name nobody `taken` has. Case doesn't tell two names apart everywhere.
pub(crate) fn free(taken: &mut HashSet<String>, name: &str, ending: &str) -> String {
    let mut tries = 1;
    loop {
        let tail = if tries == 1 { ending.to_owned() } else { format!(" ({tries}){ending}") };
        // Shortened before the end is put on: that is what tells two long names apart.
        let start = SafeName::component(name).visible().truncate_utf16(LONGEST).truncate_utf8(LONGEST_UTF8);
        let safe = SafeName::component(&format!("{}{tail}", start.as_str())).as_str().to_owned();
        if taken.insert(safe.to_lowercase()) {
            return safe;
        }
        tries += 1;
    }
}

/// Collects what is written into pieces and hands them on, waiting while enough of them wait.
pub(crate) struct Pieces {
    tx: mpsc::Sender<io::Result<Vec<u8>>>,
    piece: Vec<u8>,
}

impl Write for Pieces {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.piece.extend_from_slice(bytes);
        if self.piece.len() >= PIECE {
            self.flush()?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.piece.is_empty() {
            return Ok(());
        }
        let full = std::mem::replace(&mut self.piece, Vec::with_capacity(PIECE));
        self.tx.blocking_send(Ok(full)).map_err(|_| io::ErrorKind::BrokenPipe.into())
    }
}

/// An archive over HTTP.
#[cfg(feature = "http")]
pub(crate) mod http {
    use std::io;

    use axum::body::Body;
    use axum::http::header;
    use axum::response::{IntoResponse, Response};
    use tokio::sync::mpsc;
    use tokio_stream::wrappers::ReceiverStream;

    use super::Archive;

    impl Archive {
        /// The archive as an answer a browser saves under its name.
        pub fn answer(self) -> Response {
            saved(&self.name.clone(), self.send())
        }
    }

    /// `pieces` as an answer a browser saves as `name.zip`.
    pub(crate) fn saved(name: &str, pieces: mpsc::Receiver<io::Result<Vec<u8>>>) -> Response {
        let name = format!("{name}.zip");
        let plain: String =
            name.chars().map(|c| if c.is_ascii_graphic() && c != '"' || c == ' ' { c } else { '_' }).collect();
        let kept = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_');
        let exact: String =
            name.bytes().map(|b| if kept(b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect();
        // RFC 6266: the second one for every name that isn't plain ASCII.
        let saved_as = format!("attachment; filename=\"{plain}\"; filename*=UTF-8''{exact}");
        let headers = [(header::CONTENT_TYPE, "application/zip".to_owned()), (header::CONTENT_DISPOSITION, saved_as)];
        (headers, Body::from_stream(ReceiverStream::new(pieces))).into_response()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[tokio::test]
        async fn it_is_saved_under_the_name_of_the_album() {
            let named = |name: &str| Archive { name: name.into(), songs: Vec::new() }.answer();
            let answer = named("Björk - \"Début\"");
            assert_eq!(answer.headers()[header::CONTENT_TYPE], "application/zip");
            assert_eq!(
                answer.headers()[header::CONTENT_DISPOSITION],
                "attachment; filename=\"Bj_rk - _D_but_.zip\"; filename*=UTF-8''Bj%C3%B6rk%20-%20%22D%C3%A9but%22.zip"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    async fn taken(mut rx: mpsc::Receiver<io::Result<Vec<u8>>>) -> io::Result<Vec<u8>> {
        let mut all = Vec::new();
        while let Some(piece) = rx.recv().await {
            all.extend(piece?);
        }
        Ok(all)
    }

    #[tokio::test]
    async fn an_archive_reads_back_as_the_files_it_was_made_of() {
        let dir = tempfile::tempdir().unwrap();
        // More than one piece, and not a multiple of it.
        let long: Vec<u8> = (0..PIECE * 2 + 77).map(|i| u8::try_from(i % 251).unwrap()).collect();
        std::fs::write(dir.path().join("a.flac"), &long).unwrap();
        std::fs::write(dir.path().join("b.opus"), b"short").unwrap();
        let song = |file: &str, name: &str| (Bytes::File(dir.path().join(file)), name.to_owned());
        let songs = vec![song("a.flac", "01 Long.flac"), song("b.opus", "02 Short.opus")];
        let archive = Archive { name: "An album".into(), songs };
        let bytes = taken(archive.send()).await.unwrap();
        let mut zip = zip::ZipArchive::new(io::Cursor::new(bytes)).unwrap();
        let mut read = |name: &str| {
            let mut got = Vec::new();
            zip.by_name(name).unwrap().read_to_end(&mut got).unwrap();
            got
        };
        assert!(read("An album/01 Long.flac") == long);
        assert_eq!(read("An album/02 Short.opus"), b"short");
        assert_eq!(zip.len(), 2);
    }

    #[tokio::test]
    async fn a_file_that_is_gone_breaks_it_off() {
        let gone = Archive { name: "x".into(), songs: vec![(Bytes::File("/nowhere/a.flac".into()), "a.flac".into())] };
        assert!(taken(gone.send()).await.is_err());
    }

    #[test]
    fn two_songs_of_one_name_are_two_files() {
        let mut names = HashSet::new();
        for nth in ["", " (2)"] {
            let kanji = free(&mut names, &"夜".repeat(100), ".flac");
            assert!(kanji.len() <= 255 && kanji.ends_with(&format!("…{nth}.flac")), "{kanji}");
        }
        assert_eq!(free(&mut names, "01 Intro", ".flac"), "01 Intro.flac");
        assert_eq!(free(&mut names, "01 INTRO", ".flac"), "01 INTRO (2).flac");
        assert!(!free(&mut names, "AC/DC", ".mp3").contains('/'));
        let long = "a very long title ".repeat(30);
        let (one, two) = (free(&mut names, &long, ".flac"), free(&mut names, &long, ".flac"));
        assert!(one.len() + 4 == two.len() && two.ends_with(" (2).flac"), "{one} {two}");
    }
}
