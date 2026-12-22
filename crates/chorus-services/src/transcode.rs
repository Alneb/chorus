//! Streaming transcodes for clients, with a disk cache.
//!
//! **Not the library's "never re-encode lossy" rule.** That rule (chorus-domain `LosslessFile`)
//! guards files *written into the library*. A stream transcode is temporary: it exists so a phone
//! on mobile data can ask for 96 kbps, and it is never written next to the music. The cache lives
//! in chorus's own data directory and can be deleted at any time.
//!
//! * [`decide`] turns a request (`format`, `maxBitRate`) and the source file into a
//!   [`Delivery`]: the original bytes, or a transcode to a [`Profile`]. Pure, so it is unit-tested.
//! * [`Transcoder::open`] returns a cached file (served with Range support) or a live ffmpeg
//!   stream. A live stream is copied into the cache as it goes and becomes a cache entry only when
//!   ffmpeg finishes successfully (`.part` → rename), so a cut-off transcode never poisons the
//!   cache. Streams that start at an offset (`timeOffset`) are not cached.
//! * After each new entry the cache is trimmed to its byte budget, least recently used first
//!   (hits refresh the file's mtime).

mod waveform;

use std::path::{Path, PathBuf};
use std::process::Stdio;

use chorus_domain::audio::{AudioClass, Codec};
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStderr, ChildStdout, Command};
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

use crate::disk_cache;

pub use chorus_domain::quality::StreamFormat;

/// Whether a source in `codec` is already in `format`.
pub const fn already(format: StreamFormat, codec: Codec) -> bool {
    matches!((format, codec), (StreamFormat::Opus, Codec::Opus) | (StreamFormat::Mp3, Codec::Mp3))
}

/// A transcode target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Profile {
    pub format: StreamFormat,
    /// Clamped to 32..=320.
    pub kbps: u32,
}

impl Profile {
    pub fn new(format: StreamFormat, kbps: u32) -> Self {
        Self { format, kbps: kbps.clamp(32, 320) }
    }
}

/// What to send for a stream request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    Original,
    Transcode(Profile),
}

/// Decide between the original file and a transcode.
///
/// * `format=raw` → the original, always.
/// * A requested format (`opus`/`ogg`, `mp3`) → the original if it is already that format and
///   within `max_kbps`; otherwise a transcode to it. Unknown formats are ignored (clients send
///   all sorts; falling back beats failing playback).
/// * Only `max_kbps` → transcode to Opus when the source is lossless or above the limit.
/// * Nothing → the original.
pub fn decide(source: Codec, source_kbps: Option<u32>, format: Option<&str>, max_kbps: Option<u32>) -> Delivery {
    let max = max_kbps.filter(|m| *m > 0);
    let within = |m: Option<u32>| match (m, source_kbps) {
        (None, _) => true,
        (Some(m), Some(k)) => source.class() == AudioClass::Lossy && k <= m,
        (Some(_), None) => false,
    };
    let requested = match requested(format) {
        Some(Requested::Raw) => return Delivery::Original,
        Some(Requested::To(f)) => Some(f),
        None => None,
    };
    match requested {
        Some(f) if already(f, source) && within(max) => Delivery::Original,
        Some(f) => Delivery::Transcode(Profile::new(f, max.unwrap_or_else(|| f.default_kbps()))),
        None if within(max) => Delivery::Original,
        None => Delivery::Transcode(Profile::new(StreamFormat::Opus, max.unwrap_or(128))),
    }
}

/// A `format` a request may name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Requested {
    /// `raw`: the original, whatever it is.
    Raw,
    To(StreamFormat),
}

/// The format a request names, if chorus knows it (case-insensitive; anything else is ignored).
pub fn requested(format: Option<&str>) -> Option<Requested> {
    match format.map(str::to_ascii_lowercase).as_deref() {
        Some("raw") => Some(Requested::Raw),
        Some("opus" | "ogg") => Some(Requested::To(StreamFormat::Opus)),
        Some("mp3") => Some(Requested::To(StreamFormat::Mp3)),
        _ => None,
    }
}

