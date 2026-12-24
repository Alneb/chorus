//! The audio CD in this computer's own drive [G-485]. The page shows it and asks the server which album it is; its
//! songs then play straight from the drive, through the core's player.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::sync::Arc;

use chorus_client_core::audio::disc::{DiscSong, Sectors};
use chorus_wire::discs::{DiscContents, DiscSongDto};
use tauri::State;
use tauri::ipc::Channel;
use tokio::sync::watch;

use crate::Shared;

/// Between the songs of a disc and the files that follow them, in sectors.
const GAP: u32 = 11_400;

/// The disc in the drive.
#[derive(Debug, Clone)]
pub struct Disc {
    contents: DiscContents,
    sectors: Arc<dyn Sectors>,
}

impl Disc {
    /// The song with this number on the disc.
    fn song(&self, number: u32) -> Option<DiscSong> {
        let at = usize::try_from(number.checked_sub(self.contents.first)?).ok()?;
        let track = self.contents.tracks.get(at).filter(|t| t.audio)?;
        let end = match self.contents.tracks.get(at + 1) {
            Some(files) if !files.audio => files.start.checked_sub(GAP)?,
            Some(next) => next.start,
            None => self.contents.end,
        };
        let sectors = end.checked_sub(track.start).filter(|n| *n > 0)?;
        Some(DiscSong { disc: self.sectors.clone(), from: track.start, sectors })
    }
}

/// What is in the drive, as the watcher found it.
#[derive(Debug)]
pub struct InTheDrive(watch::Sender<Option<Disc>>);

impl Default for InTheDrive {
    fn default() -> Self {
        Self(watch::Sender::new(None))
    }
}

/// The disc in the drive now and whenever it changes; `null` for none.
#[tauri::command]
pub fn disc_views(channel: Channel<Option<DiscContents>>, drive: State<'_, Arc<InTheDrive>>) {
    let mut discs = drive.0.subscribe();
    tauri::async_runtime::spawn(async move {
        loop {
            let contents = discs.borrow_and_update().as_ref().map(|d| d.contents.clone());
            if channel.send(contents).is_err() || discs.changed().await.is_err() {
                return;
            }
        }
    });
}

/// The server's tracks for the songs of `disc`: from now on they play from the drive.
#[tauri::command]
pub async fn disc_songs(
    disc: DiscContents,
    songs: Vec<DiscSongDto>,
    drive: State<'_, Arc<InTheDrive>>,
    shared: State<'_, Arc<Shared>>,
) -> Result<(), String> {
    let core = shared.core().await.ok_or("not signed in")?;
    let there = drive.0.borrow();
    let there = there.as_ref().filter(|d| d.contents == disc).ok_or("That CD isn't in the drive any more.")?;
    core.session.in_drive.put(songs.into_iter().filter_map(|s| Some((s.track, there.song(s.number)?))));
    Ok(())
}

/// `disc` is in the drive now. Nothing plays from it until the server has named its songs.
#[cfg(target_os = "linux")]
async fn put(drive: &InTheDrive, shared: &Shared, disc: Option<Disc>) {
    tracing::info!(tracks = disc.as_ref().map(|d| d.contents.tracks.len()), "the CD in the drive changed");
    if let Some(core) = shared.core.read().await.as_ref() {
        core.session.in_drive.put([]);
    }
    drive.0.send_replace(disc);
}

