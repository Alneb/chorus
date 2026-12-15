//! Owning a streamed song [G-168, G-175] (docs/design/DISCOVERY.md §7): its audio becomes a tagged
//! file in the library. Only ever started by a person's click.
//!
//! One song at a time: the audio is taken from the stream cache or fetched, put into its usual
//! container without re-encoding, tagged, and moved into `Downloads/<artist>/<album (year)>/` of the
//! first library directory. When nothing is left to fetch a scan adds the files, which finds the
//! song they are by what their tags say.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use chorus_domain::asset::Service;
use chorus_domain::entity::Recording;
use chorus_domain::id::{Id, UserId};
use chorus_domain::identity::Evidence;
use chorus_domain::name::SafeName;
use chorus_domain::path::LibRoot;
use chorus_domain::stream::StreamRef;
use chorus_domain::time::UnixMs;
use chorus_store::{Actor, Decision, Download, DownloadRow, MergeKind, PlaySource, Store, TrackRow};
use lofty::config::WriteOptions;
use lofty::file::{AudioFile, TaggedFile, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, Tag, TagExt};
use tracing::{info, warn};

use crate::art::{self, ArtCache};
use crate::discover::Discover;
use crate::library_writes::{LibraryWrite, permit};
use crate::scans::Scans;
use crate::transcode::{Source, Transcoder};

/// The folder under the first library directory.
const FOLDER: &str = "Downloads";
/// Tries before a download is given up, and the wait between them.
const TRIES: u32 = 4;
const AGAIN_MS: i64 = 10 * 60 * 1000;
/// Downloads listed.
const LISTED: u32 = 500;
/// A file may be this much shorter or longer than the song is said to be.
const NEAR_MS: u64 = 5_000;

crate::services::area!(
    /// Streamed songs on their way into the library.
    Downloads,
    downloads
);

impl Downloads<'_> {
    crate::services::pass_write! {
        /// Ask for these songs; those here already are left out. How many wait now because of it.
        fn ask_downloads(user: UserId, songs: &[Id<Recording>]) -> u32;
        /// Take one off the list; a file it wrote stays.
        fn forget_download(song: Id<Recording>) -> ();
    }

    /// The downloads, the last asked for first.
    pub async fn list(&self) -> crate::error::Result<Vec<DownloadRow>> {
        Ok(self.store.downloads(LISTED).await?)
    }
}

/// Why a song isn't a file yet.
#[derive(Debug, thiserror::Error)]
enum Trouble {
    /// Trying again won't help.
    #[error("{0}")]
    Final(&'static str),
    #[error("{0}")]
    Later(String),
}

fn later(e: impl std::fmt::Display) -> Trouble {
    Trouble::Later(e.to_string())
}

/// What fetches them (`chorusd`'s sweep, woken by [`Discover::downloads_wake`]).
#[derive(Debug, Clone)]
pub struct Fetcher {
    pub store: Store,
    pub discover: Discover,
    pub transcoder: Transcoder,
    pub art: ArtCache,
    pub scans: Scans,
    /// Files were written since the last scan began.
    unscanned: Arc<AtomicBool>,
}

impl Fetcher {
    pub fn new(store: Store, discover: Discover, transcoder: Transcoder, art: ArtCache, scans: Scans) -> Self {
        // A stopped server may have left files no scan has seen.
        Self { store, discover, transcoder, art, scans, unscanned: Arc::new(AtomicBool::new(true)) }
    }

    /// Fetch the next song, or have the fetched ones indexed. `true`: call again at once.
    pub async fn step(&self, now: UnixMs) -> crate::error::Result<bool> {
        let Some(next) = self.store.next_download(now).await? else {
            self.take_in().await?;
            return Ok(false);
        };
        let Some(allowed) = permit(&self.store).await? else {
            info!(stage = "download", "the library is read-only: downloads wait");
            return Ok(false);
        };
        let outcome = self.fetch(&next, &allowed).await;
        let mut tx = self.store.write().await?;
        match outcome {
            Ok((path, service)) => {
                info!(stage = "download", file = %path.display(), %service, "song filed in the library");
                tx.download_filed(next.recording, &path.to_string_lossy(), service).await?;
                self.unscanned.store(true, Ordering::Relaxed);
            }
            Err(e) => {
                let again = matches!(e, Trouble::Later(_)) && next.attempts + 1 < TRIES;
                warn!(stage = "download", song = next.recording.raw(), again, "download failed: {e}");
                let at = again.then(|| UnixMs(now.0.saturating_add(AGAIN_MS)));
                tx.download_failed(next.recording, &e.to_string(), at).await?;
            }
        }
        tx.commit().await?;
        Ok(true)
    }