#[derive(Debug, Error)]
pub enum TranscodeError {
    #[error("could not start ffmpeg ({ffmpeg}): {source}")]
    Spawn { ffmpeg: String, source: std::io::Error },
    #[error("transcode cache: {0}")]
    Cache(std::io::Error),
    #[error("ffmpeg could not read the stream: {0}")]
    Remux(String),
}

/// The result of [`Transcoder::open`].
#[derive(Debug)]
pub enum TranscodeStream {
    /// A finished cache entry: serve it like a file (Range works).
    Cached(PathBuf),
    /// Live ffmpeg output, in chunks; an `Err` item ends the stream with an error.
    Live(mpsc::Receiver<Result<Vec<u8>, std::io::Error>>),
}

/// What ffmpeg reads.
#[derive(Debug, Clone, Copy)]
pub enum Source<'a> {
    File(&'a Path),
    /// A provider's URL, with the headers it expects (never logged: it is signed).
    Url {
        url: &'a str,
        headers: &'a [(String, String)],
    },
}

impl Source<'_> {
    /// The input arguments. A URL may only lead to more URLs: a playlist can't name a local file.
    fn input(self, cmd: &mut Command) {
        match self {
            Self::File(path) => cmd.arg("-i").arg(path),
            Self::Url { url, headers } => {
                let headers: String = headers
                    .iter()
                    .filter(|(k, v)| ![k, v].iter().any(|s| s.contains(['\r', '\n'])))
                    .flat_map(|(k, v)| [k.as_str(), ": ", v, "\r\n"])
                    .collect();
                if !headers.is_empty() {
                    cmd.args(["-headers", &headers]);
                }
                cmd.args(["-protocol_whitelist", "http,https,tls,tcp,crypto", "-i", url])
            }
        };
    }
}

/// Identity of the source, so an edited file never serves a stale transcode.
#[derive(Debug, Clone, Copy)]
pub struct SourceKey<'a> {
    pub path: &'a str,
    pub size: u64,
    pub mtime_ms: i64,
}

/// `entry` if it exists, marked as just used.
fn hit(entry: PathBuf) -> Option<PathBuf> {
    entry.is_file().then(|| {
        disk_cache::touch(&entry);
        debug!(cache = %entry.display(), "transcode cache hit");
        entry
    })
}

/// A message without the URLs in it (a provider's are signed for this server).
pub(crate) fn hide_urls(s: &str) -> String {
    s.split_inclusive(char::is_whitespace).map(|w| if w.contains("://") { "<url> " } else { w }).collect()
}

/// Runs ffmpeg and owns the cache directory.
#[derive(Debug, Clone)]
pub struct Transcoder {
    ffmpeg: PathBuf,
    cache_dir: PathBuf,
    /// The cache's byte budget, its size kept in memory (`disk_cache::Budget`).
    budget: std::sync::Arc<disk_cache::Budget>,
}

impl Transcoder {
    /// The transcode cache (its size, emptying it: the Server page).
    pub fn cache(&self) -> &disk_cache::Budget {
        &self.budget
    }

    pub fn new(
        ffmpeg: impl Into<PathBuf>,
        cache_dir: impl Into<PathBuf>,
        budget_bytes: u64,
    ) -> Result<Self, TranscodeError> {
        let cache_dir = cache_dir.into();
        std::fs::create_dir_all(&cache_dir).map_err(TranscodeError::Cache)?;
        let budget = std::sync::Arc::new(disk_cache::Budget::new(cache_dir.clone(), budget_bytes, "transcode"));
        Ok(Self { ffmpeg: ffmpeg.into(), cache_dir, budget })
    }

    fn cache_path(&self, key: SourceKey<'_>, p: Profile) -> PathBuf {
        self.entry(key, &[p.format.as_str(), &p.kbps.to_string()], p.format.extension())
    }