/// Look what is in the drive for as long as the app runs.
#[cfg(target_os = "linux")]
pub async fn watch_drive(drive: Arc<InTheDrive>, shared: Arc<Shared>) {
    let mut last = linux::Seen::default();
    loop {
        let before = last.clone();
        let looked = tauri::async_runtime::spawn_blocking(move || linux::look(&before)).await;
        if let Ok((seen, change)) = looked {
            last = seen;
            match change {
                linux::Change::None => {}
                linux::Change::Out => put(&drive, &shared, None).await,
                linux::Change::In(disc) => put(&drive, &shared, Some(disc)).await,
            }
        }
        tokio::time::sleep(linux::EVERY).await;
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::io;
    use std::path::Path;
    use std::sync::{Arc, Mutex, PoisonError};
    use std::time::Duration;

    use cd_da_reader::{CdReader, ReadOptions, RetryConfig};
    use chorus_client_core::audio::disc::{SECTOR, Sectors};
    use chorus_wire::discs::{DiscContents, DiscContentsTrack};

    use super::Disc;

    pub const EVERY: Duration = Duration::from_secs(2);
    /// A disc whose contents can't be read is asked this often, then left alone until another is put in.
    const TRIES: u8 = 5;

    /// The disc seen last: its drive and the number the kernel gave it, and how often reading its contents failed.
    #[derive(Debug, Clone, Default)]
    pub struct Seen {
        disc: Option<(String, String)>,
        failed: u8,
    }

    /// What became of the drive since the last look.
    #[derive(Debug)]
    pub enum Change {
        None,
        /// No disc that can be played is in it any more.
        Out,
        In(Disc),
    }

    /// What is in the drives, and the new disc if that changed. Asked of what udev wrote down: the drive itself is
    /// only touched when a new audio CD is in it.
    pub fn look(before: &Seen) -> (Seen, Change) {
        let there = audio_cd(Path::new("/sys/class/block"), Path::new("/run/udev/data"));
        let same = there == before.disc;
        if same && (before.failed == 0 || before.failed >= TRIES) {
            return (before.clone(), Change::None);
        }
        let Some((name, _)) = &there else { return (Seen::default(), Change::Out) };
        match open(&format!("/dev/{name}")) {
            Ok(disc) => (Seen { disc: there, failed: 0 }, Change::In(disc)),
            Err(e) => {
                tracing::warn!(drive = %name, error = %e, "the CD's contents can't be read");
                let failed = if same { before.failed + 1 } else { 1 };
                // The disc before it is gone in any case.
                (Seen { disc: there, failed }, if same { Change::None } else { Change::Out })
            }
        }
    }

    /// The first drive with an audio CD, and the disc's number.
    pub fn audio_cd(sys: &Path, udev: &Path) -> Option<(String, String)> {
        let said = |path: &Path| Some(std::fs::read_to_string(path).ok()?.trim().to_owned());
        let names = std::fs::read_dir(sys).ok()?.flatten().filter_map(|e| e.file_name().into_string().ok());
        let mut drives: Vec<String> = names.filter(|n| n.starts_with("sr")).collect();
        drives.sort();
        drives.into_iter().find_map(|name| {
            let facts = said(&udev.join(format!("b{}", said(&sys.join(&name).join("dev"))?)))?;
            let songs = facts.lines().find_map(|l| l.strip_prefix("E:ID_CDROM_MEDIA_TRACK_COUNT_AUDIO="))?;
            let number = said(&sys.join(&name).join("diskseq")).unwrap_or_default();
            (songs != "0").then_some((name, number))
        })
    }

    fn open(device: &str) -> Result<Disc, cd_da_reader::CdReaderError> {
        let reader = CdReader::open_path(device)?;
        let toc = reader.read_toc()?;
        let tracks = toc.tracks.iter().map(|t| DiscContentsTrack { start: t.start_lba, audio: t.is_audio }).collect();
        let contents = DiscContents { first: toc.first_track.into(), tracks, end: toc.leadout_lba };
        Ok(Disc { contents, sectors: Arc::new(Drive(Mutex::new(reader))) })
    }

    /// One command at a time: a drive has one head.
    struct Drive(Mutex<CdReader>);

    impl std::fmt::Debug for Drive {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("Drive")
        }
    }

    impl Sectors for Drive {
        fn read(&self, from: u32, count: u32) -> io::Result<Vec<u8>> {
            // Few tries: the music goes on meanwhile, and a scratch becomes silence.
            let retry = RetryConfig::default().with_max_attempts(2).with_max_backoff(Duration::from_millis(50));
            let options = ReadOptions::default().with_retry(retry);
            let reader = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let sound = reader.read_sector_range(from, count, &options).map_err(|e| io::Error::other(e.to_string()))?;
            if sound.len() == count as usize * SECTOR {
                Ok(sound)
            } else {
                Err(io::Error::other("the drive gave less than it was asked for"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use chorus_wire::discs::DiscContentsTrack;

    use super::*;

    #[derive(Debug)]
    struct Nothing;
    impl Sectors for Nothing {
        fn read(&self, _from: u32, _count: u32) -> io::Result<Vec<u8>> {
            Err(io::Error::other("nothing"))
        }
    }

    #[test]
    fn a_song_ends_where_the_next_begins_and_files_are_no_songs() {
        let track = |start, audio| DiscContentsTrack { start, audio };
        let tracks = vec![track(0, true), track(20_000, true), track(60_000, false)];
        let disc = Disc { contents: DiscContents { first: 1, tracks, end: 90_000 }, sectors: Arc::new(Nothing) };
        let place = |n| disc.song(n).map(|s| (s.from, s.sectors));
        assert_eq!(place(1), Some((0, 20_000)));
        assert_eq!(place(2), Some((20_000, 60_000 - GAP - 20_000)));
        assert_eq!((place(0), place(3), place(4)), (None, None, None));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_disc_is_seen_without_touching_the_drive() {
        let dir = std::env::temp_dir().join(format!("chorus-disc-{}", std::process::id()));
        let (sys, udev) = (dir.join("sys"), dir.join("udev"));
        std::fs::create_dir_all(sys.join("sr0")).unwrap();
        std::fs::create_dir_all(&udev).unwrap();
        std::fs::write(sys.join("sr0/dev"), "11:0\n").unwrap();
        std::fs::write(sys.join("sr0/diskseq"), "7\n").unwrap();
        let facts = |f: &str| std::fs::write(udev.join("b11:0"), f).unwrap();
        facts("E:ID_CDROM=1\n");
        assert_eq!(linux::audio_cd(&sys, &udev), None, "an empty drive");
        facts("E:ID_CDROM_MEDIA=1\nE:ID_CDROM_MEDIA_TRACK_COUNT_DATA=1\n");
        assert_eq!(linux::audio_cd(&sys, &udev), None, "a film");
        facts("E:ID_CDROM_MEDIA=1\nE:ID_CDROM_MEDIA_TRACK_COUNT_AUDIO=12\n");
        assert_eq!(linux::audio_cd(&sys, &udev), Some(("sr0".into(), "7".into())));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
