//! Periodic upkeep that serves no request, once at start and then hourly:
//! expired browser sessions are deleted, and playlist entries without a recording are matched
//! again (a scan or a merge may have brought their song), and pictures kept in heavier formats become
//! WebP. The artists' own pictures are read from their folders. Streamed songs without a picture get
//! their provider's. Guesses that have their song go, and streamed songs nobody kept. Changes too old for any client to catch up from
//! are dropped from the log. A failed pass is logged and tried next time.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use chorus_domain::settings::ServerSettings;
use chorus_domain::time::UnixMs;
use chorus_services::art::ArtCache;
use chorus_services::background::Job;
use chorus_services::discover::Discover;
use chorus_services::playlist_files::erase::erase_accounts;
use chorus_services::playlist_files::sync::{Tried, rematch_unmatched};
use chorus_services::scans::Scans;
use chorus_services::transcode::Transcoder;
use chorus_store::Store;
use tokio::sync::{Mutex, watch};
use tracing::{debug, info};

const EVERY: Duration = Duration::from_secs(3600);

/// What one pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Swept {
    pub sessions: u64,
    pub entries_matched: u32,
    /// Songs found at YouTube or SoundCloud whose title and artist were swapped.
    pub renamed: u32,
    /// Guesses for texts and playlist entries that have their song by now, deleted.
    pub guesses: u64,
    /// Streamed songs nobody kept, deleted.
    pub streams: u64,
    /// Old rows of the change log deleted.
    pub changes: u64,
}

/// A client away for longer than this copies the library again instead of catching up.
const CHANGES_KEPT_FOR: Duration = Duration::from_secs(60 * 24 * 3600);
/// But this many of the newest changes always stay.
const CHANGES_KEPT: i64 = 50_000;

/// How long a guess stays once its text or entry has its song.
const GUESSES_KEPT_FOR: Duration = Duration::from_secs(14 * 24 * 3600);

/// How long a streamed song stays that nobody played, loved, listed or kept (the owner's choice, 2026-12-24).
const STREAMS_KEPT_FOR: Duration = Duration::from_secs(30 * 24 * 3600);

/// One pass.
pub async fn pass(store: &Store, tried: &mut Tried) -> anyhow::Result<Swept> {
    let mut tx = store.write().await?;
    let sessions = tx.purge_sessions().await?;
    tx.commit().await?;
    let entries_matched = rematch_unmatched(store, tried).await?;
    let named = store.name_nameless_artists().await?;
    if named > 0 {
        info!(artists = named, "housekeeping: artists got the name their songs print");
    }
    let spelt = store.spell_main_names().await?;
    if spelt > 0 {
        info!(artists = spelt, "housekeeping: artists got MusicBrainz's spelling of their name");
    }
    let renamed = chorus_services::upload_names::repair(store).await?;
    let guesses = store.drop_spent_guesses(GUESSES_KEPT_FOR).await?;
    let streams = store.drop_unkept(STREAMS_KEPT_FOR).await?;
    let changes = store.compact_changes(CHANGES_KEPT_FOR, CHANGES_KEPT).await?;
    store.forget_written(CHANGES_KEPT_FOR).await?;
    Ok(Swept { sessions, entries_matched, renamed, guesses, streams, changes })
}

async fn lighten(art: &ArtCache) {
    let (pictures, bytes) = art.lighten().await;
    if pictures > 0 {
        info!(pictures, saved_mb = bytes / 1_000_000, "housekeeping: kept pictures made lighter");
    }
}

pub fn job(store: Store, art: ArtCache, discover: Discover) -> Job {
    let tried = Arc::new(Mutex::new(Tried::default()));
    Job::new("housekeeping", EVERY, move || {
        let (store, art, discover, tried) = (store.clone(), art.clone(), discover.clone(), tried.clone());
        async move {
            match pass(&store, &mut *tried.lock().await).await? {
                s if s == Swept::default() => debug!("housekeeping: nothing to do"),
                s => info!(
                    sessions = s.sessions,
                    entries = s.entries_matched,
                    renamed = s.renamed,
                    guesses = s.guesses,
                    streams = s.streams,
                    changes = s.changes,
                    "housekeeping: sessions purged, playlist entries matched, swapped names put right, used guesses, streamed songs nobody kept and old changes dropped"
                ),
            }
            lighten(&art).await;
            chorus_services::art::portraits::beside(&store, &art).await?;
            let pictured = chorus_services::discover::cover::fill(&store, &art).await?;
            if pictured > 0 {
                info!(pictured, "housekeeping: streamed songs without a picture got their provider's");
            }
            let faces = chorus_services::discover::portraits::fill(&store, &art, &discover).await?;
            if faces > 0 {
                info!(faces, "housekeeping: artists without a picture got the one their page has");
            }
            Ok(false)
        }
    })
}

/// Erase the accounts deleted 30 days ago, once a day. It removes files, so it is never cut off.
pub fn erasing(store: Store) -> Job {
    Job::new("deleted accounts", Duration::from_secs(24 * 3600), move || {
        let store = store.clone();
        async move {
            erase_accounts(&store, chorus_services::scrobble::now()).await?;
            Ok(false)
        }
    })
    .when_due()
    .whole()
}