    /// The cache entry of `key` made `how`.
    fn entry(&self, key: SourceKey<'_>, how: &[&str], extension: &str) -> PathBuf {
        let mut h = blake3::Hasher::new();
        for part in [key.path, &key.size.to_string(), &key.mtime_ms.to_string()].into_iter().chain(how.iter().copied())
        {
            h.update(part.as_bytes());
            h.update(&[0x1f]);
        }
        let hex = h.finalize().to_hex();
        self.cache_dir.join(format!("{}.{}", &hex[..32], extension))
    }

    /// A finished transcode of `key`, if the cache has one (so a stream needn't be resolved).
    pub fn cached(&self, key: SourceKey<'_>, profile: Profile) -> Option<PathBuf> {
        hit(self.cache_path(key, profile))
    }

    /// The audio of a segmented stream as one seekable `.m4a`, copied untouched (SoundCloud's HLS
    /// AAC, DISCOVERY.md §6). Answers when the file is complete: a song takes a few seconds.
    pub fn remuxed(&self, key: SourceKey<'_>) -> Option<PathBuf> {
        hit(self.entry(key, &["remux"], "m4a"))
    }

    /// Make [`Self::remuxed`].
    pub async fn remux(&self, source: Source<'_>, key: SourceKey<'_>) -> Result<PathBuf, TranscodeError> {
        let entry = self.entry(key, &["remux"], "m4a");
        let part = disk_cache::Part::of(&entry);
        self.to_file(source, &["-c", "copy"], &["-movflags", "+faststart", "-f", "mp4"], &part.0).await?;
        tokio::fs::rename(&part.0, &entry).await.map_err(TranscodeError::Cache)?;
        self.budget.added(tokio::fs::metadata(&entry).await.map_or(0, |m| m.len())).await;
        Ok(entry)
    }

    /// The audio of `source` as a plain file of `kind` at `out`, without any tag: copied untouched
    /// (`kbps: None`, the stream must be of that kind already) or re-encoded at `kbps`.
    pub async fn refile(
        &self,
        source: Source<'_>,
        out: &Path,
        kind: chorus_domain::download::Kind,
        kbps: Option<u32>,
    ) -> Result<(), TranscodeError> {
        use chorus_domain::download::Kind;
        let (encoder, container): (&str, &[&str]) = match kind {
            Kind::Opus => ("libopus", &["-f", "ogg"]),
            Kind::Mp3 => ("libmp3lame", &["-f", "mp3"]),
            Kind::Aac => ("aac", &["-movflags", "+faststart", "-f", "mp4"]),
        };
        let bitrate = kbps.map(|k| format!("{k}k"));
        let codec = match &bitrate {
            None => vec!["-c", "copy"],
            Some(b) => vec!["-c:a", encoder, "-b:a", b],
        };
        self.to_file(source, &codec, container, out).await
    }

    /// Run ffmpeg to write `source`'s audio stream with `codec` into a `container` file. Nothing is
    /// left at `out` when it fails.
    async fn to_file(
        &self,
        source: Source<'_>,
        codec: &[&str],
        container: &[&str],
        out: &Path,
    ) -> Result<(), TranscodeError> {
        let mut cmd = Command::new(&self.ffmpeg);
        cmd.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-y"]);
        source.input(&mut cmd);
        cmd.args(["-map", "0:a:0", "-vn", "-map_metadata", "-1"]).args(codec).args(container);
        cmd.arg(out).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
        let done = cmd
            .output()
            .await
            .map_err(|e| TranscodeError::Spawn { ffmpeg: self.ffmpeg.display().to_string(), source: e })?;
        if done.status.success() {
            return Ok(());
        }
        let _ = tokio::fs::remove_file(out).await;
        let why = String::from_utf8_lossy(&done.stderr).lines().next().unwrap_or_default().to_owned();
        Err(TranscodeError::Remux(chorus_providers::http::clip(&hide_urls(&why))))
    }

