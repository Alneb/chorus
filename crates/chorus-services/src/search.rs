//! Search: the in-memory index (chorus-search) over the store's library, kept current.
//!
//! **Start-up.** chorusd serves before the first index exists; a search arriving before the
//! first build finishes waits for it.
//!
//! **Freshness.** The index is a snapshot tagged with the library generation it was built from
//! ([`Store::library_generation`]). A background task rebuilds it when the generation moves. It
//! wakes on the store's in-process change notifier and also polls every [`POLL`], because
//! `chorusd scan` may run as a separate process that the notifier cannot see. Rebuilds are
//! debounced ([`SETTLE`]), so a scan writing thousands of files rebuilds a handful of times, not
//! once per file. Queries never wait for a rebuild: they read whichever snapshot is live, which is
//! at most a few seconds stale.
//!
//! **Empty queries** (no searchable words) are lists, not searches: Subsonic clients sync the
//! whole library with `search3?query=""`. They come from the store in its browse order.
//!
//! Design and measurements: docs/design/SEARCH.md.

use std::sync::Arc;
use std::time::{Duration, Instant};

use chorus_search::{Index, Page, SearchIndex, Weights};
use chorus_store::{AlbumOrder, AlbumRow, ArtistRow, Editions, LyricsHit, Reached, Store, TrackRow};
use tokio::sync::watch;
use tracing::{error, info, warn};

/// Songs shown for a line of their lyrics.
const LYRICS: usize = 10;
/// The same, before those of other libraries are taken out.
const LYRICS_LOOKED_AT: usize = 100;
/// Matches looked at in one go where some may be of other libraries.
const FEWEST: usize = 64;
const MOST: usize = 4096;

/// How often the generation is polled when nothing in this process wrote.
const POLL: Duration = Duration::from_secs(5);
/// How long the library must stay quiet before a rebuild starts (a running scan keeps writing).
const SETTLE: Duration = Duration::from_millis(500);
/// The longest a busy library may go without a rebuild: a long scan still shows progress.
const MAX_STALE: Duration = Duration::from_secs(10);
/// Rebuilds start at least this far apart, and twice as far after each one that another followed at
/// once, up to [`FAR_APART`]: background lookups change an artist every second for hours, and each
/// change rebuilt the whole index (3,600 times in two days on the live server, 2026-12-16). After a
/// quiet while the next change is in the index at once.
const APART: Duration = Duration::from_secs(10);
const FAR_APART: Duration = Duration::from_secs(80);

/// How far apart the next rebuilds are, `since` the last one.
fn apart(now: Duration, since: Duration) -> Duration {
    if since > now * 2 { APART } else { (now * 2).min(FAR_APART) }
}

/// One built index and the library generation it reflects.
struct Snapshot {
    generation: i64,
    index: SearchIndex,
}

impl Snapshot {
    /// No documents, and a generation below any real one (so a refresh always rebuilds).
    fn empty() -> Self {
        Self { generation: i64::MIN, index: SearchIndex::empty() }
    }

    const fn of(&self, kind: Kind) -> &Index {
        match kind {
            Kind::Artists => &self.index.artists,
            Kind::Albums => &self.index.albums,
            Kind::Tracks => &self.index.tracks,
        }
    }
}

/// The search service. Cheap to clone; all clones share one index.
#[derive(Clone)]
pub struct Search {
    store: Store,
    /// The live snapshot; `None` until the first build finishes (searches wait for it).
    current: Arc<watch::Sender<Option<Arc<Snapshot>>>>,
    weights: Weights,
}

impl std::fmt::Debug for Search {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = self.current.borrow().clone();
        f.debug_struct("Search").field("generation", &s.map(|s| s.generation)).finish_non_exhaustive()
    }
}

/// Which list a search runs over.
#[derive(Debug, Clone, Copy)]
enum Kind {
    Artists,
    Albums,
    Tracks,
}

impl From<Kind> for Reached {
    fn from(k: Kind) -> Self {
        match k {
            Kind::Artists => Self::Artist,
            Kind::Albums => Self::Release,
            Kind::Tracks => Self::Track,
        }
    }
}

impl Search {
    fn with(store: Store, first: Option<Snapshot>) -> Self {
        let (tx, _) = watch::channel(first.map(Arc::new));
        Self { store, current: Arc::new(tx), weights: Weights::default() }
    }

    /// Start serving at once and build the first index in the background (about a second at
    /// 100k tracks, which would otherwise be most of the cold start). Searches that arrive
    /// before it finishes wait for it; nothing else does. The same task then keeps the index
    /// current; it ends when the store's notifier closes.
    pub fn start(store: Store) -> Self {
        let search = Self::with(store, None);
        tokio::spawn(search.clone().keep_current());
        search
    }

