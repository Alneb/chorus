//! One song's bytes into a file: from YouTube where this app gets them by itself, else from the server.
//! Both go on where a cut connection, or the end of the app, left them.

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::time::Duration;

use chorus_domain::id::TrackUid;
use chorus_domain::quality::{Quality, StreamFormat};
use chorus_wire::library::TrackDto;
use reqwest::StatusCode;
use reqwest::header::{CONTENT_RANGE, ETAG};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tracing::{debug, info};

use super::Parts;
use crate::api::{Admission, Failure};
use crate::audio::Hears;
use crate::lookup::Found;
use crate::mirror::MirrorError;

/// No bytes for this long ends an attempt.
const STALL: Duration = Duration::from_secs(30);
/// Attempts in a row that bring a file no further.
const TRIES: u32 = 4;

#[derive(Debug, Error)]
pub(super) enum DownloadError {
    #[error(transparent)]
    Api(#[from] Failure),
    #[error("this device's key may not stream")]
    NoScope,
    #[error("the download stopped early")]
    Cut,
    #[error("{}", disk(.0))]
    Disk(#[from] std::io::Error),
    #[error(transparent)]
    Mirror(#[from] MirrorError),
}

impl DownloadError {
    /// Beside the song that was given up, for a person.
    pub(super) fn why(&self) -> String {
        match self {
            Self::Api(Failure::Status { status: StatusCode::NOT_FOUND | StatusCode::GONE, .. }) => {
                "the server no longer has this song's file".to_owned()
            }
            Self::Api(Failure::Status { message, .. }) if !message.is_empty() => {
                format!("the server won't send it: {message}")
            }
            Self::NoScope => "this device may not play music: sign in again".to_owned(),
            _ => self.to_string(),
        }
    }
}

fn disk(e: &std::io::Error) -> String {
    match e.kind() {
        ErrorKind::StorageFull => "there is no room left on this device".to_owned(),
        _ => format!("can't write the file: {e}"),
    }
}

/// A streamed song from YouTube into its part, when this app can get it by itself and `quality` takes it as it
/// is (the server would send the same bytes). `None`: ask the server.
pub(super) async fn from_youtube(parts: &Parts, t: &TrackDto, quality: Quality) -> Option<u64> {
    let as_it_is = match quality.target() {
        None => true,
        Some((format, kbps)) => format == StreamFormat::Opus && kbps >= StreamFormat::Opus.default_kbps(),
    };
    let found = parts.look_ups.find_as_it_is(&parts.api, t.id, t.streamed.filter(|_| as_it_is)?).await?;
    let Hears(tell) = parts.look_ups.hears(t.id);
    match write_whole(parts, t.id, &found).await {
        Ok(bytes) => {
            tell(true);
            Some(bytes)
        }
        Err(e) => {
            // A full disk says nothing about YouTube.
            if matches!(e, DownloadError::Cut) {
                tell(false);
            }
            info!(track = %t.id, error = %e, "offline: YouTube broke off; asking the server for the song");
            None
        }
    }
}

async fn write_whole(parts: &Parts, t: TrackUid, found: &Found) -> Result<u64, DownloadError> {
    let of = Identity { tag: Some(format!("youtube {}", found.bytes)), total: Some(found.bytes) };
    let (mut file, mut got) = match Begun::earlier(parts, t) {
        Some(Begun { file: Some(file), got, of: Some(was) }) if was == of => (file, got),
        _ => (begin(parts, t, &of)?, 0),
    };
    let mut fruitless = 0;
    while got < found.bytes {
        let before = got;
        if let Some(mut resp) = parts.look_ups.open(found, got).await {
            drain(&mut resp, &mut file, &mut got).await?;
        }
        fruitless = if got > before { 0 } else { fruitless + 1 };
        if fruitless >= TRIES || got > found.bytes {
            return Err(DownloadError::Cut);
        }
    }
    file.sync_all()?;
    Ok(got)
}

/// What tells one version of a file from another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Identity {
    /// Its `ETag`.
    tag: Option<String>,
    /// Its whole length.
    total: Option<u64>,
}

impl Identity {
    fn of(resp: &reqwest::Response, resumed: bool) -> Self {
        let tag = resp.headers().get(ETAG).and_then(|v| v.to_str().ok()).map(str::to_owned);
        Self { tag, total: if resumed { range_total(resp) } else { resp.content_length() } }
    }
}

/// A new file for `track`, noted as the beginning of `of`. One of unknown length can't be gone on with later: a
/// transcode still being made.
fn begin(parts: &Parts, track: TrackUid, of: &Identity) -> std::io::Result<File> {
    let note = parts.files.of_part(track);
    // Emptied before the note changes: should the app end between the two, no older bytes pass for these.
    let file = File::create(parts.files.part(track))?;
    if of.total.is_some() {
        std::fs::write(note, serde_json::to_vec(of)?)?;
    } else {
        remove(&note)?;
    }
    Ok(file)
}

/// What is here of a song being fetched, and of which bytes it is the beginning.
#[derive(Default)]
struct Begun {
    file: Option<File>,
    got: u64,
    of: Option<Identity>,
}

impl Begun {
    /// What an earlier run left of `track`.
    fn earlier(parts: &Parts, track: TrackUid) -> Option<Self> {
        let of: Identity = serde_json::from_slice(&std::fs::read(parts.files.of_part(track)).ok()?).ok()?;
        let file = OpenOptions::new().append(true).open(parts.files.part(track)).ok()?;
        let got = file.metadata().ok()?.len();
        (got > 0 && of.total.is_some_and(|t| got < t)).then_some(Self { file: Some(file), got, of: Some(of) })
    }

    /// Where an answer of `now` is written. `None`: ask again from the start, because it is the middle (`resumed`)
    /// of other bytes than those here.
    fn take(
        &mut self,
        parts: &Parts,
        track: TrackUid,
        now: Identity,
        resumed: bool,
    ) -> std::io::Result<Option<&mut Self>> {
        if self.got > 0 && (!resumed || self.of.as_ref() != Some(&now)) {
            *self = Self::default();
            if resumed {
                return Ok(None);
            }
        }
        if self.file.is_none() {
            self.file = Some(begin(parts, track, &now)?);
        }
        self.of = Some(now);
        Ok(Some(self))
    }

    /// Write what `resp` still sends. `true`: the song is whole; it has the promised length (a transcode may
    /// promise none).
    async fn fill(&mut self, resp: &mut reqwest::Response) -> std::io::Result<bool> {
        let Some(file) = &mut self.file else { return Ok(false) };
        let total = self.of.as_ref().and_then(|o| o.total);
        let whole = drain(resp, file, &mut self.got).await? && self.got > 0 && total.is_none_or(|t| t == self.got);
        if whole {
            file.sync_all()?;
        }
        Ok(whole)
    }
}

/// Delete `path`, if it is there.
pub(super) fn remove(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The whole body of `url` into the song's part, going on after a cut connection, or a restart, when the server
/// still serves the same bytes (same `ETag`, or same total length without one).
pub(super) async fn from_server(parts: &Parts, url: &str, track: TrackUid) -> Result<u64, DownloadError> {
    let mut begun = Begun::earlier(parts, track).unwrap_or_default();
    let mut fruitless = 0;
    while fruitless < TRIES {
        let before = begun.got;
        fruitless += 1;
        let mut resp = match parts.api.open_signed(url, before).await {
            Ok(r) => r,
            // It has no byte there: another, shorter file by now.
            Err(Failure::Status { status: StatusCode::RANGE_NOT_SATISFIABLE, .. }) if before > 0 => {
                begun = Begun::default();
                continue;
            }
            Err(e) if fruitless < TRIES && e.admission() == Admission::Retry && before > 0 => continue,
            Err(e) => return Err(e.into()),
        };
        let resumed = resp.status() == StatusCode::PARTIAL_CONTENT;
        let now = Identity::of(&resp, resumed);
        let Some(into) = begun.take(parts, track, now, resumed)? else { continue };
        if into.fill(&mut resp).await? {
            return Ok(into.got);
        }
        // One that began anew is no further, however much it brought: it would begin anew forever.
        if resumed && into.got > before {
            fruitless = 0;
        }
        debug!(fruitless, got = into.got, "offline: a download was cut; continuing");
    }
    Err(DownloadError::Cut)
}

/// Write what `resp` still sends, counting it in `got`. `false`: it was cut or stalled.
async fn drain(resp: &mut reqwest::Response, file: &mut File, got: &mut u64) -> std::io::Result<bool> {
    while let Ok(Ok(chunk)) = tokio::time::timeout(STALL, resp.chunk()).await {
        let Some(chunk) = chunk else { return Ok(true) };
        file.write_all(&chunk)?;
        *got += chunk.len() as u64;
    }
    Ok(false)
}

/// `Content-Range: bytes 10-999/1000` → 1000.
fn range_total(resp: &reqwest::Response) -> Option<u64> {
    resp.headers().get(CONTENT_RANGE)?.to_str().ok()?.rsplit_once('/')?.1.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    const SONG: &[u8] = b"OggS: every byte of this song has its place in it";

    /// Serves [`SONG`] with ranges, five bytes an answer and none behind `wall`; the ranges asked for are noted.
    async fn server(wall: Arc<AtomicU64>, asked: Arc<Mutex<Vec<u64>>>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buffer = [0; 4096];
                let n = socket.read(&mut buffer).await.unwrap();
                let head = String::from_utf8_lossy(&buffer[..n]).to_lowercase();
                let from = head.split("range: bytes=").nth(1).and_then(|r| r.split('-').next()?.parse().ok());
                asked.lock().unwrap().push(from.unwrap_or(0));
                let (start, whole) = (usize::try_from(from.unwrap_or(0)).unwrap(), SONG.len());
                if start >= whole {
                    let none = "HTTP/1.1 416 Range Not Satisfiable\r\nconnection: close\r\ncontent-length: 0\r\n\r\n";
                    socket.write_all(none.as_bytes()).await.unwrap();
                    continue;
                }
                let status = match from {
                    Some(f) => format!("206 Partial Content\r\ncontent-range: bytes {f}-{}/{whole}", whole - 1),
                    None => "200 OK".to_owned(),
                };
                let wall = usize::try_from(wall.load(Ordering::SeqCst)).unwrap();
                let sent = wall.saturating_sub(start).min(5);
                let head = format!(
                    "HTTP/1.1 {status}\r\netag: \"one\"\r\nconnection: close\r\ncontent-length: {}\r\n\r\n",
                    whole - start
                );
                socket.write_all(head.as_bytes()).await.unwrap();
                socket.write_all(&SONG[start..start + sent]).await.unwrap();
            }
        });
        url
    }