    /// Open a transcode of `source` to `profile`, from `offset_secs` if given.
    pub fn open(
        &self,
        source: Source<'_>,
        key: SourceKey<'_>,
        profile: Profile,
        offset_secs: Option<u32>,
    ) -> Result<TranscodeStream, TranscodeError> {
        let offset = offset_secs.filter(|s| *s > 0);
        let cached = self.cache_path(key, profile);
        if offset.is_none()
            && let Some(done) = hit(cached.clone())
        {
            return Ok(TranscodeStream::Cached(done));
        }

        let mut cmd = Command::new(&self.ffmpeg);
        cmd.args(["-nostdin", "-hide_banner", "-loglevel", "error"]);
        if let Some(s) = offset {
            cmd.args(["-ss", &s.to_string()]);
        }
        source.input(&mut cmd);
        cmd.args(["-map", "0:a:0", "-vn", "-map_metadata", "-1"]);
        let bitrate = format!("{}k", profile.kbps);
        match profile.format {
            StreamFormat::Opus => cmd.args(["-c:a", "libopus", "-b:a", &bitrate, "-f", "ogg", "-"]),
            StreamFormat::Mp3 => cmd.args(["-c:a", "libmp3lame", "-b:a", &bitrate, "-f", "mp3", "-"]),
        };
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        let child =
            cmd.spawn().map_err(|e| TranscodeError::Spawn { ffmpeg: self.ffmpeg.display().to_string(), source: e })?;
        info!(source = key.path, format = %profile.format, kbps = profile.kbps, offset = offset.unwrap_or(0), "transcoding");

        let (tx, rx) = mpsc::channel(16);
        let keep = offset.is_none().then(|| Keep {
            part: disk_cache::Part::of(&cached),
            entry: cached,
            budget: std::sync::Arc::clone(&self.budget),
        });
        tokio::spawn(pump(child, tx, keep));
        Ok(TranscodeStream::Live(rx))
    }
}

/// Where a live transcode is kept: written to `part`, an `entry` once it is whole.
struct Keep {
    part: disk_cache::Part,
    entry: PathBuf,
    budget: std::sync::Arc<disk_cache::Budget>,
}

/// Who listens to a live transcode, by chunks. `None` once they left.
type Listener = Option<mpsc::Sender<Result<Vec<u8>, std::io::Error>>>;

/// Pass ffmpeg's output to the listener and the cache until it ends. One that fails ends the stream
/// with an error, so nobody takes the piece for the whole song.
async fn pump(mut child: Child, to: mpsc::Sender<Result<Vec<u8>, std::io::Error>>, keep: Option<Keep>) {
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else { return };
    // Read while it runs: a full pipe would stop ffmpeg for good.
    let said = tokio::spawn(first_words(stderr));
    let mut file = match &keep {
        Some(k) => tokio::fs::File::create(&k.part.0).await.ok(),
        None => None,
    };
    let mut listener = Some(to);
    let ended = pour(stdout, &mut file, &mut listener).await;
    if !ended {
        let _ = child.start_kill();
    }
    let ok = child.wait().await.is_ok_and(|s| s.success()) && ended;
    if ended && !ok {
        let said = said.await.unwrap_or_default();
        warn!(stderr = %hide_urls(said.trim()), "ffmpeg failed; nothing cached");
    }
    if !ok && let Some(to) = &listener {
        let _ = to.send(Err(std::io::Error::other("the transcode ended early"))).await;
    }
    let (true, Some(mut file), Some(keep)) = (ok, file, keep) else { return };
    // The last write only fails here (a full disk): what is short is no entry.
    if let Err(e) = file.flush().await {
        warn!(error = %e, "the transcode can't be cached");
        return;
    }
    let size = file.metadata().await.map_or(0, |m| m.len());
    drop(file);
    if tokio::fs::rename(&keep.part.0, &keep.entry).await.is_ok() {
        keep.budget.added(size).await;
    }
}