    /// Have the filed songs scanned. A file the scan took for another song is joined with the one it
    /// was made from: it is the same audio, whatever the names look like.
    async fn take_in(&self) -> crate::error::Result<()> {
        let filed = self.store.filed_downloads().await?;
        if filed.is_empty() {
            return Ok(());
        }
        let found: Vec<_> = filed.iter().filter_map(|(song, file)| Some((*song, (*file)?))).collect();
        if found.len() < filed.len() && self.unscanned.load(Ordering::Relaxed) && self.scans.start().is_ok() {
            self.unscanned.store(false, Ordering::Relaxed);
        }
        if found.is_empty() {
            return Ok(());
        }
        let mut tx = self.store.write().await?;
        for (song, file) in found {
            tx.download_done(song).await?;
            if song != file {
                let same = Evidence::Download;
                let why = Decision {
                    actor: Actor::Auto,
                    evidence: vec![same],
                    confidence: Some(1.0),
                    scorer: None,
                    features: None,
                };
                tx.merge(MergeKind::Recording, song.raw(), file.raw(), &why).await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }

    /// The song's file, filed, and the service its audio came from.
    async fn fetch(&self, next: &Download, _: &LibraryWrite) -> Result<(PathBuf, Service), Trouble> {
        let song = next.recording;
        let track = self.store.playable_tracks(&[song]).await.map_err(later)?.remove(&song);
        let track = track.ok_or(Trouble::Final("nothing plays this song any more"))?;
        let source = self.store.best_source(track.id, None, chorus_domain::copy_rule::Network::Any).await;
        let stream = match source.map_err(later)? {
            Some(PlaySource::Stream(s)) => s.stream,
            Some(PlaySource::File(_)) => return Err(Trouble::Final("it is here already")),
            None => return Err(Trouble::Final("nothing plays this song any more")),
        };
        let root = self.root().await?;
        let album = self.store.album(track.album_id).await.map_err(later)?;
        let album_artist = album.as_ref().map_or(track.artist.as_str(), |a| a.artist.as_str());
        let (folder, name) = place(&track, album_artist);
        let folder = root.join(FOLDER).join(folder);
        tokio::fs::create_dir_all(&folder).await.map_err(later)?;

        let (part, ending) = self.audio(&stream, &folder, &name).await?;
        let cover = art::cover(&self.store, &self.art, track.album_id, None).await.ok().flatten();
        let target = folder.join(format!("{name}.{ending}"));
        let (from, to) = (part.clone(), target.clone());
        let (said, artist) = (track.duration_ms, album_artist.to_owned());
        let web = stream.web_url();
        let done = tokio::task::spawn_blocking(move || {
            check_length(&from, said)?;
            tag(&from, &track, &artist, web, cover.as_deref())?;
            // Never over a file that is there: the name is taken first.
            std::fs::File::create_new(&to).map_err(|e| match e.kind() {
                std::io::ErrorKind::AlreadyExists => Trouble::Final("a file of that name is there already"),
                _ => later(e),
            })?;
            std::fs::rename(&from, &to).map_err(|e| {
                let _ = std::fs::remove_file(&to);
                later(e)
            })
        })
        .await
        .map_err(later)
        .and_then(|done| done);
        let _ = tokio::fs::remove_file(&part).await;
        done.map(|()| (target, Service::from(stream.provider())))
    }

    /// The first library directory that is in use and there.
    async fn root(&self) -> Result<PathBuf, Trouble> {
        let dirs = self.store.library_dirs().await.map_err(later)?;
        dirs.iter()
            .filter(|d| d.enabled)
            .filter_map(|d| LibRoot::new(&d.path).ok())
            .map(|r| r.as_path().to_owned())
            .find(|p| p.is_dir())
            .ok_or_else(|| later("no library folder is there now"))
    }

    /// The song's audio in its usual container, untagged, as a hidden file in `folder`.
    async fn audio(&self, stream: &StreamRef, folder: &Path, name: &str) -> Result<(PathBuf, &'static str), Trouble> {
        let kept = match self.discover.kept(stream) {
            Some(k) => Some(k),
            None => self.discover.audio(stream).await.map_err(later)?.keep().await.map_err(later)?,
        };
        let part = |ending: &str| folder.join(format!(".{name}.{ending}.part"));
        if let Some(k) = kept {
            let ending = match k.content_type {
                "audio/webm" | "audio/ogg" => "opus",
                "audio/mpeg" => "mp3",
                _ => "m4a",
            };
            let out = part(ending);
            self.transcoder.refile(Source::File(&k.path), &out, ending).await.map_err(later)?;
            return Ok((out, ending));
        }
        let audio = self.discover.audio(stream).await.map_err(later)?;
        audio.wait_available().await;
        let r = audio.resolved();
        let ending = match r.container.as_deref() {
            Some("webm" | "opus" | "ogg") => "opus",
            Some("mp3") => "mp3",
            _ => "m4a",
        };
        let out = part(ending);
        let source = Source::Url { url: &r.url, headers: &r.headers };
        self.transcoder.refile(source, &out, ending).await.map_err(later)?;
        Ok((out, ending))
    }
}

/// `<album artist>/<album> (<year>)` and `<disc>-<nn> <title>`, safe on any file system.
fn place(t: &TrackRow, album_artist: &str) -> (PathBuf, String) {
    let safe = |s: &str, most: usize| SafeName::component(s).truncate_utf16(most).as_str().to_owned();
    let album = t.year.map_or_else(|| t.album.clone(), |y| format!("{} ({y})", t.album));
    let number = match (t.disc.filter(|d| *d > 1), t.number) {
        (Some(d), Some(n)) => format!("{d}-{n:02} "),
        (None, Some(n)) => format!("{n:02} "),
        (_, None) => String::new(),
    };
    // Room for the ending, and for the bytes of scripts that need three per letter.
    (Path::new(&safe(album_artist, 80)).join(safe(&album, 80)), safe(&format!("{number}{}", t.title), 72))
}

/// Read a file by what is in it: while it is made, its name ends in `.part`.
fn read(path: &Path) -> Result<TaggedFile, Trouble> {
    Probe::open(path).map_err(later)?.guess_file_type().map_err(later)?.read().map_err(later)
}

/// Refuse a file that came out cut.
fn check_length(path: &Path, said: Option<u64>) -> Result<(), Trouble> {
    let file = read(path)?;
    let is = u64::try_from(file.properties().duration().as_millis()).unwrap_or(u64::MAX);
    match said {
        Some(said) if said.abs_diff(is) > NEAR_MS.max(said / 40) => {
            Err(later(format!("the audio is {} s long instead of {} s", is / 1000, said / 1000)))
        }
        _ => Ok(()),
    }
}

/// Write the song's facts into a file chorus just made (so there is nothing to lose in it), under
/// the names Picard uses.
fn tag(
    path: &Path,
    t: &TrackRow,
    album_artist: &str,
    web: Option<String>,
    cover: Option<&Path>,
) -> Result<(), Trouble> {
    let kind = read(path)?.primary_tag_type();
    let mut tag = Tag::new(kind);
    let number = |n: Option<u32>| n.map(|n| n.to_string());
    let facts = [
        (ItemKey::TrackTitle, Some(t.title.clone())),
        (ItemKey::TrackArtist, Some(t.artist.clone())),
        (ItemKey::AlbumTitle, Some(t.album.clone())),
        (ItemKey::AlbumArtist, Some(album_artist.to_owned())),
        (ItemKey::RecordingDate, t.year.map(|y| y.to_string())),
        (ItemKey::TrackNumber, number(t.number)),
        (ItemKey::DiscNumber, number(t.disc)),
        (ItemKey::Genre, t.genres.first().cloned()),
        (ItemKey::Comment, web),
    ];
    for (key, value) in facts {
        if let Some(v) = value.filter(|v| !v.trim().is_empty()) {
            tag.insert_text(key, v);
        }
    }
    if let Some(bytes) = cover.and_then(|c| std::fs::read(c).ok())
        && let Some(mime) = art::mime_of(&bytes)
    {
        let picture = Picture::unchecked(bytes).pic_type(PictureType::CoverFront).mime_type(MimeType::from_str(mime));
        tag.push_picture(picture.build());
    }
    tag.save_to_path(path, WriteOptions::default()).map_err(later)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs ffmpeg, like the transcoder's test; skips without it.
    #[test]
    fn a_made_file_is_tagged_and_a_cut_one_refused() {
        let dir = tempfile::tempdir().unwrap();
        // Named as `audio` names an unfinished file.
        let path = dir.path().join(".04 tone.opus.part");
        let made = std::process::Command::new("ffmpeg")
            .args(["-loglevel", "error", "-f", "lavfi", "-i", "sine=duration=8", "-c:a", "libopus", "-f", "ogg"])
            .arg(&path)
            .status();
        if made.is_err() {
            eprintln!("skipped: ffmpeg not installed");
            return;
        }
        let t = TrackRow {
            id: Id::from_raw(1),
            uid: chorus_domain::id::Uid::from_u128(1),
            recording: Id::from_raw(1),
            recording_uid: chorus_domain::id::Uid::from_u128(2),
            title: "What is Life?".into(),
            artist: "George Harrison".into(),
            artist_id: None,
            artist_uid: None,
            album: "All Things: Must Pass".into(),
            album_id: Id::from_raw(1),
            album_uid: chorus_domain::id::Uid::from_u128(3),
            disc: Some(1),
            number: Some(4),
            year: Some(1970),
            duration_ms: Some(8_000),
            codec: chorus_domain::audio::Codec::Opus,
            codec_known: false,
            bitrate_kbps: None,
            loudness: None,
            source: chorus_store::RowSource::Stream(chorus_domain::stream::ProviderId::YtMusic),
            genres: Vec::new(),
        };
        assert!(check_length(&path, Some(8_000)).is_ok());
        assert!(matches!(check_length(&path, Some(180_000)), Err(Trouble::Later(_))));
        tag(&path, &t, "George Harrison", Some("https://example.org/x".into()), None).unwrap();
        let back = read(&path).unwrap();
        let back = back.primary_tag().unwrap();
        assert_eq!(back.get_string(ItemKey::TrackTitle), Some("What is Life?"));
        assert_eq!(back.get_string(ItemKey::AlbumArtist), Some("George Harrison"));
        let (folder, name) = place(&t, "George Harrison");
        assert_eq!(folder, Path::new("George Harrison/All Things- Must Pass (1970)"));
        assert_eq!(name, "04 What is Life");
    }
}
