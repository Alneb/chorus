//! The stream cache [G-167] (docs/design/DISCOVERY.md §7): every song played from a provider is
//! kept, so playing it again asks nobody. One flat directory of whole files named after their
//! stream, least recently played dropped first; a second one for pinned songs, outside the limit.
//!
//! A song is fetched once, at the provider's speed, into a `.part` file that its listeners read
//! while it grows, however many ask for it at once. A listener who is further on than the file (a
//! seek) is served by the provider directly, and so is one whose file stopped growing. The store knows nothing of this: a stream's
//! content doesn't change under its id, so the file's name is the whole truth.

use std::collections::{HashMap, HashSet};
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use bytes::Bytes;
use chorus_domain::stream::StreamRef;
use chorus_providers::stream::fetch::{ByteRange, FetchError, Opened, RemoteAudio};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::{mpsc, watch};
use tracing::{debug, info, warn};

use crate::disk_cache::{self, Budget, Turns};

/// Bytes a listener may be ahead of the file and still wait for it.
const AHEAD: u64 = 512 * 1024;
/// Read from the file and handed over at once.
const PIECE: u64 = 64 * 1024;
/// Pieces waiting for a slow listener.
const BUFFER: usize = 16;
/// What files are kept as. Anything else is not kept.
const KINDS: [(&str, &str); 4] =
    [("webm", "audio/webm"), ("m4a", "audio/mp4"), ("mp3", "audio/mpeg"), ("ogg", "audio/ogg")];

/// A song that is here whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub path: PathBuf,
    pub content_type: &'static str,
}

#[derive(Debug, Clone)]
pub struct StreamCache {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    dir: PathBuf,
    /// Songs somebody keeps: outside the limit.
    pinned: PathBuf,
    budget: Budget,
    /// The songs being fetched, by entry name.
    filling: Mutex<HashMap<String, Filling>>,
    /// Whose fetch is being begun.
    turns: Turns,
    /// Songs seen to be too large, or of no kind that is kept: they aren't begun again.
    passed: Mutex<HashSet<String>>,
}

/// [`Inner::passed`] is emptied at this many.
const PASSED_MOST: usize = 1000;

/// A song on its way here.
#[derive(Debug, Clone)]
struct Filling {
    part: PathBuf,
    entry: PathBuf,
    total: u64,
    content_type: &'static str,
    progress: watch::Receiver<Progress>,
}

impl Filling {
    /// One that is over, for a song that is here whole.
    fn done(kept: Kept) -> Option<Self> {
        let total = std::fs::metadata(&kept.path).ok()?.len();
        let (_, progress) = watch::channel(Progress { written: total, over: true });
        let Kept { path, content_type } = kept;
        Some(Self { part: path.clone(), entry: path, total, content_type, progress })
    }
}

#[derive(Debug, Clone, Copy)]
struct Progress {
    written: u64,
    /// No more is coming: it is whole, or it broke off.
    over: bool,
}

/// A stream's name on disk, without its ending.
pub(crate) fn name_of(stream: &StreamRef) -> String {
    blake3::hash(stream.to_string().as_bytes()).to_hex()[..32].to_owned()
}

impl StreamCache {
    /// The played songs' cache, without the kept ones (its size, emptying it: the Server page).
    pub fn cache(&self) -> &Budget {
        &self.inner.budget
    }

    /// `limit` bytes; 0 keeps nothing new.
    pub fn new(dir: impl Into<PathBuf>, limit: u64) -> std::io::Result<Self> {
        let dir = dir.into();
        let pinned = dir.join("pinned");
        std::fs::create_dir_all(&pinned)?;
        // What a stopped server left half-fetched.
        for part in std::fs::read_dir(&dir)?.filter_map(Result::ok).map(|e| e.path()) {
            if part.extension().is_some_and(|x| x == "part") {
                let _ = std::fs::remove_file(part);
            }
        }
        let budget = Budget::new(dir.clone(), limit, "stream");
        Ok(Self {
            inner: Arc::new(Inner {
                dir,
                pinned,
                budget,
                filling: Mutex::default(),
                turns: Turns::default(),
                passed: Mutex::default(),
            }),
        })
    }