/// Copy ffmpeg's output to whoever still wants it. Whether it was read to its end: it isn't when
/// nobody listens and nothing is cached any more.
async fn pour(mut stdout: ChildStdout, file: &mut Option<tokio::fs::File>, listener: &mut Listener) -> bool {
    let mut buf = vec![0_u8; 64 * 1024];
    loop {
        let n = match stdout.read(&mut buf).await {
            Ok(0) => return true,
            Ok(n) => n,
            Err(e) => {
                warn!(error = %e, "ffmpeg's output can't be read");
                return false;
            }
        };
        if let Some(f) = file.as_mut()
            && f.write_all(&buf[..n]).await.is_err()
        {
            *file = None; // cache write failed: keep streaming, just don't cache
        }
        if let Some(to) = listener.as_ref()
            && to.send(Ok(buf[..n].to_vec())).await.is_err()
        {
            *listener = None;
        }
        if listener.is_none() && file.is_none() {
            return false;
        }
    }
}

/// The start of what ffmpeg says, reading all of it (a broken file can fill megabytes).
async fn first_words(mut stderr: ChildStderr) -> String {
    let (mut said, mut buf) = (Vec::new(), vec![0_u8; 4096]);
    while let Ok(n @ 1..) = stderr.read(&mut buf).await {
        if said.len() < 8 * 1024 {
            said.extend_from_slice(&buf[..n]);
        }
    }
    String::from_utf8_lossy(&said).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPUS128: Delivery = Delivery::Transcode(Profile { format: StreamFormat::Opus, kbps: 128 });

    #[test]
    fn decisions() {
        use Codec::{Flac, Mp3, Opus, Vorbis};
        assert_eq!(decide(Vorbis, Some(160), None, None), Delivery::Original);
        assert_eq!(decide(Vorbis, Some(160), Some("raw"), Some(64)), Delivery::Original);
        assert_eq!(decide(Vorbis, Some(160), None, Some(320)), Delivery::Original);
        assert_eq!(
            decide(Vorbis, Some(160), None, Some(96)),
            Delivery::Transcode(Profile::new(StreamFormat::Opus, 96))
        );
        // A lossless source is "above" any limit.
        assert_eq!(decide(Flac, Some(900), None, Some(128)), OPUS128);
        assert_eq!(decide(Flac, None, None, Some(128)), OPUS128);
        // Requested format: kept when already right, else converted.
        assert_eq!(decide(Opus, Some(128), Some("opus"), None), Delivery::Original);
        assert_eq!(
            decide(Opus, Some(128), Some("mp3"), None),
            Delivery::Transcode(Profile::new(StreamFormat::Mp3, 192))
        );
        assert_eq!(
            decide(Mp3, Some(320), Some("mp3"), Some(128)),
            Delivery::Transcode(Profile::new(StreamFormat::Mp3, 128))
        );
        // Unknown formats fall back to the bitrate rule.
        assert_eq!(decide(Vorbis, Some(160), Some("flac"), None), Delivery::Original);
        // Bitrates are clamped.
        assert_eq!(Profile::new(StreamFormat::Opus, 8).kbps, 32);
    }

    /// A shell script in ffmpeg's place, piped as [`Transcoder::open`] does.
    fn script(sh: &str) -> Child {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", sh]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        cmd.spawn().unwrap()
    }

    fn keep(dir: &Path) -> Keep {
        let entry = dir.join("song.ogg");
        let budget = std::sync::Arc::new(disk_cache::Budget::new(dir.to_owned(), 1 << 20, "test"));
        Keep { part: disk_cache::Part::of(&entry), entry, budget }
    }

    /// Everything the listener gets, once the transcode is over; `false`: it ended with an error.
    async fn heard(child: Child, keep: Option<Keep>) -> (Vec<u8>, bool) {
        let (tx, mut rx) = mpsc::channel(16);
        let running = tokio::spawn(pump(child, tx, keep));
        let (mut bytes, mut whole) = (Vec::new(), true);
        while let Some(piece) = rx.recv().await {
            match piece {
                Ok(b) => bytes.extend(b),
                Err(_) => whole = false,
            }
        }
        running.await.unwrap();
        (bytes, whole)
    }

    const SOON: std::time::Duration = std::time::Duration::from_secs(20);

    #[tokio::test]
    async fn a_transcode_nobody_wants_any_more_is_stopped() {
        let (tx, rx) = mpsc::channel(16);
        drop(rx);
        // Never ends by itself, and nothing is cached (an offset): it must be stopped.
        tokio::time::timeout(SOON, pump(script("exec yes"), tx, None)).await.expect("ffmpeg was left running");
    }

    #[tokio::test]
    async fn a_talkative_ffmpeg_does_not_get_stuck() {
        let loud = script("head -c 1000000 /dev/zero >&2; printf done");
        let got = tokio::time::timeout(SOON, heard(loud, None)).await.expect("stuck on a full pipe");
        assert_eq!(got, (b"done".to_vec(), true));
    }

    #[tokio::test]
    async fn a_failed_transcode_ends_with_an_error_and_is_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let got = heard(script("printf half; exit 1"), Some(keep(dir.path()))).await;
        assert_eq!(got, (b"half".to_vec(), false));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "no entry and no part");
    }

    /// A full disk shows only when the last bytes are flushed.
    #[tokio::test]
    async fn a_transcode_the_disk_has_no_room_for_is_not_an_entry() {
        let dir = tempfile::tempdir().unwrap();
        let keep = keep(dir.path());
        std::os::unix::fs::symlink("/dev/full", &keep.part.0).unwrap();
        let got = heard(script("printf song"), Some(keep)).await;
        assert_eq!(got, (b"song".to_vec(), true), "the listener has it all");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    /// Needs ffmpeg with libopus (present on the dev machine and in the server image). Skips
    /// with a message when ffmpeg is missing, so the gate still runs elsewhere.
    #[tokio::test]
    async fn live_transcode_fills_the_cache_then_hits_it() {
        if std::process::Command::new("ffmpeg").arg("-version").output().is_err() {
            eprintln!("skipped: ffmpeg not installed");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("tone.flac");
        let made = std::process::Command::new("ffmpeg")
            .args(["-loglevel", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=2", "-c:a", "flac"])
            .arg(&src)
            .status()
            .unwrap();
        assert!(made.success());
        let t = Transcoder::new("ffmpeg", dir.path().join("cache"), 10 * 1024 * 1024).unwrap();
        let key = SourceKey { path: "ORIGINALS/tone.flac", size: 1, mtime_ms: 1 };
        let p = Profile::new(StreamFormat::Opus, 64);

        let TranscodeStream::Live(mut rx) = t.open(Source::File(&src), key, p, None).unwrap() else {
            panic!("expected live")
        };
        let mut bytes = Vec::new();
        while let Some(chunk) = rx.recv().await {
            bytes.extend(chunk.unwrap());
        }
        assert!(bytes.starts_with(b"OggS"), "Ogg container expected");

        // The cache entry appears once ffmpeg has exited and the part file was renamed.
        let cached = t.cache_path(key, p);
        for _ in 0..50 {
            if cached.exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        match t.open(Source::File(&src), key, p, None).unwrap() {
            TranscodeStream::Cached(path) => assert_eq!(std::fs::read(path).unwrap(), bytes),
            TranscodeStream::Live(_) => panic!("expected a cache hit"),
        }
        // A changed source (new mtime) never reuses the old entry.
        let newer = SourceKey { mtime_ms: 2, ..key };
        assert!(matches!(t.open(Source::File(&src), newer, p, None).unwrap(), TranscodeStream::Live(_)));
    }
}
