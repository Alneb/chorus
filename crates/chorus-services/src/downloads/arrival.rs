//! A downloaded file joins the library: at once by itself, else with the next scan. The song somebody waits for
//! is there when its file is; what a new file means for the albums around it, a scan finds out once nothing is left
//! to fetch.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::Instant;

use chorus_domain::entity::Recording;
use chorus_domain::id::Id;
use chorus_domain::identity::Evidence;
use chorus_domain::path::LibRoot;
use chorus_store::{Actor, Decision, Filed, FiledAt, LibraryDirRow, MergeKind};
use tokio::sync::Notify;
use tracing::{info, warn};

use super::{Fetcher, Trouble, later};
use crate::scanner::Scanner;

/// A file a scan was to add is looked for again after this long, this often: the scan was stopped, say.
const LOOK_AGAIN: std::time::Duration = std::time::Duration::from_secs(60 * 60);
const LOOKS: u8 = 3;

/// The scans asked for since a file was last written: when the last was, and how many.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Looked {
    last: Option<Instant>,
    times: u8,
}

impl Looked {
    /// A scan was started for them at `now`.
    pub(crate) const fn once_more(self, now: Instant) -> Self {
        Self { last: Some(now), times: self.times.saturating_add(1) }
    }

    /// Whether files that wait for a scan need another.
    pub(crate) fn is_due(&self, now: Instant) -> bool {
        self.last.is_none_or(|l| self.times < LOOKS && now.saturating_duration_since(l) >= LOOK_AGAIN)
    }
}

/// Whether a filed song's file is gone while its library directory is there (not unmounted).
fn is_gone(dirs: &[LibraryDirRow], filed: &Filed) -> bool {
    let file = Path::new(&filed.path);
    matches!(file.try_exists(), Ok(false))
        && dirs.iter().any(|d| file.starts_with(&d.path) && Path::new(&d.path).is_dir())
}

/// The songs that became another one, by what they are now.
#[derive(Debug, Default)]
struct Joined(HashMap<Id<Recording>, Id<Recording>>);

impl Joined {
    fn now(&self, mut song: Id<Recording>) -> Id<Recording> {
        while let Some(into) = self.0.get(&song) {
            song = *into;
        }
        song
    }
}

impl Fetcher {
    /// The file of `song` is in its folder: it is the library's now. When that doesn't work, a scan takes it in.
    pub(super) async fn arrived(&self, song: Id<Recording>, at: &FiledAt) {
        *self.looked() = Looked::default();
        match self.index(song, at).await {
            Ok(true) => self.untidy.store(true, Ordering::Release),
            Ok(false) => {
                info!(stage = "download", file = %at.path, "nothing was scanned yet: the first scan takes it in");
            }
            Err(e) => warn!(stage = "download", file = %at.path, "it waits for the next scan: {e}"),
        }
    }

    /// Index the file by itself. `false`: its folder was never scanned.
    async fn index(&self, song: Id<Recording>, at: &FiledAt) -> Result<bool, Trouble> {
        let dirs = self.store.library_dirs().await.map_err(later)?;
        let dir = dirs.iter().find(|d| d.id == at.dir).ok_or(Trouble::Final("its music folder is gone"))?;
        let scanner = Scanner::new(self.store.clone(), LibRoot::new(&dir.path).map_err(later)?);
        if !scanner.take_in(dir.id, &at.file).await.map_err(later)? {
            return Ok(false);
        }
        let filed = self.store.filed_downloads().await.map_err(later)?.into_iter().find(|f| f.song == song);
        if let Some(found) = filed.and_then(|f| f.found) {
            self.come_in(song, Some(found), &mut Joined::default()).await.map_err(later)?;
        }
        Ok(true)
    }

    /// Notifies `wake` when a song was asked for, however (a heart asks too), and when a scan ended, which may have
    /// taken files in. Ends with the server.
    pub fn wakes(&self, wake: Arc<Notify>) -> impl Future<Output = ()> + Send + use<> {
        let (mut list, mut scan) = (self.store.subscribe_downloads(), self.scans.subscribe());
        async move {
            loop {
                let moved = tokio::select! {
                    moved = list.changed() => moved.is_ok().then_some(true),
                    moved = scan.changed() => moved.is_ok().then(|| scan.borrow_and_update().is_none()),
                };
                match moved {
                    Some(true) => wake.notify_one(),
                    Some(false) => {}
                    None => return,
                }
            }
        }
    }