    /// A new limit, kept at once.
    pub async fn set_limit(&self, bytes: u64) {
        self.passed().clear();
        self.inner.budget.set_limit(bytes).await;
    }

    /// The song, if it is here whole; counts as playing it.
    pub fn kept(&self, stream: &StreamRef) -> Option<Kept> {
        let found = self.holds(stream)?;
        disk_cache::touch(&found.path);
        Some(found)
    }

    /// The song, if it is here whole, for work of our own: nobody played it.
    pub fn holds(&self, stream: &StreamRef) -> Option<Kept> {
        let name = name_of(stream);
        [&self.inner.pinned, &self.inner.dir].into_iter().find_map(|dir| {
            KINDS.iter().find_map(|(ending, content_type)| {
                let path = dir.join(format!("{name}.{ending}"));
                path.is_file().then_some(Kept { path, content_type })
            })
        })
    }

    /// Whether a song that isn't here would be kept if it played.
    pub fn may_keep(&self, stream: &StreamRef) -> bool {
        self.inner.budget.limit() > 0 && !self.passed().contains(&name_of(stream))
    }

    /// How far a song on its way here is: bytes written, of how many. One that is here is whole.
    pub fn fetched(&self, stream: &StreamRef) -> Option<(u64, u64)> {
        let running = self.running().get(&name_of(stream)).map(|f| (f.progress.borrow().written, f.total));
        running.or_else(|| {
            let whole = std::fs::metadata(self.holds(stream)?.path).ok()?.len();
            Some((whole, whole))
        })
    }

    /// Begin to fetch a song, if it is one that is kept and nobody does yet: whether its provider gives it at all is
    /// known then, before anybody was answered.
    pub async fn begin(&self, audio: &RemoteAudio) -> Result<(), FetchError> {
        self.filling(audio).await.map(drop)
    }

    /// Fetch a song to the end, if it is one that is kept.
    pub async fn bring(&self, audio: RemoteAudio) -> Result<Option<Kept>, FetchError> {
        let Some(mut f) = self.filling(&audio).await? else { return Ok(None) };
        // An error means the fetch is gone, which is an end too.
        let _ = f.progress.wait_for(|p| p.over).await;
        Ok(self.kept(&audio.resolved().stream))
    }

    /// `range` of a song, which is kept on the way.
    pub async fn open(&self, audio: RemoteAudio, range: ByteRange) -> Result<Opened, FetchError> {
        let Some(filling) = self.filling(&audio).await? else { return audio.open(range).await };
        let total = filling.total;
        let (start, end) = match range {
            ByteRange::From { start, end } => (start, end.map_or(total, |e| e.saturating_add(1).min(total))),
            ByteRange::Last(n) => (total.saturating_sub(n), total),
        };
        if start >= total {
            return Err(FetchError::PastEnd { total: Some(total) });
        }
        if start > filling.progress.borrow().written.saturating_add(AHEAD) {
            return audio.open(range).await;
        }
        // Renamed while we looked: the whole file.
        let file = match tokio::fs::File::open(&filling.part).await {
            Ok(f) => Ok(f),
            Err(_) => tokio::fs::File::open(&filling.entry).await,
        };
        let Ok(file) = file else { return audio.open(range).await };
        let (tx, body) = mpsc::channel(BUFFER);
        let content_type = filling.content_type;
        tokio::spawn(async move {
            let at = follow(file, filling, (start, end), &tx).await;
            // The file stopped short: the rest from the provider.
            if let Some(at) = at.filter(|at| *at < end) {
                pass_on(audio, ByteRange::From { start: at, end: Some(end - 1) }, &tx).await;
            }
        });
        Ok(Opened { start, end: Some(end), total: Some(total), content_type, body })
    }

