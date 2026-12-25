//! The audio CD in this computer's own drive [G-485]. The page shows it and asks the server which album it is; its
//! songs then play straight from the drive, through the core's player.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::collections::HashMap;
use std::sync::Arc;

use chorus_client_core::audio::disc::{DiscSong, Sectors};
use chorus_client_core::disc_copy::{self, Copied, Progress, songs_of};
use chorus_wire::discs::{DiscContents, DiscSongDto};
use tauri::State;
use tauri::ipc::Channel;
use tokio::sync::{Mutex, Notify, watch};

use crate::Shared;

/// The disc in the drive.
#[derive(Debug, Clone)]
pub struct Disc {
    contents: DiscContents,
    sectors: Arc<dyn Sectors>,
    /// The drive's model, as the server knows its own.
    model: String,
}

/// What is in the drive, as the watcher found it.
#[derive(Debug)]
pub struct InTheDrive {
    disc: watch::Sender<Option<Disc>>,
    /// How far its copy is, while it is copied.
    copying: watch::Sender<Option<Progress>>,
    /// Held by the one copy there can be.
    copy: Mutex<()>,
    stop: Notify,
}

impl Default for InTheDrive {
    fn default() -> Self {
        let (disc, copying) = (watch::Sender::new(None), watch::Sender::new(None));
        Self { disc, copying, copy: Mutex::default(), stop: Notify::new() }
    }
}

impl InTheDrive {
    fn holds(&self, contents: &DiscContents) -> Result<Disc, String> {
        let there = self.disc.borrow();
        let there = there.as_ref().filter(|d| d.contents == *contents);
        there.cloned().ok_or_else(|| "That CD isn't in the drive any more.".to_owned())
    }
}

/// Hand the page what `changes` says now and whenever it changes.
fn show<T: Clone + Send + Sync + 'static, S: serde::Serialize + Send + 'static>(
    mut changes: watch::Receiver<T>,
    channel: Channel<S>,
    say: impl Fn(&T) -> S + Send + 'static,
) {
    tauri::async_runtime::spawn(async move {
        loop {
            let now = say(&changes.borrow_and_update());
            if channel.send(now).is_err() || changes.changed().await.is_err() {
                return;
            }
        }
    });
}

/// The disc in the drive now and whenever it changes; `null` for none.
#[tauri::command]
pub fn disc_views(channel: Channel<Option<DiscContents>>, drive: State<'_, Arc<InTheDrive>>) {
    show(drive.disc.subscribe(), channel, |disc| disc.as_ref().map(|d| d.contents.clone()));
}

/// How far the copy of the disc is, now and whenever it changes; `null` while none is made.
#[tauri::command]
pub fn disc_copy_views(channel: Channel<Option<Progress>>, drive: State<'_, Arc<InTheDrive>>) {
    show(drive.copying.subscribe(), channel, |progress| *progress);
}

/// Copy `disc` into the library. It answers at the end; `null`: it was stopped.
#[tauri::command]
pub async fn disc_copy(
    disc: DiscContents,
    drive: State<'_, Arc<InTheDrive>>,
    shared: State<'_, Arc<Shared>>,
) -> Result<Option<Copied>, String> {
    let core = shared.core().await.ok_or("not signed in")?;
    let there = drive.holds(&disc)?;
    let _one = drive.copy.try_lock().map_err(|_| "A CD is being copied already.")?;
    let songs = songs_of(&there.contents, &there.sectors);
    let tell = |progress| {
        drive.copying.send_replace(Some(progress));
    };
    let copied = tokio::select! {
        copied = disc_copy::copy(core.session.client.api(), &disc, &songs, &there.model, tell) => copied.map(Some),
        () = drive.stop.notified() => Ok(None),
    };
    drive.copying.send_replace(None);
    copied.map_err(|e| e.to_string())
}

#[tauri::command]
pub fn disc_copy_stop(drive: State<'_, Arc<InTheDrive>>) {
    // Only a copy that waits for it hears it: the next one isn't stopped before it began.
    drive.stop.notify_waiters();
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
    let there = drive.holds(&disc)?;
    let on_disc: HashMap<u32, DiscSong> = songs_of(&there.contents, &there.sectors).into_iter().collect();
    core.session.in_drive.put(songs.into_iter().filter_map(|s| Some((s.track, on_disc.get(&s.number)?.clone()))));
    Ok(())
}