    /// An index built once, before returning, and never refreshed (tests, tools).
    pub async fn once(store: Store) -> chorus_store::Result<Self> {
        let first = build(&store, Weights::default()).await?;
        Ok(Self::with(store, Some(first)))
    }

    /// An empty index with no refresher (tests that never search). Its generation is below any
    /// real one, so a [`Self::refresh`] always rebuilds.
    pub fn empty(store: Store) -> Self {
        Self::with(store, Some(Snapshot::empty()))
    }

    /// The live snapshot, waiting for the first build if it hasn't finished.
    async fn snapshot(&self) -> Arc<Snapshot> {
        let mut rx = self.current.subscribe();
        // The sender lives in `self`, so the channel cannot close while we wait.
        let snap = rx.wait_for(Option::is_some).await.ok().and_then(|s| s.clone());
        snap.unwrap_or_else(|| Arc::new(Snapshot::empty()))
    }

    /// Rebuild now if the library moved since the live snapshot (or none exists yet). Returns
    /// whether it rebuilt.
    pub async fn refresh(&self) -> chorus_store::Result<bool> {
        let generation = self.store.library_generation().await?;
        let live = self.current.borrow().as_ref().map(|s| s.generation);
        if live == Some(generation) {
            return Ok(false);
        }
        let next = build(&self.store, self.weights).await?;
        self.current.send_replace(Some(Arc::new(next)));
        Ok(true)
    }

    async fn keep_current(self) {
        let mut changes = self.store.subscribe();
        if let Err(e) = self.refresh().await {
            // Searches must not wait forever: answer empty until a rebuild succeeds.
            error!(error = %e, "first search index build failed; searching answers empty until a rebuild succeeds");
            self.current.send_replace(Some(Arc::new(Snapshot::empty())));
        }
        let mut built = None::<Instant>;
        let mut gap = APART;
        loop {
            // Wait for a sign of change: a local write, or the poll interval for other processes.
            tokio::select! {
                r = changes.changed() => if r.is_err() { return },
                () = tokio::time::sleep(POLL) => {}
            }
            // Let a burst of writes settle, but never wait more than MAX_STALE in all.
            let began = Instant::now();
            while began.elapsed() < MAX_STALE {
                match tokio::time::timeout(SETTLE, changes.changed()).await {
                    Err(_) => break,      // quiet for SETTLE
                    Ok(Err(_)) => return, // store closed
                    Ok(Ok(())) => {}      // still writing: wait again
                }
            }
            if let Some(at) = built {
                tokio::time::sleep(gap.saturating_sub(at.elapsed())).await;
            }
            match self.refresh().await {
                Ok(true) => {
                    gap = built.map_or(APART, |at| apart(gap, at.elapsed()));
                    built = Some(Instant::now());
                }
                Ok(false) => {}
                Err(e) => warn!(error = %e, "search index rebuild failed; keeping the previous one"),
            }
        }
    }

    /// Ranked ids for a query, or `None` when the query has no words (then it is a list).
    async fn ranked(&self, kind: Kind, query: &str, limit: u32, offset: u32) -> chorus_store::Result<Option<Vec<i64>>> {
        let snap = self.snapshot().await;
        let (offset, limit) = (offset as usize, limit as usize);
        if chorus_store::current_library().is_some() {
            return self.ranked_here(&snap, kind, query, limit, offset).await;
        }
        let idx = snap.of(kind);
        let Some(found) = idx.search(query, offset, limit) else { return Ok(None) };
        // Mistakes are looked past only when nothing of any kind is written so: beside right answers, guesses are noise.
        if found.total > 0 || snap.index.finds(query) {
            return Ok(Some(found.ids));
        }
        Ok(idx.guess(query, offset, limit).map(|p| p.ids))
    }

    /// [`Self::ranked`] for somebody kept to a library [G-041]: one index has them all, and what whoever is asking
    /// isn't told of is passed over.
    async fn ranked_here(
        &self,
        snap: &Snapshot,
        kind: Kind,
        query: &str,
        limit: usize,
        offset: usize,
    ) -> chorus_store::Result<Option<Vec<i64>>> {
        let idx = snap.of(kind);
        let written = |from, n| idx.search(query, from, n);
        let Some(ids) = self.told(kind, written, limit, offset).await? else { return Ok(None) };
        if !ids.is_empty() || offset > 0 || self.written_here(snap, query).await? {
            return Ok(Some(ids));
        }
        self.told(kind, |from, n| idx.guess(query, from, n), limit, offset).await
    }

