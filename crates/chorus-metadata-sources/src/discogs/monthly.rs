//! Reads Discogs' monthly file of all releases as it comes, without keeping it: some 11 GB, packed.

use std::io::{self, Write};
use std::time::Duration;

use chorus_domain::retry::{RetryClass, classify_http};
use chorus_metadata::lookup::SourceError;
use chorus_metadata::model::Source;
use chorus_metadata::people::{Album, Found};
use chorus_providers::http::{ProviderError, now};
use flate2::write::GzDecoder;
use reqwest::header::{ETAG, IF_RANGE, RANGE};
use tokio::sync::mpsc;
use tracing::debug;

use super::file::Cutter;
use super::shelf::Shelf;

pub const DEFAULT_URL: &str = "https://data.discogs.com";
/// So many breaks in a row without a byte between them end the reading.
const TRIES: u32 = 8;

/// The place the monthly files are fetched from.
#[derive(Debug, Clone)]
pub struct Monthly {
    http: reqwest::Client,
    url: String,
    patience: Patience,
}

/// What the reading takes for a passing trouble and what for a damaged file.
#[derive(Debug, Clone, Copy)]
pub struct Patience {
    /// The pause after a break, longer with each.
    pub wait: Duration,
    /// A file with fewer releases was cut short or is written in another way.
    pub least: u64,
}

impl Default for Patience {
    /// The real file has some 19 million releases.
    fn default() -> Self {
        Self { wait: Duration::from_secs(5), least: 1_000_000 }
    }
}

impl Monthly {
    pub fn new(url: &str, agent: &str, patience: Patience) -> Result<Self, SourceError> {
        // No limit on the whole answer, which takes a quarter of an hour and more; only on a silence.
        let http = reqwest::Client::builder()
            .user_agent(agent)
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| broken(&e))?;
        Ok(Self { http, url: url.trim_end_matches('/').to_owned(), patience })
    }

    /// The day of the newest file of `year` ("20261201"), if there is one.
    pub async fn newest(&self, year: i32) -> Result<Option<String>, SourceError> {
        let page = format!("{}/?prefix=data/{year}/", self.url);
        let answer = self.http.get(page).send().await.map_err(|e| broken(&e))?;
        let text = good(answer)?.text().await.map_err(|e| broken(&e))?;
        let day = |after: &str| {
            let (day, rest) = after.split_at_checked(8)?;
            (rest.starts_with("_releases.xml.gz") && day.bytes().all(|b| b.is_ascii_digit())).then(|| day.to_owned())
        };
        Ok(text.split("discogs_").skip(1).filter_map(day).max())
    }

    /// Reads the file of `day` for `albums`.
    pub async fn read(&self, day: &str, albums: Vec<Album>) -> Result<Vec<Found>, SourceError> {
        let (send, mut pieces) = mpsc::channel::<Vec<u8>>(16);
        // Unpacking and looking take a whole core: not on the threads that answer people.
        let reader = tokio::task::spawn_blocking(move || {
            let mut unpack = GzDecoder::new(Looking { shelf: Shelf::new(albums), cutter: Cutter::default(), seen: 0 });
            while let Some(piece) = pieces.blocking_recv() {
                unpack.write_all(&piece)?;
            }
            unpack.finish()
        });
        let fetched = self.fetch(day, &send).await;
        drop(send);
        let looked = reader.await.map_err(|e| other(e.to_string()))?;
        // A file that can't be unpacked ends the fetching too: its own reason comes first.
        let looked = looked.map_err(|e| other(format!("the file can't be read: {e}")))?;
        fetched?;
        if looked.seen < self.patience.least {
            return Err(other(format!("the file has only {} releases", looked.seen)));
        }
        Ok(looked.shelf.found())
    }

    /// The bytes of the file, from where it broke off when it breaks off.
    async fn fetch(&self, day: &str, to: &mpsc::Sender<Vec<u8>>) -> Result<(), SourceError> {
        let year = day.get(..4).unwrap_or(day);
        let file = format!("{}/?download=data%2F{year}%2Fdiscogs_{day}_releases.xml.gz", self.url);
        let (mut got, mut same, mut breaks) = (0_u64, None, 0);
        loop {
            let before = got;
            match self.piece(&file, &mut got, &mut same, to).await {
                Ok(()) => return Ok(()),
                Err(e) if e.class == RetryClass::Permanent => return Err(e),
                Err(e) => {
                    breaks = if got > before { 1 } else { breaks + 1 };
                    if breaks > TRIES {
                        return Err(e);
                    }
                    debug!(error = %e, got, "Discogs' file broke off; going on from there");
                    tokio::time::sleep(self.patience.wait * breaks).await;
                }
            }
        }
    }

    async fn piece(
        &self,
        file: &str,
        got: &mut u64,
        same: &mut Option<String>,
        to: &mpsc::Sender<Vec<u8>>,
    ) -> Result<(), SourceError> {
        let mut ask = self.http.get(file);
        if *got > 0 {
            ask = ask.header(RANGE, format!("bytes={got}-"));
            if let Some(tag) = &*same {
                ask = ask.header(IF_RANGE, tag);
            }
        }
        let mut answer = good(ask.send().await.map_err(|e| broken(&e))?)?;
        if *got > 0 && answer.status().as_u16() != 206 {
            return Err(other("the file was replaced while it was read".into()));
        }
        if same.is_none() {
            *same = answer.headers().get(ETAG).and_then(|t| t.to_str().ok()).map(str::to_owned);
        }
        while let Some(piece) = answer.chunk().await.map_err(|e| broken(&e))? {
            *got += piece.len() as u64;
            if to.send(piece.to_vec()).await.is_err() {
                return Err(other("the file can't be read".into()));
            }
        }
        Ok(())
    }
}

/// Takes the unpacked file and looks at each release.
struct Looking {
    shelf: Shelf,
    cutter: Cutter,
    seen: u64,
}

impl Write for Looking {
    fn write(&mut self, piece: &[u8]) -> io::Result<usize> {
        let (albums, seen) = (&mut self.shelf, &mut self.seen);
        self.cutter.read(piece, |release| {
            *seen += 1;
            albums.look(release);
        });
        Ok(piece.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn broken(e: &reqwest::Error) -> SourceError {
    let e = ProviderError::from_transport(e, "Discogs");
    SourceError { origin: Source::Discogs, class: e.class, message: e.message }
}

fn good(answer: reqwest::Response) -> Result<reqwest::Response, SourceError> {
    let status = answer.status().as_u16();
    if answer.status().is_success() {
        return Ok(answer);
    }
    let class = classify_http(status, now(), None);
    Err(SourceError { origin: Source::Discogs, class, message: format!("Discogs answered {status}") })
}

/// Nothing that asking again right away could mend.
fn other(message: String) -> SourceError {
    SourceError { origin: Source::Discogs, class: RetryClass::Permanent, message }
}
