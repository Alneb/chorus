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

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use chorus_domain::audio::{AudioClass, Codec};
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

chorus_domain::wire_enum! {
    /// Formats chorus transcodes to.
    pub enum StreamFormat {
        /// Opus in Ogg: the best quality per bit; the default.
        Opus = "opus",
        /// MP3, for clients that can't play Opus.
        Mp3 = "mp3",
    }
}

impl StreamFormat {
    pub const fn content_type(self) -> &'static str {
        match self {
            Self::Opus => "audio/ogg",
            Self::Mp3 => "audio/mpeg",
        }
    }
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Opus => "opus",
            Self::Mp3 => "mp3",
        }
    }
    const fn default_kbps(self) -> u32 {
        match self {
            Self::Opus => 128,
            Self::Mp3 => 192,
        }
    }
    /// Whether a source in `codec` is already in this format.
    const fn matches(self, codec: Codec) -> bool {
        matches!((self, codec), (Self::Opus, Codec::Opus) | (Self::Mp3, Codec::Mp3))
    }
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
    let requested = match format.map(str::to_ascii_lowercase).as_deref() {
        Some("raw") => return Delivery::Original,
        Some("opus" | "ogg") => Some(StreamFormat::Opus),
        Some("mp3") => Some(StreamFormat::Mp3),
        _ => None,
    };
    match requested {
        Some(f) if f.matches(source) && within(max) => Delivery::Original,
        Some(f) => Delivery::Transcode(Profile::new(f, max.unwrap_or_else(|| f.default_kbps()))),
        None if within(max) => Delivery::Original,
        None => Delivery::Transcode(Profile::new(StreamFormat::Opus, max.unwrap_or(128))),
    }
}

#[derive(Debug, Error)]
pub enum TranscodeError {
    #[error("could not start ffmpeg ({ffmpeg}): {source}")]
    Spawn { ffmpeg: String, source: std::io::Error },
    #[error("transcode cache: {0}")]
    Cache(std::io::Error),
}

/// The result of [`Transcoder::open`].
#[derive(Debug)]
pub enum TranscodeStream {
    /// A finished cache entry: serve it like a file (Range works).
    Cached(PathBuf),
    /// Live ffmpeg output, in chunks; an `Err` item ends the stream with an error.
    Live(mpsc::Receiver<Result<Vec<u8>, std::io::Error>>),
}

/// Identity of the source, so an edited file never serves a stale transcode.
#[derive(Debug, Clone, Copy)]
pub struct SourceKey<'a> {
    pub path: &'a str,
    pub size: u64,
    pub mtime_ms: i64,
}

static PART_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Runs ffmpeg and owns the cache directory.
#[derive(Debug, Clone)]
pub struct Transcoder {
    ffmpeg: PathBuf,
    cache_dir: PathBuf,
    budget_bytes: u64,
}

impl Transcoder {
    pub fn new(
        ffmpeg: impl Into<PathBuf>,
        cache_dir: impl Into<PathBuf>,
        budget_bytes: u64,
    ) -> Result<Self, TranscodeError> {
        let cache_dir = cache_dir.into();
        std::fs::create_dir_all(&cache_dir).map_err(TranscodeError::Cache)?;
        Ok(Self { ffmpeg: ffmpeg.into(), cache_dir, budget_bytes })
    }

    fn cache_path(&self, key: SourceKey<'_>, p: Profile) -> PathBuf {
        let mut h = blake3::Hasher::new();
        for part in [key.path, &key.size.to_string(), &key.mtime_ms.to_string(), p.format.as_str(), &p.kbps.to_string()]
        {
            h.update(part.as_bytes());
            h.update(&[0x1f]);
        }
        let hex = h.finalize().to_hex();
        self.cache_dir.join(format!("{}.{}", &hex[..32], p.format.extension()))
    }