/// How long an entry of a person's own journal stays once it can't be undone any more.
const MARKS_KEPT_FOR: Duration = Duration::from_secs(365 * 24 * 3600);

/// Drop the old entries of people's own journals that nothing can be undone with, once a day [G-042].
pub fn journals(store: Store) -> Job {
    Job::new("old journal entries", Duration::from_secs(24 * 3600), move || {
        let store = store.clone();
        async move {
            let dropped = store.drop_spent_marks(MARKS_KEPT_FOR).await?;
            if dropped > 0 {
                info!(dropped, "old entries of people's own journals dropped");
            }
            Ok(false)
        }
    })
    .when_due()
}

/// The transcode and art caches' limits, in bytes.
fn cache_limits(s: &ServerSettings) -> (u64, u64) {
    let bytes = |mib: u32| u64::from(mib) * 1024 * 1024;
    (bytes(s.transcode_cache_mib), bytes(s.art_cache_mib))
}

/// The transcode and art caches, each a directory with a budget the settings give and may change.
pub fn open_caches(
    ffmpeg: PathBuf,
    transcode: &Path,
    art: &Path,
    settings: watch::Receiver<ServerSettings>,
) -> anyhow::Result<(Transcoder, ArtCache)> {
    let (songs, covers) = cache_limits(&settings.borrow());
    let transcoder = Transcoder::new(ffmpeg, transcode, songs)
        .with_context(|| format!("preparing the transcode cache {}", transcode.display()))?;
    let art_cache = ArtCache::new(art, covers).with_context(|| format!("preparing the art cache {}", art.display()))?;
    tokio::spawn(keep_cache_limits(transcoder.clone(), art_cache.clone(), settings));
    Ok((transcoder, art_cache))
}

/// Give both caches their new limit when an admin changes it, for as long as the server runs.
async fn keep_cache_limits(transcoder: Transcoder, art: ArtCache, mut settings: watch::Receiver<ServerSettings>) {
    while settings.changed().await.is_ok() {
        let (songs, covers) = cache_limits(&settings.borrow_and_update());
        for (cache, limit) in [(transcoder.cache(), songs), (art.cache(), covers)] {
            if cache.limit() != limit {
                cache.set_limit(limit).await;
            }
        }
    }
}

/// Store how the outside services answered, every two minutes: a restart loses no more than that.
pub fn uptime(store: Store) -> Job {
    Job::new("how the outside services answer", Duration::from_secs(120), move || {
        let store = store.clone();
        async move {
            let counted = chorus_services::health::take_hours();
            let now = chorus_services::scrobble::now();
            chorus_services::Services::new(&store).uptime().keep(counted, now).await?;
            Ok(false)
        }
    })
}

/// How often it is looked whether a scan is due.
const LOOK: Duration = Duration::from_secs(600);

/// Scan the library by itself, `scan_every_hours` after the last scan, whatever started that one.
pub fn scanning(store: Store, scans: Scans, settings: watch::Receiver<ServerSettings>) -> Job {
    Job::new("scheduled scan", LOOK, move || {
        let (store, scans, hours) = (store.clone(), scans.clone(), settings.borrow().scan_every_hours);
        async move {
            if hours == 0 {
                return Ok(false);
            }
            let last = store.last_scan().await?.map(|s| s.started_at);
            if scan_due(hours, last, chorus_services::scrobble::now()) && scans.start().is_ok() {
                info!(hours, "scanning the library: its time has come");
            }
            Ok(false)
        }
    })
}

/// Whether `hours` went by since the last scan began. One that failed counts: it isn't tried over and over.
fn scan_due(hours: u32, last: Option<UnixMs>, now: UnixMs) -> bool {
    last.is_none_or(|last| now.0.saturating_sub(last.0) >= i64::from(hours) * 3_600_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scan_is_due_its_hours_after_the_last() {
        let at = |minutes: i64| UnixMs(minutes * 60_000);
        assert!(scan_due(6, None, at(0)), "never scanned");
        assert!(!scan_due(6, Some(at(0)), at(359)) && scan_due(6, Some(at(0)), at(360)));
        assert!(!scan_due(6, Some(at(500)), at(0)), "a clock set back is no reason");
    }

    #[tokio::test]
    async fn a_cache_shrinks_when_its_setting_does() {
        let dir = tempfile::tempdir().unwrap();
        let transcoder = Transcoder::new("ffmpeg", dir.path().join("t"), 10 << 20).unwrap();
        let art = ArtCache::new(dir.path().join("a"), 512 << 20).unwrap();
        std::fs::write(dir.path().join("t/old.opus"), vec![0; 2 << 20]).unwrap();
        let settings = watch::Sender::new(ServerSettings::default());
        let keeping = tokio::spawn(keep_cache_limits(transcoder.clone(), art.clone(), settings.subscribe()));
        tokio::task::yield_now().await;
        settings.send_modify(|s| s.transcode_cache_mib = 1);
        drop(settings);
        keeping.await.unwrap();
        assert_eq!((transcoder.cache().limit(), art.cache().limit()), (1 << 20, 512 << 20));
        assert!(!dir.path().join("t/old.opus").exists(), "what is over the new limit goes at once");
    }
}