    /// Have the filed songs of every library scanned.
    pub(super) async fn take_in(&self) -> crate::error::Result<()> {
        if self.store.has_libraries() {
            for library in self.store.libraries().await? {
                chorus_store::within(self.store.work_of(library.id), self.take_in_here()).await?;
            }
        } else {
            self.take_in_here().await?;
        }
        // One that runs may have passed the new files: it is asked for again when that is over.
        if self.untidy.load(Ordering::Acquire) && self.scans.start().is_ok() {
            self.untidy.store(false, Ordering::Release);
        }
        Ok(())
    }

    /// Have the filed songs scanned. A file the scan took for another song is joined with the one it
    /// was made from: it is the same audio, whatever the names look like.
    async fn take_in_here(&self) -> crate::error::Result<()> {
        let filed = self.store.filed_downloads().await?;
        if filed.is_empty() {
            return Ok(());
        }
        let dirs = self.store.library_dirs().await?;
        let (found, waiting): (Vec<_>, Vec<_>) = filed.into_iter().partition(|f| f.found.is_some());
        let (gone, waiting): (Vec<_>, Vec<_>) = waiting.into_iter().partition(|f| is_gone(&dirs, f));
        let due = !waiting.is_empty() && self.looked().is_due(Instant::now());
        if due && self.scans.start().is_ok() {
            let mut looked = self.looked();
            *looked = looked.once_more(Instant::now());
            self.untidy.store(false, Ordering::Release);
        }
        for f in gone {
            warn!(stage = "download", file = %f.path, "a downloaded file is gone before a scan saw it");
            let mut tx = self.store.write().await?;
            tx.download_failed(f.song, "its file was moved or deleted before a scan saw it", None).await?;
            tx.commit().await?;
        }
        // A song joined with another here is that other one for the rest of the list.
        let mut joined = Joined::default();
        for f in found {
            // One that can't be joined must not keep the others out.
            if let Err(e) = self.come_in(f.song, f.found, &mut joined).await {
                warn!(stage = "download", file = %f.path, "can't join its song yet: {e}");
            }
        }
        Ok(())
    }

    /// The library has the file of `song`; `file`: the song the index made of it. Two become the older one, which is
    /// where people have it: in a queue, a playlist, on the page they look at.
    async fn come_in(
        &self,
        song: Id<Recording>,
        file: Option<Id<Recording>>,
        joined: &mut Joined,
    ) -> crate::error::Result<()> {
        let song = joined.now(song);
        let other = file.map(|f| joined.now(f)).filter(|f| *f != song);
        let mut tx = self.store.write().await?;
        tx.download_done(song).await?;
        let pair = other.map(|file| if file.raw() < song.raw() { (song, file) } else { (file, song) });
        if let Some((from, into)) = pair {
            let why = Decision {
                actor: Actor::Auto,
                evidence: vec![Evidence::Download],
                confidence: Some(1.0),
                scorer: None,
                features: None,
            };
            tx.merge(MergeKind::Recording, from.raw(), into.raw(), &why).await?;
        }
        tx.commit().await?;
        joined.0.extend(pair);
        Ok(())
    }

    fn looked(&self) -> MutexGuard<'_, Looked> {
        self.looked.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::asset::Service;
    use chorus_domain::audio::Codec;
    use chorus_domain::path::LibPath;
    use chorus_store::testutil::{DIR, add_file, artist, file, store, store_with_lib};
    use chorus_store::{DownloadState, Store};

    use super::*;
    use crate::art::ArtCache;
    use crate::discover::Discover;
    use crate::scans::Scans;
    use crate::testutil::wav;
    use crate::transcode::Transcoder;

    fn fetcher(store: &Store, dir: &Path) -> Fetcher {
        let transcoder = Transcoder::new("ffmpeg", dir.join("transcodes"), 0).unwrap();
        let art = ArtCache::new(dir.join("art"), 1 << 20).unwrap();
        Fetcher::new(store.clone(), Discover::new(Vec::new(), None), transcoder, art, Scans::new(store.clone()))
    }