    /// Open a transcode of `source` (absolute path) to `profile`, from `offset_secs` if given.
    pub async fn open(
        &self,
        source: &Path,
        key: SourceKey<'_>,
        profile: Profile,
        offset_secs: Option<u32>,
    ) -> Result<TranscodeStream, TranscodeError> {
        let offset = offset_secs.filter(|s| *s > 0);
        let cached = self.cache_path(key, profile);
        if offset.is_none() && tokio::fs::metadata(&cached).await.is_ok() {
            // Refresh the entry's age for LRU trimming; failure only affects eviction order.
            let _ = std::fs::File::options().write(true).open(&cached).and_then(|f| f.set_modified(SystemTime::now()));
            debug!(cache = %cached.display(), "transcode cache hit");
            return Ok(TranscodeStream::Cached(cached));
        }

        let mut cmd = Command::new(&self.ffmpeg);
        cmd.args(["-nostdin", "-hide_banner", "-loglevel", "error"]);
        if let Some(s) = offset {
            cmd.args(["-ss", &s.to_string()]);
        }
        cmd.arg("-i").arg(source).args(["-map", "0:a:0", "-vn", "-map_metadata", "-1"]);
        let bitrate = format!("{}k", profile.kbps);
        match profile.format {
            StreamFormat::Opus => cmd.args(["-c:a", "libopus", "-b:a", &bitrate, "-f", "ogg", "-"]),
            StreamFormat::Mp3 => cmd.args(["-c:a", "libmp3lame", "-b:a", &bitrate, "-f", "mp3", "-"]),
        };
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        let mut child =
            cmd.spawn().map_err(|e| TranscodeError::Spawn { ffmpeg: self.ffmpeg.display().to_string(), source: e })?;
        info!(source = %source.display(), format = %profile.format, kbps = profile.kbps, offset = offset.unwrap_or(0), "transcoding");

        let (tx, rx) = mpsc::channel(16);
        let part = (offset.is_none()).then(|| {
            let n = PART_COUNTER.fetch_add(1, Ordering::Relaxed);
            cached.with_extension(format!("{}.{}.{n}.part", profile.format.extension(), std::process::id()))
        });
        let this = self.clone();
        tokio::spawn(async move {
            let Some(mut stdout) = child.stdout.take() else { return };
            let mut file = match &part {
                Some(p) => tokio::fs::File::create(p).await.ok(),
                None => None,
            };
            let mut buf = vec![0_u8; 64 * 1024];
            let mut client_gone = false;
            loop {
                match stdout.read(&mut buf).await {
                    Ok(0) => break,
                    Ok(n) => {
                        if let Some(f) = file.as_mut()
                            && f.write_all(&buf[..n]).await.is_err()
                        {
                            file = None; // cache write failed: keep streaming, just don't cache
                        }
                        if !client_gone && tx.send(Ok(buf[..n].to_vec())).await.is_err() {
                            client_gone = true;
                            // Nobody is listening and nothing is being cached: stop ffmpeg.
                            if file.is_none() {
                                break;
                            }
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e)).await;
                        break;
                    }
                }
            }
            let status = child.wait().await;
            let mut stderr = String::new();
            if let Some(mut e) = child.stderr.take() {
                let _ = e.read_to_string(&mut stderr).await;
            }
            let ok = status.as_ref().is_ok_and(std::process::ExitStatus::success);
            match (ok, file, part) {
                (true, Some(mut f), Some(p)) => {
                    let _ = f.flush().await;
                    drop(f);
                    if tokio::fs::rename(&p, &cached).await.is_ok() {
                        this.trim().await;
                    }
                }
                (_, _, Some(p)) => {
                    let _ = tokio::fs::remove_file(&p).await;
                    if !ok && !client_gone {
                        warn!(stderr = %stderr.trim(), "ffmpeg failed; nothing cached");
                    }
                }
                _ => {}
            }
        });
        Ok(TranscodeStream::Live(rx))
    }

    /// Delete least-recently-used entries until the cache fits its budget.
    async fn trim(&self) {
        let dir = self.cache_dir.clone();
        let budget = self.budget_bytes;
        let _ = tokio::task::spawn_blocking(move || {
            let Ok(rd) = std::fs::read_dir(&dir) else { return };
            let mut entries: Vec<(SystemTime, u64, PathBuf)> = rd
                .filter_map(Result::ok)
                .filter(|e| e.path().extension().is_some_and(|x| x != "part"))
                .filter_map(|e| {
                    let m = e.metadata().ok()?;
                    Some((m.modified().ok()?, m.len(), e.path()))
                })
                .collect();
            let mut total: u64 = entries.iter().map(|(_, n, _)| n).sum();
            entries.sort_by_key(|(t, _, _)| *t);
            for (_, n, p) in entries {
                if total <= budget {
                    break;
                }
                if std::fs::remove_file(&p).is_ok() {
                    total -= n;
                    debug!(evicted = %p.display(), "transcode cache over budget");
                }
            }
        })
        .await;
    }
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

        let TranscodeStream::Live(mut rx) = t.open(&src, key, p, None).await.unwrap() else { panic!("expected live") };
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
        match t.open(&src, key, p, None).await.unwrap() {
            TranscodeStream::Cached(path) => assert_eq!(std::fs::read(path).unwrap(), bytes),
            TranscodeStream::Live(_) => panic!("expected a cache hit"),
        }
        // A changed source (new mtime) never reuses the old entry.
        let newer = SourceKey { mtime_ms: 2, ..key };
        assert!(matches!(t.open(&src, newer, p, None).await.unwrap(), TranscodeStream::Live(_)));
    }
}
