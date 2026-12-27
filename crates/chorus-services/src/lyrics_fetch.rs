//! Fetching lyrics from providers (docs/design/LYRICS.md §8): a sweep over recordings the files
//! say nothing about, asking one provider per pass through the [`LyricsLookup`] seam (chorusd
//! wires LRCLIB's client to it; tests a fake). Answers go into the database only: the library
//! is never written.
//!
//! **Gate:** only recordings with no synced version and no instrumental verdict are asked about
//! (owner, 2026-12-11: fetch synced lyrics even when the files have plain text; the provider's
//! synced version then ranks first, the file's plain text stays); an answer (found,
//! instrumental, not found) stands for [`ASK_AGAIN_AFTER_MS`].
//!
//! **On demand** ([`lookup_now`]): a client playing a song without synced lyrics asks the server
//! to look now (`POST /api/library/recordings/{id}/lyrics/fetch`), through the same client and
//! the same one-request-a-second pacing as the sweep, with the same gate and the same answers. **Failures** are logged with their class and
//! never stored as answers, except a permanent one (the request itself is wrong, say a title
//! LRCLIB refuses), which is kept as "not found" so it is not re-sent every pass. A rate limit or
//! an auth refusal ends the pass.

use chorus_domain::entity::Recording;
use chorus_domain::id::Id;
use chorus_domain::lyrics::{ASK_AGAIN_AFTER_MS, LookupOutcome, Lyrics, LyricsKind, LyricsSource, LyricsSync, Version};
use chorus_domain::retry::RetryClass;
use chorus_domain::stream::BandcampItemUrl;
use chorus_domain::time::UnixMs;
use chorus_providers::stream::{PageWords, StreamError};
use chorus_store::Store;
use tracing::{debug, info, warn};

use crate::discover::Discover;
use crate::error::Result;
use crate::services::write;

/// Recordings asked about per pass (about a minute at one a second). The next pass continues.
pub const PER_PASS: u32 = 60;

/// The song as the library knows it: what a provider matches on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongFacts {
    pub artist: String,
    pub title: String,
    pub album: String,
    pub duration_secs: u64,
}

/// A provider's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fetched {
    /// Synced (LRC) and/or plain text.
    Lyrics {
        synced: Option<String>,
        plain: Option<String>,
    },
    Instrumental,
    NotFound,
}

/// A failed call: how to treat it, and a short text (no URL, no credential).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookupError {
    pub class: RetryClass,
    pub message: String,
}

/// One lyrics provider, as the sweep needs it.
pub trait LyricsLookup: Send + Sync {
    /// Which source its answers are stored as.
    fn source(&self) -> LyricsSource;
    fn get(&self, song: &SongFacts) -> impl Future<Output = std::result::Result<Fetched, LookupError>> + Send;
}

/// The artist's own words, on the page at Bandcamp a song streams from.
#[derive(Debug)]
pub struct FromPage<'a> {
    pub discover: &'a Discover,
    pub page: BandcampItemUrl,
}

impl LyricsLookup for FromPage<'_> {
    fn source(&self) -> LyricsSource {
        LyricsSource::Bandcamp
    }

    async fn get(&self, _: &SongFacts) -> std::result::Result<Fetched, LookupError> {
        match self.discover.page_words(&self.page).await {
            Ok(PageWords { lyrics: None, .. }) | Err(StreamError::NotFound) => Ok(Fetched::NotFound),
            Ok(PageWords { lyrics, .. }) => Ok(Fetched::Lyrics { synced: None, plain: lyrics }),
            Err(e) => Err(LookupError { class: RetryClass::Transient, message: e.to_string() }),
        }
    }
}

/// What one pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FetchReport {
    pub asked: u32,
    pub found: u32,
    pub instrumental: u32,
    pub not_found: u32,
    pub failed: u32,
    /// Without a duration the provider can't tell takes apart: not asked.
    pub no_duration: u32,
}