/// `disc` is in the drive now. Nothing plays from it until the server has named its songs.
#[cfg(target_os = "linux")]
async fn put(drive: &InTheDrive, shared: &Shared, disc: Option<Disc>) {
    tracing::info!(tracks = disc.as_ref().map(|d| d.contents.tracks.len()), "the CD in the drive changed");
    if let Some(core) = shared.core.read().await.as_ref() {
        core.session.in_drive.put([]);
    }
    drive.disc.send_replace(disc);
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
    use std::time::{Duration, Instant};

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
        match open(name) {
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
        let names = std::fs::read_dir(sys).ok()?.flatten().filter_map(|e| e.file_name().into_string().ok());
        let mut drives: Vec<String> = names.filter(|n| n.starts_with("sr")).collect();
        drives.sort();
        drives.into_iter().find_map(|name| {
            let facts = facts(sys, udev, &name)?;
            let songs = facts.lines().find_map(|l| l.strip_prefix("E:ID_CDROM_MEDIA_TRACK_COUNT_AUDIO="))?;
            let number = said(&sys.join(&name).join("diskseq")).unwrap_or_default();
            (songs != "0").then_some((name, number))
        })
    }

    fn open(name: &str) -> Result<Disc, cd_da_reader::CdReaderError> {
        let reader = CdReader::open_path(&format!("/dev/{name}"))?;
        let toc = reader.read_toc()?;
        let tracks = toc.tracks.iter().map(|t| DiscContentsTrack { start: t.start_lba, audio: t.is_audio }).collect();
        let contents = DiscContents { first: toc.first_track.into(), tracks, end: toc.leadout_lba };
        let drive = Drive { reader: Mutex::new(reader), played: Mutex::new(None) };
        let model = model(Path::new("/sys/class/block"), Path::new("/run/udev/data"), name).unwrap_or_default();
        Ok(Disc { contents, sectors: Arc::new(drive), model })
    }

    fn said(path: &Path) -> Option<String> {
        Some(std::fs::read_to_string(path).ok()?.trim().to_owned())
    }

    /// What udev wrote down of a drive and its disc.
    fn facts(sys: &Path, udev: &Path, name: &str) -> Option<String> {
        said(&udev.join(format!("b{}", said(&sys.join(name).join("dev"))?)))
    }

    pub fn model(sys: &Path, udev: &Path, name: &str) -> Option<String> {
        let facts = facts(sys, udev, name)?;
        Some(facts.lines().find_map(|l| l.strip_prefix("E:ID_MODEL="))?.replace('_', " "))
    }

    /// The player reads far ahead and then a little at a time: so long after the last time it is done with the disc.
    const PLAYED: Duration = Duration::from_secs(5);

    /// One command at a time: a drive has one head.
    struct Drive {
        reader: Mutex<CdReader>,
        /// When the player read from it last.
        played: Mutex<Option<Instant>>,
    }

    impl std::fmt::Debug for Drive {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("Drive")
        }
    }

    impl Drive {
        fn get(&self, from: u32, count: u32, retry: RetryConfig) -> io::Result<Vec<u8>> {
            let options = ReadOptions::default().with_retry(retry);
            let reader = self.reader.lock().unwrap_or_else(PoisonError::into_inner);
            let sound = reader.read_sector_range(from, count, &options).map_err(|e| io::Error::other(e.to_string()))?;
            if sound.len() == count as usize * SECTOR {
                Ok(sound)
            } else {
                Err(io::Error::other("the drive gave less than it was asked for"))
            }
        }
    }

    impl Sectors for Drive {
        fn read(&self, from: u32, count: u32) -> io::Result<Vec<u8>> {
            *self.played.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
            // Few tries: the music goes on meanwhile, and a scratch becomes silence.
            self.get(
                from,
                count,
                RetryConfig::default().with_max_attempts(2).with_max_backoff(Duration::from_millis(50)),
            )
        }

        fn read_well(&self, from: u32, count: u32) -> io::Result<Vec<u8>> {
            self.get(from, count, RetryConfig::default())
        }

        fn is_idle(&self) -> bool {
            self.played.lock().unwrap_or_else(PoisonError::into_inner).is_none_or(|at| at.elapsed() > PLAYED)
        }
    }
}

#[cfg(target_os = "linux")]
#[cfg(test)]
mod tests {
    use super::*;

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
        facts("E:ID_MODEL=BD-RE_BU40N\n");
        assert_eq!(linux::model(&sys, &udev, "sr0").as_deref(), Some("BD-RE BU40N"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