    fn running(&self) -> std::sync::MutexGuard<'_, HashMap<String, Filling>> {
        self.inner.filling.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn passed(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.inner.passed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The fetch of this song, begun unless it runs. `None`: it is one that isn't kept.
    async fn filling(&self, audio: &RemoteAudio) -> Result<Option<Filling>, FetchError> {
        let limit = self.inner.budget.limit();
        let name = name_of(&audio.resolved().stream);
        if let Some(f) = self.running().get(&name) {
            return Ok(Some(f.clone()));
        }
        if limit == 0 || self.passed().contains(&name) {
            return Ok(None);
        }
        let _turn = self.inner.turns.take(&name).await;
        // Whoever had the turn before may have begun it, or even be done.
        if let Some(f) = self.running().get(&name) {
            return Ok(Some(f.clone()));
        }
        if let Some(kept) = self.kept(&audio.resolved().stream) {
            return Ok(Filling::done(kept));
        }
        let whole = audio.clone().open(ByteRange::WHOLE).await?;
        let ending = KINDS.iter().find(|(_, t)| *t == whole.content_type).map(|(ending, _)| *ending);
        let (Some(total), Some(ending)) = (whole.total.filter(|t| *t <= limit), ending) else {
            let mut passed = self.passed();
            if passed.len() >= PASSED_MOST {
                passed.clear();
            }
            passed.insert(name);
            return Ok(None);
        };
        let entry = self.inner.dir.join(format!("{name}.{ending}"));
        let (tell, progress) = watch::channel(Progress { written: 0, over: false });
        let filling =
            Filling { part: disk_cache::part_path(&entry), entry, total, content_type: whole.content_type, progress };
        // Made here, so a listener always finds it.
        let Ok(file) = std::fs::File::create(&filling.part)
            .inspect_err(|e| warn!(error = %e, "the stream cache can't be written; the song is only passed on"))
        else {
            return Ok(None);
        };
        self.running().insert(name.clone(), filling.clone());
        let (this, f) = (self.clone(), filling.clone());
        tokio::spawn(async move {
            this.fetch(whole, tokio::fs::File::from_std(file), &f, &tell).await;
            this.running().remove(&name);
            tell.send_modify(|p| p.over = true);
        });
        Ok(Some(filling))
    }

    /// Write the song down as it comes; it becomes an entry when it is whole.
    async fn fetch(&self, mut from: Opened, mut file: tokio::fs::File, f: &Filling, tell: &watch::Sender<Progress>) {
        let mut written = 0;
        while let Some(Ok(piece)) = from.body.recv().await {
            // Flushed, so whoever reads the file sees it.
            if let Err(e) = async { file.write_all(&piece).await.and(file.flush().await) }.await {
                warn!(error = %e, "the stream cache can't be written");
                break;
            }
            written += piece.len() as u64;
            tell.send_modify(|p| p.written = written);
        }
        drop(file);
        if written == f.total && tokio::fs::rename(&f.part, &f.entry).await.is_ok() {
            info!(bytes = written, entry = %f.entry.display(), "song kept in the stream cache");
            self.inner.budget.added(written).await;
        } else {
            debug!(written, total = f.total, "the song did not arrive whole; not kept");
            let _ = tokio::fs::remove_file(&f.part).await;
        }
    }

    /// Keep these songs for good and let go of the others pinned before. Blocking (a few renames, a walk).
    pub fn pin(&self, streams: &[StreamRef]) -> Pinned {
        let wanted: HashSet<String> = streams.iter().map(name_of).collect();
        let is_wanted = |p: &Path| p.file_stem().is_some_and(|s| s.to_str().is_some_and(|s| wanted.contains(s)));
        let moved = |from: &Path, to: &Path, pick: &dyn Fn(&Path) -> bool| {
            let Ok(files) = std::fs::read_dir(from) else { return 0 };
            let files = files.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.is_file() && pick(p));
            files.filter(|p| p.file_name().is_some_and(|n| std::fs::rename(p, to.join(n)).is_ok())).count()
        };
        let Inner { dir, pinned, budget, .. } = &*self.inner;
        let done = Pinned { kept: moved(dir, pinned, &is_wanted), let_go: moved(pinned, dir, &|p| !is_wanted(p)) };
        if done != Pinned::default() {
            budget.recount();
        }
        done
    }
}