    fn streamed(id: &str, title: &str) -> chorus_store::NewStream {
        chorus_store::NewStream {
            stream: format!("ytmusic:{id}").parse().unwrap(),
            title: title.into(),
            artists: vec![artist("Nobody")],
            album: None,
            year: None,
            duration: None,
            place: chorus_store::TrackPlace::default(),
            explicit: false,
        }
    }

    /// A scan that was stopped, or couldn't read the file yet, is asked for again, but not for ever.
    #[test]
    fn a_file_no_scan_took_in_is_looked_for_again() {
        let now = Instant::now();
        assert!(Looked::default().is_due(now), "a new file, or a new server");
        let after = |times| Looked { last: Some(now), times };
        assert!(!after(1).is_due(now) && after(1).is_due(now + LOOK_AGAIN));
        assert!(!after(LOOKS).is_due(now + LOOK_AGAIN));
    }

    /// The owner, 2026-12-26: a song stayed "on its way" for a minute after its file was there. A scan that began
    /// before the file came must not call it missing either.
    #[tokio::test]
    async fn a_file_is_the_librarys_as_soon_as_it_is_there() {
        let (store, dir) = store_with_lib().await;
        let lib = dir.path().join("lib");
        wav(&lib.join("YTMusic/Nobody/Here/01 Here.wav"));
        let root = LibRoot::new(&lib).unwrap();
        Scanner::new(store.clone(), root).scan().await.unwrap();
        let music = store.library_dirs().await.unwrap().remove(0);
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("me").unwrap(), false).await.unwrap();
        let song = tx.materialise_stream(&streamed("4IJI6soiQhI", "Por Ti")).await.unwrap().recording;
        assert_eq!(tx.ask_downloads(user, &[song], None).await.unwrap(), 1);
        tx.commit().await.unwrap();

        // It looks at the folders now, and ends after the file came.
        let running = store.begin_scan(music.id).await.unwrap();
        let name = "YTMusic/Nobody/New/01 Por Ti.wav";
        wav(&lib.join(name));
        let at = FiledAt {
            dir: music.id,
            file: LibPath::existing(name).unwrap(),
            path: lib.join(name).to_string_lossy().into_owned(),
            service: Some(Service::YouTubeMusic),
        };
        let mut tx = store.write().await.unwrap();
        assert!(tx.download_filed(song, &at).await.unwrap());
        tx.commit().await.unwrap();
        let fetcher = fetcher(&store, dir.path());
        fetcher.arrived(song, &at).await;

        let row = store.downloads(10).await.unwrap().remove(0);
        assert_eq!((row.recording, row.state), (song, DownloadState::Done), "the song people have stays the one");
        let mut tx = store.write().await.unwrap();
        tx.touch_files(running, &["YTMusic/Nobody/Here/01 Here.wav".into()]).await.unwrap();
        assert_eq!(tx.mark_missing(running).await.unwrap(), 0, "the scan that ran meanwhile didn't see it");
        tx.commit().await.unwrap();
        let track = store.playable_tracks(&[song]).await.unwrap().remove(&song).unwrap();
        assert!(matches!(track.source, chorus_store::RowSource::File { .. }), "{track:?}");

