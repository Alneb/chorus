//! The file a song is played from: its own, or, for a song that is part of a longer file [G-060], one cut out of that.
//!
//! The cut is lossless (FLAC), exact to the sample, and kept with the transcodes. Whatever is asked of the song
//! (a range, a transcode, an archive, a waveform) is asked of the cut, so nothing else has to know of parts.

use std::path::PathBuf;

use chorus_store::PlayableFile;

use crate::transcode::{SourceKey, TranscodeError, Transcoder};

/// A file with one song in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongFile {
    pub path: PathBuf,
    /// `None`: the ending says it.
    pub content_type: Option<&'static str>,
    name: String,
    size: u64,
    mtime_ms: i64,
}

impl SongFile {
    /// # Errors
    /// The song is part of a file, and ffmpeg couldn't cut it out.
    pub async fn of(transcoder: &Transcoder, file: &PlayableFile) -> Result<Self, TranscodeError> {
        let path = file.at.abs();
        // The absolute path: the same relative path in two directories is two files.
        let own = Self {
            name: path.to_string_lossy().into_owned(),
            path,
            content_type: None,
            size: file.size,
            mtime_ms: file.mtime_ms,
        };
        let Some(part) = file.part else { return Ok(own) };
        let path = transcoder.cut(&own.path, own.key(), file.codec, part).await?;
        // The name says which version of the file it was cut from, and where: made again, it is the same.
        let name = path.to_string_lossy().into_owned();
        Ok(Self { path, content_type: Some("audio/flac"), name, size: 0, mtime_ms: 0 })
    }

    /// Which file this is, for what is made of it.
    pub fn key(&self) -> SourceKey<'_> {
        SourceKey { path: &self.name, size: self.size, mtime_ms: self.mtime_ms }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    use chorus_domain::path::LibRoot;
    use chorus_store::Store;
    use chorus_store::testutil::store_with_lib;

    use super::*;
    use crate::archive::{Archive, Numbers};
    use crate::discover::Discover;
    use crate::playback::{self, Media, Planned, StreamWish};
    use crate::testutil::wav_of;

    /// Where the sound begins in what [`wav_of`] writes, and how many samples a second has.
    const HEAD: usize = 44;
    const RATE: usize = 8_000;

    const SHEET: &str = "PERFORMER \"Burial\"\nTITLE \"Untrue\"\nFILE \"Untrue.wav\" WAVE\n\
        TRACK 01 AUDIO\nTITLE \"One\"\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nTITLE \"Two\"\nINDEX 01 00:01:20\n\
        TRACK 03 AUDIO\nTITLE \"Three\"\nINDEX 01 00:02:41\n";

    /// Four seconds that are nowhere the same, divided in three, and their samples; `None` without ffmpeg.
    async fn library() -> Option<(Store, tempfile::TempDir, Vec<u8>)> {
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            eprintln!("skipped: no ffmpeg");
            return None;
        }
        let (store, dir) = store_with_lib().await;
        let lib = dir.path().join("lib");
        let song = lib.join("CDs/Untrue.wav");
        wav_of(&song, 4000);
        let mut bytes = std::fs::read(&song).unwrap();
        for (n, sample) in bytes[HEAD..].as_chunks_mut::<2>().0.iter_mut().enumerate() {
            sample.copy_from_slice(&u16::try_from(n * 37 % 65_536).unwrap().to_le_bytes());
        }
        std::fs::write(&song, &bytes).unwrap();
        std::fs::write(lib.join("CDs/Untrue.cue"), SHEET).unwrap();
        crate::scanner::Scanner::new(store.clone(), LibRoot::new(&lib).unwrap()).scan().await.unwrap();
        Some((store, dir, bytes.split_off(HEAD)))
    }

    fn samples(file: &Path) -> Vec<u8> {
        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-v", "error", "-i"]).arg(file).args(["-f", "s16le", "-"]);
        cmd.output().unwrap().stdout
    }

    #[tokio::test]
    async fn the_songs_of_a_file_together_are_the_file() {
        let Some((store, dir, whole)) = library().await else { return };
        let transcoder = Transcoder::new("ffmpeg", dir.path().join("cache"), 1 << 24).unwrap();
        let discover = Discover::new(Vec::new(), None);
        let media = Media { transcoder: &transcoder, discover: &discover };
        let mut tracks = store.tracks_page(10, 0).await.unwrap();
        tracks.sort_by_key(|t| t.number);
        let mut heard = Vec::new();
        for (t, ms) in tracks.iter().zip([1_267, 1_280, 1_453]) {
            assert_eq!(t.duration_ms, Some(ms), "{}", t.title);
            let wish = StreamWish { original_only: true, ..StreamWish::default() };
            let planned = playback::plan(&store, media, t.id, None, wish).await.unwrap();
            let Planned::File { path, content_type } = planned else { panic!("{planned:?}") };
            assert_eq!(content_type, Some("audio/flac"));
            assert_eq!(&std::fs::read(&path).unwrap()[..4], b"fLaC");
            heard.extend(samples(&path));
        }
        assert!(heard == whole, "{} bytes of {}", heard.len(), whole.len());
        let playing =
            playback::playing(&store, &discover, tracks[1].id, None, StreamWish::default()).await.unwrap().unwrap();
        assert_eq!(playing.container, "flac");

        let album = Archive::of((&store, &transcoder), None, "Untrue", &tracks, Numbers::Album).await.unwrap();
        let mut sent = album.send();
        let mut bytes = Vec::new();
        while let Some(piece) = sent.recv().await {
            bytes.extend(piece.unwrap());
        }
        for name in ["Untrue/01 One.flac", "Untrue/03 Three.flac"] {
            assert!(bytes.windows(name.len()).any(|w| w == name.as_bytes()), "{name}");
        }
    }

    #[tokio::test]
    async fn a_transcode_of_a_part_is_of_the_part() {
        let Some((store, dir, _)) = library().await else { return };
        let transcoder = Transcoder::new("ffmpeg", dir.path().join("cache"), 1 << 24).unwrap();
        let discover = Discover::new(Vec::new(), None);
        let media = Media { transcoder: &transcoder, discover: &discover };
        let two = store.tracks_page(10, 0).await.unwrap().into_iter().find(|t| t.title == "Two").unwrap();
        let wish = StreamWish { format: Some("mp3"), max_kbps: Some(64), ..StreamWish::default() };
        let mut bytes = Vec::new();
        match playback::plan(&store, media, two.id, None, wish).await.unwrap() {
            Planned::Live { mut rx, .. } => {
                while let Some(piece) = rx.recv().await {
                    bytes.extend(piece.unwrap());
                }
            }
            Planned::File { path, .. } => bytes = std::fs::read(path).unwrap(),
            other @ Planned::Remote(..) => panic!("{other:?}"),
        }
        let out = dir.path().join("two.mp3");
        std::fs::write(&out, bytes).unwrap();
        let long = samples(&out).len() / 2;
        assert!((RATE..RATE * 3 / 2).contains(&long), "{long} samples");
    }
}