/// What [`StreamCache::pin`] moved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pinned {
    pub kept: usize,
    pub let_go: usize,
}

/// Hand over the file from `start` to `end` as it grows. How far it came; `None` when the listener
/// left.
async fn follow(
    mut file: tokio::fs::File,
    mut f: Filling,
    (start, end): (u64, u64),
    to: &mpsc::Sender<std::io::Result<Bytes>>,
) -> Option<u64> {
    let mut at = start;
    if file.seek(SeekFrom::Start(at)).await.is_err() {
        return Some(at);
    }
    loop {
        let now = *f.progress.borrow_and_update();
        while at < now.written.min(end) {
            let most = (now.written.min(end) - at).min(PIECE);
            let mut piece = vec![0; usize::try_from(most).unwrap_or(0)];
            let Ok(n @ 1..) = file.read(&mut piece).await else { return Some(at) };
            piece.truncate(n);
            to.send(Ok(piece.into())).await.ok()?;
            at += n as u64;
        }
        if at >= end || now.over || f.progress.changed().await.is_err() {
            return Some(at);
        }
    }
}

/// The provider's own bytes to a listener who already has an answer.
async fn pass_on(audio: RemoteAudio, range: ByteRange, to: &mpsc::Sender<std::io::Result<Bytes>>) {
    match audio.open(range).await {
        Ok(mut o) => {
            while let Some(piece) = o.body.recv().await {
                if to.send(piece).await.is_err() {
                    return;
                }
            }
        }
        Err(e) => {
            let _ = to.send(Err(e.into())).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(id: &str) -> StreamRef {
        format!("ytmusic:{id}").parse().unwrap()
    }

    #[tokio::test]
    async fn pinned_songs_are_outside_the_limit_until_they_are_let_go() {
        let dir = tempfile::tempdir().unwrap();
        let half = dir.path().join("x.webm.1.1.part");
        std::fs::write(&half, "half").unwrap();
        let c = StreamCache::new(dir.path(), 150).unwrap();
        assert!(!half.exists(), "half a song from before is no use");
        let (loved, other) = (stream("4IJI6soiQhI"), stream("tIOBLlehkpA"));
        for s in [&loved, &other] {
            std::fs::write(dir.path().join(format!("{}.webm", name_of(s))), [0; 100]).unwrap();
        }
        assert_eq!(c.holds(&loved), c.kept(&loved), "the same file, played or not");
        assert_eq!(c.pin(std::slice::from_ref(&loved)), Pinned { kept: 1, let_go: 0 });
        c.set_limit(50).await;
        assert_eq!(c.kept(&other), None, "over the limit");
        assert_eq!(c.kept(&loved).unwrap().content_type, "audio/webm");
        assert_eq!(c.pin(&[]), Pinned { kept: 0, let_go: 1 });
        c.set_limit(50).await;
        assert_eq!(c.kept(&loved), None);
    }

    #[tokio::test]
    async fn songs_let_go_count_towards_the_limit_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let c = StreamCache::new(dir.path(), 250).unwrap();
        let songs = [stream("4IJI6soiQhI"), stream("tIOBLlehkpA")];
        for s in &songs {
            std::fs::write(dir.path().join(format!("{}.webm", name_of(s))), [0; 100]).unwrap();
        }
        c.cache().added(200).await;
        c.pin(&songs);
        for name in ["x.webm", "y.webm"] {
            std::fs::write(dir.path().join(name), [0; 100]).unwrap();
            c.cache().added(100).await;
        }
        assert_eq!(c.cache().usage().await.bytes, 200, "the kept ones no longer count");
        c.pin(&[]);
        assert_eq!(c.cache().usage().await.bytes, 200, "four songs are more than the limit");
        std::fs::write(dir.path().join("z.webm"), [0; 50]).unwrap();
        c.cache().added(50).await;
        assert_eq!(c.cache().usage().await.bytes, 250, "and what is left was counted right");
    }
}
