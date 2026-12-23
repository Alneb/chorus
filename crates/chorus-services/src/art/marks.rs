//! Which picture each edition shows, as a mark in the cover's address (docs/design/COVER-ART.md §Addresses): when
//! the picture changes the address does, so nobody keeps showing the old one, and an edition without a picture
//! gives no address. Making a mark opens no audio file and no picture. The marks are kept in the database and
//! held in memory, since every list of songs asks for them.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{PoisonError, RwLock};
use std::time::{Duration, UNIX_EPOCH};

use chorus_domain::entity::Release;
use chorus_domain::id::{Id, ReleaseUid};
use chorus_store::{Store, StoreError, ToMark};
use tokio::time::Instant;
use tracing::{debug, warn};

use super::{ArtCache, Source, sources};

/// Every edition is looked at this often: a picture beside the music is changed without a scan.
const ALL_EVERY: Duration = Duration::from_secs(3600);
/// After a change in the library, how long to wait for those that come with it.
const SETTLE: Duration = Duration::from_secs(2);
/// Marks written in one transaction.
const AT_ONCE: usize = 200;

/// What is known of an edition's cover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shows {
    /// Nobody looked yet.
    Unknown,
    /// It has no picture.
    Nothing,
    /// The mark of its picture.
    Picture(Box<str>),
}

/// The marks in memory; an empty one: no picture.
#[derive(Debug, Default)]
pub(super) struct Marks(RwLock<HashMap<ReleaseUid, Box<str>>>);

impl Marks {
    fn put(&self, of: ReleaseUid, mark: &str) {
        self.0.write().unwrap_or_else(PoisonError::into_inner).insert(of, mark.into());
    }
}

impl ArtCache {
    /// What `edition` shows.
    pub fn shows(&self, edition: ReleaseUid) -> Shows {
        match self.marks.0.read().unwrap_or_else(PoisonError::into_inner).get(&edition) {
            None => Shows::Unknown,
            Some(m) if m.is_empty() => Shows::Nothing,
            Some(m) => Shows::Picture(m.clone()),
        }
    }
}

/// The mark of what `album` shows, from the same pictures in the same order as [`super::cover`]; empty: none.
async fn mark_of(store: &Store, art: &ArtCache, album: Id<Release>) -> Result<String, StoreError> {
    let mut all = sources(store, art, album).await?;
    if let Some(of) = store.cover_of_the_song(album).await? {
        all.extend(with_fetched(store, art, of).await?);
    }
    all.extend(fetched(store, album).await?);
    if all.is_empty() {
        for beside in store.editions_beside(album).await? {
            all.extend(with_fetched(store, art, beside).await?);
        }
    }
    let marked = tokio::task::spawn_blocking(move || digest(&all)).await;
    Ok(marked.unwrap_or_else(|e| {
        warn!(error = %e, "marking a cover failed");
        String::new()
    }))
}

async fn with_fetched(store: &Store, art: &ArtCache, album: Id<Release>) -> Result<Vec<Source>, StoreError> {
    let mut all = sources(store, art, album).await?;
    all.extend(fetched(store, album).await?);
    Ok(all)
}

async fn fetched(store: &Store, album: Id<Release>) -> Result<Vec<Source>, StoreError> {
    Ok(store.release_pictures(album).await?.into_iter().map(|p| Source::Fetched(p.hash)).collect())
}

fn digest(all: &[Source]) -> String {
    if all.is_empty() {
        return String::new();
    }
    let mut h = blake3::Hasher::new();
    for source in all {
        match source {
            Source::Embedded { hash, .. } | Source::Fetched(hash) => {
                h.update(hash.as_bytes());
            }
            Source::Sidecar(path) => {
                h.update(path.as_os_str().as_encoded_bytes());
                h.update(&stamp(path));
            }
        }
        h.update(b"\n");
    }
    h.finalize().to_hex()[..12].to_owned()
}

/// A file's size and time, which another picture under its name changes.
fn stamp(path: &Path) -> Vec<u8> {
    let Ok(meta) = std::fs::metadata(path) else { return Vec::new() };
    let time = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).unwrap_or_default();
    [meta.len().to_le_bytes().as_slice(), time.as_millis().to_le_bytes().as_slice()].concat()
}

/// Read the kept marks into memory.
pub async fn load(store: &Store, art: &ArtCache) -> Result<(), StoreError> {
    for m in store.cover_marks().await? {
        if let Some(mark) = m.was {
            art.marks.put(m.uid, &mark);
        }
    }
    Ok(())
}

/// Look at the covers of `editions` again, and say where one is another now. Answers how many.
pub async fn look(store: &Store, art: &ArtCache, editions: Vec<ToMark>) -> Result<usize, StoreError> {
    let mut changed = 0;
    for some in editions.chunks(AT_ONCE) {
        let mut other = Vec::new();
        for of in some {
            let mark = mark_of(store, art, of.release).await?;
            if of.was.as_ref() != Some(&mark) {
                other.push((of, mark));
            }
        }
        if other.is_empty() {
            continue;
        }
        let mut tx = store.write().await?;
        for (of, mark) in &other {
            tx.mark_cover(of, mark).await?;
            // Before the commit: whoever hears of it asks for the address at once.
            art.marks.put(of.uid, mark);
        }
        tx.commit().await?;
        changed += other.len();
    }
    Ok(changed)
}

/// Keep the marks right for as long as the server runs: all of them at the start and every hour, and those of
/// the albums that change as they change.
pub async fn keep(store: Store, art: ArtCache) {
    if let Err(e) = load(&store, &art).await {
        warn!(error = %e, "the marks of the covers can't be read");
    }
    let mut log = store.subscribe();
    let (mut seen, mut all_at) = (None, Instant::now());
    loop {
        let latest = *log.borrow_and_update();
        let every = Instant::now() >= all_at;
        let editions = match seen {
            Some(seen) if !every => store.cover_marks_since(seen).await,
            _ => store.cover_marks().await,
        };
        let looked = match editions {
            Ok(editions) => look(&store, &art, editions).await,
            Err(e) => Err(e),
        };
        match looked {
            Ok(changed) => {
                debug!(changed, every, "covers looked at");
                seen = Some(latest);
                if every {
                    all_at = Instant::now() + ALL_EVERY;
                }
            }
            Err(e) => warn!(error = %e, "covers can't be looked at; trying again after the next change"),
        }
        tokio::select! {
            more = log.changed() => if more.is_err() { return },
            () = tokio::time::sleep(ALL_EVERY) => {}
        }
        tokio::time::sleep(SETTLE).await;
    }
}