    /// Whether anything of any kind that whoever is asking is told of has every word of the query as it is typed.
    async fn written_here(&self, snap: &Snapshot, query: &str) -> chorus_store::Result<bool> {
        for kind in [Kind::Artists, Kind::Albums, Kind::Tracks] {
            let found = self.told(kind, |from, n| snap.of(kind).search(query, from, n), 1, 0).await?;
            if found.is_some_and(|ids| !ids.is_empty()) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// `limit` of what `page` gives, after `offset`, counting only what whoever is asking is told of.
    async fn told(
        &self,
        kind: Kind,
        page: impl Fn(usize, usize) -> Option<Page>,
        limit: usize,
        offset: usize,
    ) -> chorus_store::Result<Option<Vec<i64>>> {
        let wanted = offset.saturating_add(limit);
        let (mut told, mut from, mut n) = (Vec::new(), 0, wanted.clamp(FEWEST, MOST));
        loop {
            let Some(found) = page(from, n) else { return Ok(None) };
            let got = found.ids.len();
            told.extend(self.store.told_of(kind.into(), found.ids).await?);
            from += got;
            if told.len() >= wanted || got < n {
                break;
            }
            n = (n * 4).min(MOST);
        }
        Ok(Some(told.into_iter().skip(offset).take(limit).collect()))
    }

    /// Artists matching a query, best first; with no words, every artist by name.
    pub async fn artists(&self, query: &str, limit: u32, offset: u32) -> chorus_store::Result<Vec<ArtistRow>> {
        match self.ranked(Kind::Artists, query, limit, offset).await? {
            Some(ids) => self.store.artist_rows(&ids).await,
            None => self.store.artists_page(limit, offset).await,
        }
    }

    /// Albums matching a query (name or credited artist), best first; with no words, by name.
    pub async fn albums(&self, query: &str, limit: u32, offset: u32) -> chorus_store::Result<Vec<AlbumRow>> {
        match self.ranked(Kind::Albums, query, limit, offset).await? {
            Some(ids) => self.store.album_rows(&ids).await,
            None => self.store.albums(AlbumOrder::AlphabeticalByName, Editions::Every, offset, limit).await,
        }
    }

    /// [`Self::albums`], each album once whatever its editions: what our own apps show.
    pub async fn albums_once(&self, query: &str, limit: u32) -> chorus_store::Result<Vec<AlbumRow>> {
        match self.ranked(Kind::Albums, query, limit.saturating_mul(2), 0).await? {
            Some(ids) => {
                let mut once = self.store.one_edition_each(&ids).await?;
                once.truncate(limit as usize);
                self.store.album_rows(&once).await
            }
            None => self.store.albums(AlbumOrder::AlphabeticalByName, Editions::Front, 0, limit).await,
        }
    }

    /// Whether nothing is written as `query` is typed, so that what is found are guesses.
    pub async fn guesses(&self, query: &str) -> chorus_store::Result<bool> {
        let snap = self.snapshot().await;
        Ok(!if chorus_store::current_library().is_some() {
            self.written_here(&snap, query).await?
        } else {
            snap.index.finds(query)
        })
    }

    /// Songs with the query's words in their lyrics.
    pub async fn lyrics(&self, query: &str) -> chorus_store::Result<Vec<LyricsHit>> {
        if chorus_store::current_library().is_none() {
            return self.store.tracks_by_lyrics(query, LYRICS).await;
        }
        let mut hits = self.store.tracks_by_lyrics(query, LYRICS_LOOKED_AT).await?;
        let ids = hits.iter().map(|h| h.track.id.raw()).collect();
        let told = self.store.told_of(Reached::Track, ids).await?;
        hits.retain(|h| told.contains(&h.track.id.raw()));
        hits.truncate(LYRICS);
        Ok(hits)
    }

    /// Tracks matching a query (title, artist or album), best first; with no words, by id.
    pub async fn tracks(&self, query: &str, limit: u32, offset: u32) -> chorus_store::Result<Vec<TrackRow>> {
        match self.ranked(Kind::Tracks, query, limit, offset).await? {
            Some(ids) => self.store.rows_to_play(&ids).await,
            None => self.store.tracks_page(limit, offset).await,
        }
    }

    /// [`Self::tracks`], a song of several editions of an album once: what our own apps show.
    pub async fn tracks_once(&self, query: &str, limit: u32) -> chorus_store::Result<Vec<TrackRow>> {
        let Some(ids) = self.ranked(Kind::Tracks, query, limit.saturating_mul(2), 0).await? else {
            return self.store.tracks_page(limit, 0).await;
        };
        let mut once = self.store.one_place_each(&ids).await?;
        once.truncate(limit as usize);
        self.store.rows_to_play(&once).await
    }
}

/// Read the library and build its index. The generation is read *first*: a write landing during
/// the read makes the snapshot look older than it is, so the next check rebuilds again rather
/// than missing the write.
async fn build(store: &Store, weights: Weights) -> chorus_store::Result<Snapshot> {
    let started = Instant::now();
    let generation = store.library_generation().await?;
    let lib = store.search_library().await?;
    let read_ms = started.elapsed().as_millis();
    let index = tokio::task::spawn_blocking(move || SearchIndex::build(&lib, weights, chorus_readings::romanise))
        .await
        .unwrap_or_else(|e| std::panic::resume_unwind(e.into_panic()));
    info!(
        generation,
        artists = index.artists.len(),
        albums = index.albums.len(),
        tracks = index.tracks.len(),
        read_ms,
        total_ms = started.elapsed().as_millis(),
        "search index built"
    );
    Ok(Snapshot { generation, index })
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::path::LibPath;
    use chorus_domain::time::{DurationMs, UnixMs};
    use chorus_store::{EditionFacts, NewLocalFile, StoreOptions, TagArtist, TagFacts};

    use super::*;

    fn file(path: &str, title: &str) -> NewLocalFile {
        let a = vec![TagArtist { name: "Years & Years".into(), join: String::new(), mbid: None }];
        NewLocalFile {
            path: LibPath::existing(path).unwrap(),
            codec: Codec::Flac,
            size: 1000,
            mtime: UnixMs(1),
            duration: Some(DurationMs(200_000)),
            bitrate_kbps: None,
            sample_rate: None,
            channels: None,
            has_lrc: false,
            raw_tags: None,
            tags: TagFacts {
                title: title.into(),
                artists: a.clone(),
                album: "Communion".into(),
                album_artists: a,
                disc: None,
                track: Some(1),
                edition: EditionFacts::default(),
                recording_mbid: None,
                release_mbid: None,
                isrcs: Vec::new(),
                people: Vec::new(),
                genres: Vec::new(),
            },
            explicit: false,
        }
    }

    #[test]
    fn rebuilds_of_a_busy_library_grow_apart_and_a_quiet_one_is_prompt_again() {
        let s = Duration::from_secs;
        assert_eq!(apart(s(10), s(11)), s(20));
        assert_eq!(apart(s(40), s(41)), FAR_APART);
        assert_eq!(apart(FAR_APART, s(81)), FAR_APART);
        assert_eq!(apart(FAR_APART, s(600)), APART);
    }

    #[tokio::test]
    async fn searches_rank_and_empty_queries_list() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("c.db"), &StoreOptions::default()).await.unwrap();
        let search = Search::once(store.clone()).await.unwrap();
        assert_eq!(search.tracks("anything", 10, 0).await.unwrap(), [], "empty library");

        chorus_store::testutil::seed_lib(&store, dir.path()).await;
        let scan = store.begin_scan(chorus_store::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.upsert_local_file(&file("a/1.flac", "King"), scan).await.unwrap();
        tx.commit().await.unwrap();

        assert_eq!(search.tracks("king", 10, 0).await.unwrap(), [], "not rebuilt yet");
        assert!(search.refresh().await.unwrap(), "the library moved");
        assert!(!search.refresh().await.unwrap(), "and now it has not");
        assert_eq!(search.tracks("king", 10, 0).await.unwrap()[0].title, "King");
        assert_eq!(search.albums("years", 10, 0).await.unwrap()[0].name, "Communion", "via the credit");
        assert_eq!(search.tracks("", 10, 0).await.unwrap().len(), 1, "no words: a list");
        assert_eq!(search.artists("!!", 10, 0).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_guest_without_an_album_is_found_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("c.db"), &StoreOptions::default()).await.unwrap();
        chorus_store::testutil::seed_lib(&store, dir.path()).await;
        let scan = store.begin_scan(chorus_store::testutil::DIR).await.unwrap();
        let mut with_guest = file("a/1.flac", "King");
        with_guest.tags.artists[0].join = " feat. ".into();
        with_guest.tags.artists.push(TagArtist { name: "Marlow Finch".into(), join: String::new(), mbid: None });
        let mut tx = store.write().await.unwrap();
        tx.upsert_local_file(&with_guest, scan).await.unwrap();
        tx.commit().await.unwrap();

        let search = Search::once(store).await.unwrap();
        search.refresh().await.unwrap();
        let found = search.artists("marlow", 10, 0).await.unwrap();
        assert_eq!(found.iter().map(|a| (a.name.as_str(), a.album_count)).collect::<Vec<_>>(), [("Marlow Finch", 0)]);
        assert_eq!(search.artists("", 10, 0).await.unwrap().len(), 1, "the list by name keeps to those with an album");
    }
}