    #[test]
    fn a_song_given_up_says_why_in_words() {
        let status = |status, message: &str| {
            DownloadError::Api(Failure::Status { status, message: message.to_owned(), retry_after: None }).why()
        };
        assert_eq!(status(StatusCode::NOT_FOUND, "track not found"), "the server no longer has this song's file");
        assert_eq!(status(StatusCode::BAD_REQUEST, "no such quality"), "the server won't send it: no such quality");
        assert!(!DownloadError::NoScope.why().contains("key"));
    }

    #[tokio::test]
    async fn a_song_cut_off_goes_on_where_it_stopped_after_a_restart() {
        let (wall, asked) = (Arc::new(AtomicU64::new(20)), Arc::new(Mutex::new(Vec::new())));
        let url = server(wall.clone(), asked.clone()).await;
        let dir = tempfile::tempdir().unwrap();
        let parts = || Parts::of_test(dir.path(), &url);
        let song = TrackUid::from_u128(1);
        let first = from_server(&parts().await, "/stream", song).await;
        assert!(matches!(first, Err(DownloadError::Cut)), "{first:?}");
        assert_eq!(*asked.lock().unwrap(), [0, 5, 10, 15, 20, 20, 20, 20], "given up once nothing more comes");

        // Cut five more times, and whole: each answer brought something.
        asked.lock().unwrap().clear();
        wall.store(SONG.len() as u64, Ordering::SeqCst);
        let again = parts().await;
        assert_eq!(from_server(&again, "/stream", song).await.unwrap(), SONG.len() as u64);
        assert_eq!(*asked.lock().unwrap(), [20, 25, 30, 35, 40, 45], "what was here isn't asked for again");
        assert_eq!(std::fs::read(again.files.part(song)).unwrap(), SONG);

        // Another file by now (a new master): from its start.
        std::fs::write(again.files.part(song), b"other").unwrap();
        std::fs::write(again.files.of_part(song), format!(r#"{{"tag":"\"old\"","total":{}}}"#, SONG.len())).unwrap();
        assert_eq!(from_server(&again, "/stream", song).await.unwrap(), SONG.len() as u64);
        assert_eq!(std::fs::read(again.files.part(song)).unwrap(), SONG);

        // Another one that is shorter than what is here of the old.
        std::fs::write(again.files.part(song), [0; 90]).unwrap();
        std::fs::write(again.files.of_part(song), r#"{"tag":"\"old\"","total":100}"#).unwrap();
        assert_eq!(from_server(&again, "/stream", song).await.unwrap(), SONG.len() as u64);
        assert_eq!(std::fs::read(again.files.part(song)).unwrap(), SONG);
    }
}
