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
//! * Whoever asks for a transcode that is being made reads along from its `.part`: one ffmpeg per entry,
//!   and it waits for nobody ([`follow`]). A transcode that is done within [`WHOLE_SOON`] is waited for instead,
//!   as only a whole one can be sought in ([`Transcoder::under_way`]).
//! * A provider's stream is fetched by the server itself and handed to ffmpeg piece by piece
//!   ([`Transcoder::open_fed`]): the fetch survives what ffmpeg alone doesn't (an expired address, a cut).
//! * A song that is part of a longer file is cut out of it once ([`Transcoder::cut`]), and the cut is then the source
//!   of everything else.
//! * After each new entry the cache is trimmed to its byte budget, least recently used first
//!   (hits refresh the file's mtime).

mod waveform;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bytes::Bytes;
use chorus_domain::audio::{AudioClass, Codec};
use chorus_domain::cue;
use chorus_domain::stream::ProviderId;
use chorus_store::PlayedPart;
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use tokio::sync::{mpsc, watch};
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
    /// Only this part of a file.
    Part(&'a Path, PlayedPart),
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
            Self::Part(path, PlayedPart { start, end }) => {
                let from = cue::exact_micros(start);
                cmd.args(["-ss", &format!("{from}us")]);
                if let Some(to) = end.map(cue::exact_micros) {
                    cmd.args(["-t", &format!("{}us", to.saturating_sub(from))]);
                }
                cmd.arg("-i").arg(path)
            }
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

/// Audio that comes in pieces, for ffmpeg to read from a pipe.
#[derive(Debug)]
pub struct Fed {
    pub body: mpsc::Receiver<std::io::Result<Bytes>>,
    /// How many bytes come, when that is known.
    pub bytes: Option<u64>,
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
    budget: Arc<disk_cache::Budget>,
    making: Making,
    /// Held while a file is made [`Self::like_a_stream`]: a player asks for several pieces of a song at once.
    copying: Arc<tokio::sync::Mutex<()>>,
    /// As much for [`Self::remux`] and [`Self::cut`], song by song: its provider may be slow.
    remuxing: Arc<disk_cache::Turns>,
    /// How long somebody waits for a transcode in the making to be whole.
    patience: Duration,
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
        let budget = Arc::new(disk_cache::Budget::new(cache_dir.clone(), budget_bytes, "transcode"));
        Ok(Self {
            ffmpeg: ffmpeg.into(),
            cache_dir,
            budget,
            making: Making::default(),
            copying: Arc::default(),
            remuxing: Arc::default(),
            patience: WHOLE_SOON,
        })
    }

    /// The same, for who reads along at once and never seeks (`playback::pieces`).
    #[must_use]
    pub fn at_once(&self) -> Self {
        Self { patience: Duration::ZERO, ..self.clone() }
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
        let _turn = self.remuxing.take(key.path).await;
        if let Some(done) = hit(entry.clone()) {
            return Ok(done);
        }
        self.made(entry, source, &["-c", "copy"], &["-movflags", "+faststart", "-f", "mp4"]).await
    }

    /// `part` of `file`, which is in `codec`, as a FLAC file of its own: nothing is lost, and the next part goes on at
    /// the very next sample. It takes a second or two.
    pub async fn cut(
        &self,
        file: &Path,
        key: SourceKey<'_>,
        codec: Codec,
        part: PlayedPart,
    ) -> Result<PathBuf, TranscodeError> {
        let (start, end) = (part.start.0.to_string(), part.end.map_or_else(String::new, |e| e.0.to_string()));
        let entry = self.entry(key, &["part", &start, &end], "flac");
        let _turn = self.remuxing.take(&entry.to_string_lossy()).await;
        if let Some(done) = hit(entry.clone()) {
            return Ok(done);
        }
        let mut how = vec!["-map_chapters", "-1", "-c:a", "flac"];
        // Decoded, a lossy file has no depth of its own; ffmpeg would take 24 bits, twice as large for nothing.
        if codec.class() == AudioClass::Lossy {
            how.extend(["-sample_fmt", "s16"]);
        }
        self.made(entry, Source::Part(file, part), &how, &["-f", "flac"]).await
    }

    /// The song of `file` as `provider` would send it, whole: its container, codec and about its bitrate, in
    /// stereo, with no tag, picture or chapter (design/GUESTS.md §The library's files). A song takes a few seconds;
    /// they are made one after another.
    pub async fn like_a_stream(
        &self,
        file: &Path,
        key: SourceKey<'_>,
        provider: ProviderId,
    ) -> Result<PathBuf, TranscodeError> {
        let container = provider.container();
        let entry = self.entry(key, &["stream"], container);
        let _alone = self.copying.lock().await;
        if let Some(done) = hit(entry.clone()) {
            return Ok(done);
        }
        // Bitexact: made again after the cache let it go, it is the same bytes, and a player goes on where it was.
        let plain = ["-map_chapters", "-1", "-ac", "2", "-fflags", "+bitexact", "-flags:a", "+bitexact"];
        let (codec, wrap): (&[&str], &[&str]) = match container {
            "webm" => (&["-c:a", "libopus", "-b:a", "128k"], &["-f", "webm"]),
            "m4a" => (&["-c:a", "aac", "-b:a", "160k", "-ar", "44100"], &["-movflags", "+faststart", "-f", "mp4"]),
            _ => (&["-c:a", "libmp3lame", "-b:a", "128k", "-ar", "44100"], &["-f", "mp3"]),
        };
        self.made(entry, Source::File(file), &[&plain[..], codec].concat(), wrap).await
    }

    /// Have ffmpeg make `entry` of `source` ([`Self::to_file`]).
    async fn made(
        &self,
        entry: PathBuf,
        source: Source<'_>,
        codec: &[&str],
        container: &[&str],
    ) -> Result<PathBuf, TranscodeError> {
        let part = disk_cache::Part::of(&entry);
        self.to_file(source, codec, container, &part.0).await?;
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

    /// The transcode of `key` if somebody has it already or is having it made. Whoever asks for one in the making is
    /// often a player that asks again because it couldn't seek in the first answer: a whole file is worth a
    /// short wait ([`WHOLE_SOON`]); past that they read along.
    pub async fn under_way(&self, key: SourceKey<'_>, profile: Profile) -> Option<TranscodeStream> {
        let entry = self.cache_path(key, profile);
        if let Some(done) = hit(entry.clone()) {
            return Some(TranscodeStream::Cached(done));
        }
        let (part, mut grown) = self.making.join(&entry)?;
        // Its sender goes when the entry is in its place, or when the transcode broke off.
        if tokio::time::timeout(self.patience, async { while grown.changed().await.is_ok() {} }).await.is_ok() {
            return hit(entry).map(TranscodeStream::Cached);
        }
        let (tx, rx) = mpsc::channel(16);
        tokio::spawn(follow(tokio::fs::File::from_std(part), 0, grown, tx));
        Some(TranscodeStream::Live(rx))
    }

    /// Open a transcode of `source` to `profile`, from `offset_secs` if given.
    pub fn open(
        &self,
        source: Source<'_>,
        key: SourceKey<'_>,
        profile: Profile,
        offset_secs: Option<u32>,
    ) -> Result<TranscodeStream, TranscodeError> {
        self.begin(key, profile, offset_secs, |cmd| source.input(cmd), None)
    }

    /// As [`Self::open`], of audio that comes in pieces. One that breaks off ends the transcode with an error.
    pub fn open_fed(
        &self,
        fed: Fed,
        key: SourceKey<'_>,
        profile: Profile,
        offset_secs: Option<u32>,
    ) -> Result<TranscodeStream, TranscodeError> {
        let pipe = |cmd: &mut Command| {
            cmd.args(["-i", "pipe:0"]);
        };
        self.begin(key, profile, offset_secs, pipe, Some(fed))
    }

    fn begin(
        &self,
        key: SourceKey<'_>,
        profile: Profile,
        offset_secs: Option<u32>,
        input: impl FnOnce(&mut Command),
        fed: Option<Fed>,
    ) -> Result<TranscodeStream, TranscodeError> {
        let offset = offset_secs.filter(|s| *s > 0);
        let cached = self.cache_path(key, profile);
        if offset.is_none()
            && let Some(done) = hit(cached.clone())
        {
            return Ok(TranscodeStream::Cached(done));
        }
        let (tx, rx) = mpsc::channel(16);
        if offset.is_none()
            && let Some((part, grown)) = self.making.join(&cached)
        {
            debug!(source = key.path, "reading along with a transcode that is being made");
            tokio::spawn(follow(tokio::fs::File::from_std(part), 0, grown, tx));
            return Ok(TranscodeStream::Live(rx));
        }

        let mut cmd = Command::new(&self.ffmpeg);
        cmd.args(["-nostdin", "-hide_banner", "-loglevel", "error"]);
        let skip = offset.map(|s| ["-ss".to_owned(), s.to_string()]).into_iter().flatten();
        // A pipe can't be sought in: what lies before is decoded and dropped.
        if fed.is_some() {
            input(&mut cmd);
            cmd.args(skip);
        } else {
            cmd.args(skip);
            input(&mut cmd);
        }
        cmd.args(["-map", "0:a:0", "-vn", "-map_metadata", "-1"]);
        let bitrate = format!("{}k", profile.kbps);
        match profile.format {
            StreamFormat::Opus => cmd.args(["-c:a", "libopus", "-b:a", &bitrate, "-f", "ogg", "-"]),
            StreamFormat::Mp3 => cmd.args(["-c:a", "libmp3lame", "-b:a", &bitrate, "-f", "mp3", "-"]),
        };
        let stdin = if fed.is_some() { Stdio::piped() } else { Stdio::null() };
        cmd.stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        let child =
            cmd.spawn().map_err(|e| TranscodeError::Spawn { ffmpeg: self.ffmpeg.display().to_string(), source: e })?;
        info!(source = key.path, format = %profile.format, kbps = profile.kbps, offset = offset.unwrap_or(0), "transcoding");

        let keep = offset.is_none().then(|| Keep::new(cached, Arc::clone(&self.budget), &self.making));
        tokio::spawn(pump(child, fed, tx, keep));
        Ok(TranscodeStream::Live(rx))
    }
}

/// Where a live transcode is kept: written to `part`, an `entry` once it is whole.
struct Keep {
    part: disk_cache::Part,
    entry: PathBuf,
    budget: Arc<disk_cache::Budget>,
    /// Only for what its drop does: off the list before `grown` goes, which tells those who wait that it is over.
    _listed: Listed,
    grown: watch::Sender<Grown>,
}

impl Keep {
    /// Listed among what is being made, with its (still empty) part.
    fn new(entry: PathBuf, budget: Arc<disk_cache::Budget>, making: &Making) -> Self {
        let part = disk_cache::Part::of(&entry);
        let grown = watch::Sender::new(Grown::default());
        let listed = Listed { making: making.clone(), entry: entry.clone(), part: part.0.clone() };
        if std::fs::File::create(&part.0).is_ok() {
            making.with(|all| all.insert(entry.clone(), (part.0.clone(), grown.subscribe())));
        }
        Self { part, entry, budget, _listed: listed, grown }
    }
}

/// How much of a transcode is in its part. Its sender gone before it is whole: it broke off.
#[derive(Debug, Clone, Copy, Default)]
struct Grown {
    bytes: u64,
    whole: bool,
}

type Parts = HashMap<PathBuf, (PathBuf, watch::Receiver<Grown>)>;

/// The transcodes being made, by the entry each will be.
#[derive(Debug, Clone, Default)]
struct Making(Arc<Mutex<Parts>>);

impl Making {
    fn with<R>(&self, f: impl FnOnce(&mut Parts) -> R) -> R {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The part of `entry`, open to read along.
    fn join(&self, entry: &Path) -> Option<(std::fs::File, watch::Receiver<Grown>)> {
        self.with(|all| {
            let (part, grown) = all.get(entry)?;
            Some((std::fs::File::open(part).ok()?, grown.clone()))
        })
    }
}

/// Takes a transcode off the list when it ends, whichever way.
struct Listed {
    making: Making,
    entry: PathBuf,
    part: PathBuf,
}

impl Drop for Listed {
    fn drop(&mut self) {
        self.making.with(|all| {
            if all.get(&self.entry).is_some_and(|(part, _)| *part == self.part) {
                all.remove(&self.entry);
            }
        });
    }
}

/// Send what is in a part from byte `at` on, as it grows.
async fn follow(mut part: tokio::fs::File, mut at: u64, mut grown: watch::Receiver<Grown>, to: Sender) {
    let mut sent = part.seek(std::io::SeekFrom::Start(at)).await.map(drop);
    while sent.is_ok() {
        let Grown { bytes, whole } = *grown.borrow_and_update();
        while at < bytes {
            let mut piece = vec![0_u8; usize::try_from(bytes - at).unwrap_or(PIECE).min(PIECE)];
            sent = part.read_exact(&mut piece).await.map(drop);
            if sent.is_err() {
                break;
            }
            at += piece.len() as u64;
            if to.send(Ok(piece)).await.is_err() {
                return;
            }
        }
        if whole && sent.is_ok() {
            return;
        }
        if grown.changed().await.is_err() {
            break;
        }
    }
    let _ = to.send(Err(broke_off())).await;
}

fn broke_off() -> std::io::Error {
    std::io::Error::other("the transcode ended early")
}

/// [`Transcoder::under_way`]'s usual patience.
const WHOLE_SOON: Duration = Duration::from_secs(10);

/// How much is read and sent at once.
const PIECE: usize = 64 * 1024;

type Sender = mpsc::Sender<Result<Vec<u8>, std::io::Error>>;

/// Who listens to a live transcode, by chunks. `None` once they left.
type Listener = Option<Sender>;

/// Give ffmpeg its input. Whether that was all of it: an ffmpeg whose input just ends takes the piece for the song.
async fn feed(mut to: ChildStdin, mut fed: Fed) -> bool {
    let mut left = fed.bytes;
    while let Some(piece) = fed.body.recv().await {
        let piece = match piece {
            Ok(p) => p,
            Err(e) => {
                warn!("the stream that is transcoded broke off: {e}");
                return false;
            }
        };
        // It stopped reading: how it ends says why.
        if to.write_all(&piece).await.is_err() {
            return true;
        }
        left = left.map(|l| l.saturating_sub(piece.len() as u64));
    }
    left.is_none_or(|l| l == 0)
}

/// Pass ffmpeg's output to the listener and the cache until it ends. One that fails ends the stream
/// with an error, so nobody takes the piece for the whole song.
async fn pump(mut child: Child, fed: Option<Fed>, to: Sender, keep: Option<Keep>) {
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else { return };
    let fed = fed.zip(child.stdin.take()).map(|(fed, stdin)| tokio::spawn(feed(stdin, fed)));
    // Read while it runs: a full pipe would stop ffmpeg for good.
    let said = tokio::spawn(first_words(stderr));
    let mut file = match &keep {
        Some(k) => tokio::fs::File::create(&k.part.0).await.ok(),
        None => None,
    };
    let mut listener = Some(to);
    let ended = pour(stdout, keep.as_ref(), &mut file, &mut listener).await;
    if !ended {
        let _ = child.start_kill();
    }
    let done = child.wait().await.is_ok_and(|s| s.success()) && ended;
    let ok = done
        && match fed {
            Some(all) => all.await.unwrap_or(false),
            None => true,
        };
    if ended && !done {
        let said = said.await.unwrap_or_default();
        warn!(stderr = %hide_urls(said.trim()), "ffmpeg failed; nothing cached");
    }
    if !ok && let Some(to) = &listener {
        let _ = to.send(Err(broke_off())).await;
    }
    let (true, Some(mut file), Some(keep)) = (ok, file, keep) else { return };
    // The last write only fails here (a full disk): what is short is no entry.
    if let Err(e) = file.flush().await {
        warn!(error = %e, "the transcode can't be cached");
        return;
    }
    let size = file.metadata().await.map_or(0, |m| m.len());
    drop(file);
    keep.grown.send_modify(|g| g.whole = true);
    if tokio::fs::rename(&keep.part.0, &keep.entry).await.is_ok() {
        keep.budget.added(size).await;
    }
}

/// Copy ffmpeg's output to whoever still wants it. Whether it was read to its end: it isn't when
/// nobody listens and nothing is cached any more.
async fn pour(
    mut stdout: ChildStdout,
    keep: Option<&Keep>,
    file: &mut Option<tokio::fs::File>,
    listener: &mut Listener,
) -> bool {
    let mut buf = vec![0_u8; PIECE];
    loop {
        let n = match stdout.read(&mut buf).await {
            Ok(0) => return true,
            Ok(n) => n,
            Err(e) => {
                warn!(error = %e, "ffmpeg's output can't be read");
                return false;
            }
        };
        if let Some(f) = file.as_mut() {
            // Flushed: those who read along see it.
            match f.write_all(&buf[..n]).await {
                Ok(()) if f.flush().await.is_ok() => {
                    if let Some(k) = keep {
                        k.grown.send_modify(|g| g.bytes += n as u64);
                    }
                }
                _ => *file = None, // cache write failed: keep streaming, just don't cache
            }
        }
        if let Some(to) = listener.take() {
            *listener = pass_on(to, &buf[..n], keep.filter(|_| file.is_some())).await;
        }
        if listener.is_none() && file.is_none() {
            return false;
        }
    }
}

/// Give the listener the next piece. One slower than ffmpeg reads the rest from the part, so nobody else
/// waits for them. `None`: they need no more from here.
async fn pass_on(to: Sender, piece: &[u8], keep: Option<&Keep>) -> Listener {
    match to.try_send(Ok(piece.to_vec())) {
        Ok(()) => return Some(to),
        Err(mpsc::error::TrySendError::Closed(_)) => return None,
        Err(mpsc::error::TrySendError::Full(_)) => {}
    }
    if let Some(k) = keep
        && let Ok(part) = tokio::fs::File::open(&k.part.0).await
    {
        let grown = k.grown.subscribe();
        let at = grown.borrow().bytes - piece.len() as u64;
        tokio::spawn(follow(part, at, grown, to));
        return None;
    }
    to.send(Ok(piece.to_vec())).await.is_ok().then_some(to)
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
        let budget = Arc::new(disk_cache::Budget::new(dir.to_owned(), 1 << 20, "test"));
        Keep::new(entry, budget, &Making::default())
    }

    /// Everything the listener gets, once the transcode is over; `false`: it ended with an error.
    async fn heard(child: Child, keep: Option<Keep>) -> (Vec<u8>, bool) {
        let (tx, mut rx) = mpsc::channel(16);
        let running = tokio::spawn(pump(child, None, tx, keep));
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
        tokio::time::timeout(SOON, pump(script("exec yes"), None, tx, None)).await.expect("ffmpeg was left running");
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
        std::fs::remove_file(&keep.part.0).unwrap();
        std::os::unix::fs::symlink("/dev/full", &keep.part.0).unwrap();
        let got = heard(script("printf song"), Some(keep)).await;
        assert_eq!(got, (b"song".to_vec(), true), "the listener has it all");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    /// One ffmpeg serves everybody: who joins late has it from the start, who listens slowly keeps nobody
    /// waiting, and a fault reaches them all.
    #[tokio::test]
    async fn a_transcode_being_made_is_shared() {
        for (end, whole) in [("exit 0", true), ("exit 1", false)] {
            let dir = tempfile::tempdir().unwrap();
            let (making, entry) = (Making::default(), dir.path().join("song.ogg"));
            let budget = Arc::new(disk_cache::Budget::new(dir.path().to_owned(), 64 << 20, "test"));
            let keep = Keep::new(entry.clone(), budget, &making);
            // More than the channel holds, so the first listener falls behind.
            let song =
                script(&format!("head -c 3000000 /dev/zero; read go < '{}'; {end}", dir.path().join("go").display()));
            std::process::Command::new("mkfifo").arg(dir.path().join("go")).status().unwrap();
            let (tx, mut slow) = mpsc::channel(16);
            let running = tokio::spawn(pump(song, None, tx, Some(keep)));

            let (part, grown) = making.join(&entry).expect("it is being made");
            let (tx, mut late) = mpsc::channel(16);
            tokio::spawn(follow(tokio::fs::File::from_std(part), 0, grown, tx));
            let mut got = 0;
            while got < 3_000_000 {
                got += tokio::time::timeout(SOON, late.recv())
                    .await
                    .expect("held up by the slow one")
                    .unwrap()
                    .unwrap()
                    .len();
            }
            std::fs::write(dir.path().join("go"), "\n").unwrap();
            assert_eq!(late.recv().await.is_none(), whole);
            running.await.unwrap();
            assert!(making.join(&entry).is_none(), "off the list");
            assert_eq!(entry.exists(), whole);

            let (mut got, mut fine) = (0, true);
            while let Some(piece) = slow.recv().await {
                match piece {
                    Ok(b) => got += b.len(),
                    Err(_) => fine = false,
                }
            }
            assert_eq!((got, fine), (3_000_000, whole));
        }
    }

    /// A stream that breaks off in the middle must not pass for a whole song, though ffmpeg is content with it.
    #[tokio::test]
    async fn a_transcode_of_a_stream_that_broke_off_is_an_error_and_not_kept() {
        for (last, bytes, whole) in [(None, 8, true), (Some("cut"), 8, false), (None, 9, false)] {
            let dir = tempfile::tempdir().unwrap();
            let mut cmd = Command::new("cat");
            cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
            let (feeds, body) = mpsc::channel(4);
            for half in ["half", "half"] {
                feeds.send(Ok(Bytes::from(half))).await.unwrap();
            }
            if let Some(why) = last {
                feeds.send(Err(std::io::Error::other(why))).await.unwrap();
            }
            drop(feeds);
            let (tx, mut rx) = mpsc::channel(16);
            pump(cmd.spawn().unwrap(), Some(Fed { body, bytes: Some(bytes) }), tx, Some(keep(dir.path()))).await;
            let (mut got, mut fine) = (Vec::new(), true);
            while let Some(piece) = rx.recv().await {
                match piece {
                    Ok(b) => got.extend(b),
                    Err(_) => fine = false,
                }
            }
            assert_eq!((got.as_slice(), fine), (b"halfhalf".as_slice(), whole));
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), usize::from(whole));
        }
    }

    /// Whoever asks again while it is made gets a file, in which they can seek.
    #[tokio::test]
    async fn a_transcode_nearly_done_is_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let t = Transcoder::new("ffmpeg", dir.path().join("cache"), 1 << 20).unwrap();
        let key = SourceKey { path: "song", size: 1, mtime_ms: 1 };
        let p = Profile::new(StreamFormat::Opus, 64);
        assert!(t.under_way(key, p).await.is_none(), "nobody makes it");
        let making = Keep::new(t.cache_path(key, p), Arc::clone(&t.budget), &t.making);
        let got = tokio::time::timeout(SOON, t.at_once().under_way(key, p)).await.unwrap();
        assert!(matches!(got, Some(TranscodeStream::Live(_))), "who reads along waits for nothing");
        drop(making);
        for (sh, whole) in [("printf song; sleep 0.2", true), ("printf so; sleep 0.2; exit 1", false)] {
            let entry = t.cache_path(key, p);
            let keep = Keep::new(entry.clone(), Arc::clone(&t.budget), &t.making);
            let (tx, _rx) = mpsc::channel(16);
            tokio::spawn(pump(script(sh), None, tx, Some(keep)));
            let got = tokio::time::timeout(SOON, t.under_way(key, p)).await.unwrap();
            assert_eq!(matches!(got, Some(TranscodeStream::Cached(_))), whole, "{sh}");
            let _ = std::fs::remove_file(entry);
        }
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