/// The versions an answer becomes: synced first, plain beside it (both originals; the plain one
/// shares the synced one's slot and only lands when there is no synced text).
fn versions(f: &Fetched) -> Vec<Version> {
    match f {
        Fetched::Lyrics { synced, plain } => [synced, plain]
            .into_iter()
            .flatten()
            .filter_map(|t| Version::from_text(t, LyricsKind::Original, None))
            .collect(),
        Fetched::Instrumental => {
            Version::from_text("[au: instrumental]", LyricsKind::Original, None).into_iter().collect()
        }
        Fetched::NotFound => Vec::new(),
    }
}

fn now() -> UnixMs {
    UnixMs(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX)),
    )
}

/// What [`lookup_now`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookupNow {
    /// Asked now; the answer is stored (found, instrumental or not found).
    Asked(LookupOutcome),
    /// Not asked: the recording already has a synced version.
    HasSynced,
    /// Not asked: its files say it is instrumental.
    Instrumental,
    /// Not asked: the provider answered within [`ASK_AGAIN_AFTER_MS`]; that answer stands.
    AskedRecently(LookupOutcome),
    /// Not asked: no present copy with a duration to match on.
    NotPlayable,
    /// The provider couldn't answer now (network, rate limit); nothing stored.
    Unavailable(String),
}

/// Ask `lookup` about one recording now, unless the gate says it needn't (the sweep's gate,
/// checked exactly by parsing the versions).
pub async fn lookup_now<L: LyricsLookup>(store: &Store, lookup: &L, rec: Id<Recording>) -> Result<LookupNow> {
    let source = lookup.source();
    for v in store.lyrics_of(rec).await? {
        match chorus_domain::lyrics::parse(&v.body).lyrics {
            Some(Lyrics::Instrumental) => return Ok(LookupNow::Instrumental),
            Some(l) if l.sync() != LyricsSync::None => return Ok(LookupNow::HasSynced),
            _ => {}
        }
    }
    if let Some((outcome, at)) = store.lyrics_lookup(rec, source).await?
        && at.0 >= now().0.saturating_sub(ASK_AGAIN_AFTER_MS)
    {
        return Ok(LookupNow::AskedRecently(outcome));
    }
    let tracks = store.playable_tracks(&[rec]).await?;
    let Some(song) = tracks.get(&rec).and_then(song_facts) else { return Ok(LookupNow::NotPlayable) };
    let outcome = match lookup.get(&song).await {
        Ok(f) => f,
        Err(e) if e.class == RetryClass::Permanent => {
            warn!(source = %source, error = %e.message, "lyrics lookup refused; kept as not found");
            Fetched::NotFound
        }
        Err(e) => {
            if matches!(e.class, RetryClass::RateLimited { .. }) {
                // Every song that plays asks meanwhile; the source said once in the log that it pauses.
                debug!(source = %source, error = %e.message, "on-demand lyrics lookup has to wait");
            } else {
                warn!(source = %source, error = %e.message, "on-demand lyrics lookup failed");
            }
            return Ok(LookupNow::Unavailable(e.message));
        }
    };
    let mut r = FetchReport::default();
    let stored = store_answer(store, rec, source, &outcome, &mut r).await?;
    info!(source = %source, outcome = stored.as_str(), "on-demand lyrics lookup");
    Ok(LookupNow::Asked(stored))
}

/// Whether the song is as it was before it was asked about.
const fn nothing(l: &LookupNow) -> bool {
    matches!(
        l,
        LookupNow::Asked(LookupOutcome::NotFound)
            | LookupNow::AskedRecently(LookupOutcome::NotFound)
            | LookupNow::Unavailable(_)
    )
}

/// As [`lookup_in_turn`], with what the artist wrote themselves between the two, where the song is at Bandcamp.
pub async fn lookup_everywhere<A: LyricsLookup, B: LyricsLookup>(
    store: &Store,
    first: Option<&A>,
    discover: &Discover,
    last: Option<&B>,
    rec: Id<Recording>,
) -> Result<Option<LookupNow>> {
    let Some(page) = store.bandcamp_page_of_song(rec).await? else {
        return lookup_in_turn(store, first, last, rec).await;
    };
    let got = lookup_in_turn(store, first, Some(&FromPage { discover, page }), rec).await?;
    if last.is_none() || !got.as_ref().is_none_or(nothing) {
        return Ok(got);
    }
    let then = lookup_in_turn(store, None::<&A>, last, rec).await?;
    Ok(then.filter(|t| !nothing(t)).or(got))
}