        assert!(fetcher.scans.progress().is_none());
        fetcher.take_in().await.unwrap();
        assert!(fetcher.scans.progress().is_some(), "then one scan puts its album together");
        fetcher.scans.subscribe().wait_for(Option::is_none).await.unwrap();
        fetcher.take_in().await.unwrap();
        assert!(fetcher.scans.progress().is_none(), "and no second one");
    }

    /// YouTube refused the server, and an album's songs waited for it although another service had them (2026-12-26).
    #[tokio::test]
    async fn a_song_its_service_refuses_is_had_from_another() {
        use chorus_domain::stream::{RemoteRef, StreamRef, TrackKind};
        use chorus_providers::stream::canned::Canned;

        let (store, dir) = store().await;
        let theirs = Canned::ytmusic(&[("4IJI6soiQhI", "Por Ti", "Nobody", 200)]);
        let shop: StreamRef = "bandcamp:https://nobody.bandcamp.com/track/por-ti".parse().unwrap();
        let mut sold = Canned { id: shop.provider(), ..theirs.clone() };
        sold.rows[0].target = RemoteRef::Track { stream: shop.clone(), kind: TrackKind::Song };
        let mut tx = store.write().await.unwrap();
        let mut stream = streamed("4IJI6soiQhI", "Por Ti");
        stream.duration = Some(chorus_domain::time::DurationMs(200_000));
        let refused = stream.stream.clone();
        let song = tx.materialise_stream(&stream).await.unwrap().recording;
        tx.commit().await.unwrap();
        assert_eq!(store.streams_of_song(song).await.unwrap(), std::slice::from_ref(&refused));
        let track = store.playable_tracks(&[song]).await.unwrap().remove(&song).unwrap();

        let mut f = fetcher(&store, dir.path());
        f.discover = Discover::new(vec![Arc::new(sold)], None);
        assert_eq!(f.found_elsewhere(&track, std::slice::from_ref(&refused)).await, Some(shop.clone()));
        assert_eq!(f.found_elsewhere(&track, &[refused.clone(), shop]).await, None, "that one was tried");
        f.discover = Discover::new(vec![Arc::new(theirs)], None);
        assert_eq!(f.found_elsewhere(&track, &[refused]).await, None, "its own service again is no other");
    }

    /// A heart asks for a song too ("own what I love"), and nobody told the fetcher: it waited for its next round.
    #[tokio::test]
    async fn whoever_asks_wakes_the_fetcher() {
        let (store, dir) = store().await;
        let fetcher = fetcher(&store, dir.path());
        let wake = Arc::new(Notify::new());
        tokio::spawn(fetcher.wakes(wake.clone()));
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("me").unwrap(), false).await.unwrap();
        let song = tx.materialise_stream(&streamed("4IJI6soiQhI", "Por Ti")).await.unwrap().recording;
        tx.ask_downloads(user, &[song], None).await.unwrap();
        tx.commit().await.unwrap();
        let soon = std::time::Duration::from_secs(5);
        assert!(tokio::time::timeout(soon, wake.notified()).await.is_ok());
        fetcher.scans.start().unwrap();
        assert!(tokio::time::timeout(soon, wake.notified()).await.is_ok(), "and a scan that ended");
    }

    /// A scan took a downloaded file for a song whose own downloaded file it took for a third one:
    /// the first join takes away what the second one was to join with, and every later pass did the same.
    #[tokio::test]
    async fn filed_songs_found_as_one_another_all_come_in() {
        let (store, dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("me").unwrap(), false).await.unwrap();
        let mut songs = Vec::new();
        for (id, title) in [("4IJI6soiQhI", "Middle"), ("tIOBLlehkpA", "First")] {
            songs.push(tx.materialise_stream(&streamed(id, title)).await.unwrap().recording);
        }
        assert_eq!(tx.ask_downloads(user, &songs, None).await.unwrap(), 2);
        tx.commit().await.unwrap();
        let (middle, first) = (songs[0], songs[1]);
        let (taken, _) = add_file(&store, &file("a.opus", "One", 1, Codec::Opus)).await;
        let (third, _) = add_file(&store, &file("b.opus", "Two", 2, Codec::Opus)).await;
        let mut tx = store.write().await.unwrap();
        let why = Decision { actor: Actor::Auto, evidence: Vec::new(), confidence: None, scorer: None, features: None };
        tx.merge(MergeKind::Recording, taken.raw(), middle.raw(), &why).await.unwrap();
        for (song, name) in [(middle, "b.opus"), (first, "a.opus")] {
            let path = dir.path().join(name).to_string_lossy().into_owned();
            let at = FiledAt {
                dir: DIR,
                file: LibPath::existing(name).unwrap(),
                path,
                service: Some(Service::YouTubeMusic),
            };
            assert!(tx.download_filed(song, &at).await.unwrap());
        }
        tx.commit().await.unwrap();
        let found = store.filed_downloads().await.unwrap().into_iter().map(|f| (f.song, f.found));
        assert_eq!(found.collect::<Vec<_>>(), [(middle, Some(third)), (first, Some(middle))]);

        let fetcher = fetcher(&store, dir.path());
        fetcher.take_in().await.unwrap();
        assert_eq!(store.filed_downloads().await.unwrap(), []);
        let rows = store.downloads(10).await.unwrap();
        assert!(rows.iter().all(|r| (r.recording, r.state) == (middle, DownloadState::Done)), "{rows:?}");
    }
}