/// As [`lookup_now`] with `first`; `last` is asked when that gave nothing and the song has no words at all. When neither
/// has any, `first`'s answer counts.
pub async fn lookup_in_turn<A: LyricsLookup, B: LyricsLookup>(
    store: &Store,
    first: Option<&A>,
    last: Option<&B>,
    rec: Id<Recording>,
) -> Result<Option<LookupNow>> {
    let got = match first {
        Some(first) => Some(lookup_now(store, first, rec).await?),
        None => None,
    };
    let Some(last) = last.filter(|_| got.as_ref().is_none_or(nothing)) else { return Ok(got) };
    if !store.lyrics_of(rec).await?.is_empty() {
        return Ok(got);
    }
    let then = lookup_now(store, last, rec).await?;
    Ok(if nothing(&then) { got.or(Some(then)) } else { Some(then) })
}

/// What a provider matches on, from a playable track; `None` without a duration (the provider
/// can't tell takes apart).
fn song_facts(t: &chorus_store::TrackRow) -> Option<SongFacts> {
    let ms = t.duration_ms.filter(|d| *d > 0)?;
    Some(SongFacts {
        artist: t.artist.clone(),
        title: t.title.clone(),
        album: t.album.clone(),
        duration_secs: ms.div_ceil(1000),
    })
}

/// One pass: ask `lookup` about up to `limit` recordings.
pub async fn sweep<L: LyricsLookup>(store: &Store, lookup: &L, limit: u32) -> Result<FetchReport> {
    let source = lookup.source();
    let due = store.lyrics_candidates(source, UnixMs(now().0.saturating_sub(ASK_AGAIN_AFTER_MS)), limit).await?;
    let tracks = store.playable_tracks(&due).await?;
    let mut r = FetchReport::default();
    for rec in due {
        let Some(t) = tracks.get(&rec) else { continue };
        let Some(song) = song_facts(t) else {
            r.no_duration += 1;
            continue;
        };
        r.asked += 1;
        let outcome = match lookup.get(&song).await {
            Ok(f) => f,
            Err(e) => match e.class {
                RetryClass::Transient => {
                    warn!(source = %source, error = %e.message, "lyrics lookup failed; asked again next pass");
                    r.failed += 1;
                    continue;
                }
                RetryClass::Permanent => {
                    warn!(source = %source, error = %e.message, "lyrics lookup refused; kept as not found");
                    r.failed += 1;
                    Fetched::NotFound
                }
                RetryClass::RateLimited { .. } | RetryClass::Auth => {
                    warn!(source = %source, error = %e.message, "lyrics lookups stop for this pass");
                    r.failed += 1;
                    break;
                }
            },
        };
        store_answer(store, rec, source, &outcome, &mut r).await?;
    }
    if r.asked > 0 || r.no_duration > 0 {
        info!(
            source = %source,
            asked = r.asked,
            found = r.found,
            instrumental = r.instrumental,
            not_found = r.not_found,
            failed = r.failed,
            no_duration = r.no_duration,
            "lyrics lookup pass"
        );
    }
    Ok(r)
}

async fn store_answer(
    store: &Store,
    rec: Id<Recording>,
    source: LyricsSource,
    f: &Fetched,
    r: &mut FetchReport,
) -> Result<LookupOutcome> {
    let found = versions(f);
    let outcome = match f {
        Fetched::Instrumental => LookupOutcome::Instrumental,
        Fetched::Lyrics { .. } if !found.is_empty() => LookupOutcome::Found,
        Fetched::Lyrics { .. } | Fetched::NotFound => LookupOutcome::NotFound,
    };
    match outcome {
        LookupOutcome::Found => r.found += 1,
        LookupOutcome::Instrumental => r.instrumental += 1,
        LookupOutcome::NotFound => r.not_found += 1,
    }
    write(store, async |tx| {
        if !found.is_empty() {
            tx.replace_fetched_lyrics(rec, source, &found).await?;
        }
        tx.record_lyrics_lookup(rec, source, outcome).await
    })
    .await?;
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chorus_domain::audio::Codec;
    use chorus_store::testutil::{DIR, file, store};

    use super::*;

    /// Has plain words for every song, and counts.
    struct Last(Mutex<u32>);

    impl LyricsLookup for Last {
        fn source(&self) -> LyricsSource {
            LyricsSource::Genius
        }
        fn get(&self, _: &SongFacts) -> impl Future<Output = std::result::Result<Fetched, LookupError>> + Send {
            *self.0.lock().unwrap() += 1;
            std::future::ready(Ok(Fetched::Lyrics { synced: None, plain: Some("Tell me".into()) }))
        }
    }

    #[tokio::test]
    async fn the_last_source_is_asked_only_for_a_song_without_words() {
        let (store, _dir) = store().await;
        for (n, t) in ["Archangel", "Endorphin", "Near Dark", "Busy"].iter().enumerate() {
            let n = u32::try_from(n).unwrap() + 1;
            chorus_store::testutil::add_file(&store, &file(&format!("Sync/a/{n}.opus"), t, n, Codec::Opus)).await;
        }
        let tracks = store.tracks_page(10, 0).await.unwrap();
        let (first, last) = (Fake(Mutex::new(Vec::new())), Last(Mutex::new(0)));
        let ask = async |title: &str| {
            let rec = tracks.iter().find(|t| t.title == title).unwrap().recording;
            lookup_in_turn(&store, Some(&first), Some(&last), rec).await.unwrap().unwrap()
        };
        assert_eq!(ask("Archangel").await, LookupNow::Asked(LookupOutcome::Found));
        assert_eq!(ask("Endorphin").await, LookupNow::Asked(LookupOutcome::Instrumental));
        assert_eq!(*last.0.lock().unwrap(), 0);
        assert_eq!(ask("Near Dark").await, LookupNow::Asked(LookupOutcome::Found));
        assert_eq!(ask("Busy").await, LookupNow::Asked(LookupOutcome::Found), "the first one can't answer now");
        assert_eq!(ask("Near Dark").await, LookupNow::AskedRecently(LookupOutcome::NotFound), "it has words now");
        assert_eq!(*last.0.lock().unwrap(), 2);
    }

    /// Answers by title; records what it was asked.
    struct Fake(Mutex<Vec<SongFacts>>);

    // A fake answers at once; the trait's methods are async for the real client.
    #[allow(clippy::unused_async_trait_impl)]
    impl LyricsLookup for Fake {
        fn source(&self) -> LyricsSource {
            LyricsSource::Lrclib
        }
        async fn get(&self, song: &SongFacts) -> std::result::Result<Fetched, LookupError> {
            self.0.lock().unwrap().push(song.clone());
            Ok(match song.title.as_str() {
                "Archangel" => {
                    Fetched::Lyrics { synced: Some("[00:12.00] Tell me".into()), plain: Some("Tell me".into()) }
                }
                "Endorphin" => Fetched::Instrumental,
                "Busy" => {
                    return Err(LookupError { class: RetryClass::Transient, message: "timeout".into() });
                }
                _ => Fetched::NotFound,
            })
        }
    }

    #[tokio::test]
    async fn a_pass_stores_answers_and_never_asks_twice() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan(DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        for (n, t) in ["Archangel", "Endorphin", "Near Dark", "Busy"].iter().enumerate() {
            let n = u32::try_from(n).unwrap() + 1;
            tx.upsert_local_file(&file(&format!("Sync/a/{n}.opus"), t, n, Codec::Opus), scan).await.unwrap();
        }
        tx.commit().await.unwrap();
        let fake = Fake(Mutex::new(Vec::new()));
        let r = sweep(&store, &fake, 10).await.unwrap();
        assert_eq!((r.asked, r.found, r.instrumental, r.not_found, r.failed), (4, 1, 1, 1, 1));
        let asked = fake.0.lock().unwrap().clone();
        assert_eq!(
            asked[0],
            SongFacts {
                artist: "Burial".into(),
                title: "Archangel".into(),
                album: "Untrue".into(),
                duration_secs: 200
            }
        );

        // Found, instrumental and not-found answers stand; the failed one is asked again.
        fake.0.lock().unwrap().clear();
        let again = sweep(&store, &fake, 10).await.unwrap();
        assert_eq!(again.asked, 1);
        assert_eq!(fake.0.lock().unwrap()[0].title, "Busy");

        let tracks = store.tracks_page(10, 0).await.unwrap();
        let arch = tracks.iter().find(|t| t.title == "Archangel").unwrap().recording;
        let shown = crate::Services::new(&store)
            .lyrics()
            .of(arch, chorus_domain::catalog::HiddenRows::Exclude, None)
            .await
            .unwrap();
        assert_eq!(shown.len(), 1, "the plain text shares the synced one's slot");
        assert_eq!(shown[0].stored.source, LyricsSource::Lrclib);
        assert_eq!(shown[0].lyrics.sync(), chorus_domain::lyrics::LyricsSync::Line);
    }

    /// 2026-12-16: the same 60 songs of unknown length filled every pass; 7,582 were never asked about.
    #[tokio::test]
    async fn songs_of_unknown_length_do_not_fill_the_pass() {
        let (store, _dir) = store().await;
        for (n, title) in ["No Length", "Archangel"].into_iter().enumerate() {
            let mut f = file(&format!("Sync/{n}.opus"), title, u32::try_from(n).unwrap() + 1, Codec::Opus);
            if n == 0 {
                f.duration = None;
            }
            chorus_store::testutil::add_file(&store, &f).await;
        }
        let fake = Fake(Mutex::new(Vec::new()));
        let r = sweep(&store, &fake, 1).await.unwrap();
        assert_eq!((r.asked, r.found, r.no_duration), (1, 1, 0));
    }

    #[tokio::test]
    async fn lookup_now_asks_once_and_then_answers_from_the_store() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan(DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        for (n, t) in ["Archangel", "Near Dark", "Busy"].iter().enumerate() {
            let n = u32::try_from(n).unwrap() + 1;
            tx.upsert_local_file(&file(&format!("Sync/a/{n}.opus"), t, n, Codec::Opus), scan).await.unwrap();
        }
        tx.commit().await.unwrap();
        let tracks = store.tracks_page(10, 0).await.unwrap();
        let rec = |title: &str| tracks.iter().find(|t| t.title == title).unwrap().recording;
        let fake = Fake(Mutex::new(Vec::new()));
        let asked = || fake.0.lock().unwrap().len();

        // Found: stored as synced, so the next call doesn't ask.
        assert_eq!(lookup_now(&store, &fake, rec("Archangel")).await.unwrap(), LookupNow::Asked(LookupOutcome::Found));
        assert_eq!(lookup_now(&store, &fake, rec("Archangel")).await.unwrap(), LookupNow::HasSynced);
        assert_eq!(asked(), 1);

        // Not found: the answer stands for ASK_AGAIN_AFTER_MS.
        let near = rec("Near Dark");
        assert_eq!(lookup_now(&store, &fake, near).await.unwrap(), LookupNow::Asked(LookupOutcome::NotFound));
        assert_eq!(lookup_now(&store, &fake, near).await.unwrap(), LookupNow::AskedRecently(LookupOutcome::NotFound));
        assert_eq!(asked(), 2);

        // A transient failure stores nothing: the next call asks again.
        let busy = rec("Busy");
        assert_eq!(lookup_now(&store, &fake, busy).await.unwrap(), LookupNow::Unavailable("timeout".into()));
        assert!(matches!(lookup_now(&store, &fake, busy).await.unwrap(), LookupNow::Unavailable(_)));
        assert_eq!(asked(), 4);
        assert_eq!(store.lyrics_lookup(busy, LyricsSource::Lrclib).await.unwrap(), None);
    }
}
