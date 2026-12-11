//! Fetching lyrics from providers (docs/design/LYRICS.md §8): a sweep over recordings the files
//! say nothing about, asking one provider per pass through the [`LyricsLookup`] seam (chorusd
//! wires LRCLIB's client to it; tests a fake). Answers go into the database only: the library
//! is never written.
//!
//! **Gate:** only recordings with no version at all (an instrumental verdict counts) are asked
//! about, so a provider never competes with the owner's files; an answer (found, instrumental,
//! not found) stands for [`ASK_AGAIN_AFTER_MS`]. **Failures** are logged with their class and
//! never stored as answers, except a permanent one (the request itself is wrong, say a title
//! LRCLIB refuses), which is kept as "not found" so it is not re-sent every pass. A rate limit or
//! an auth refusal ends the pass.

use chorus_domain::entity::Recording;
use chorus_domain::id::Id;
use chorus_domain::lyrics::{ASK_AGAIN_AFTER_MS, LookupOutcome, LyricsKind, LyricsSource, Version};
use chorus_domain::retry::RetryClass;
use chorus_domain::time::UnixMs;
use chorus_store::Store;
use tracing::{info, warn};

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

/// One pass: ask `lookup` about up to `limit` recordings.
pub async fn sweep<L: LyricsLookup>(store: &Store, lookup: &L, limit: u32) -> Result<FetchReport> {
    let source = lookup.source();
    let due = store.lyrics_candidates(source, UnixMs(now().0.saturating_sub(ASK_AGAIN_AFTER_MS)), limit).await?;
    let tracks = store.playable_tracks(&due).await?;
    let mut r = FetchReport::default();
    for rec in due {
        let Some(t) = tracks.get(&rec) else { continue };
        let Some(ms) = t.duration_ms.filter(|d| *d > 0) else {
            r.no_duration += 1;
            continue;
        };
        let song = SongFacts {
            artist: t.artist.clone(),
            title: t.title.clone(),
            album: t.album.clone(),
            duration_secs: ms.div_ceil(1000),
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
) -> Result<()> {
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
    .await
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chorus_domain::audio::Codec;
    use chorus_store::testutil::{DIR, file, store};

    use super::*;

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
        let shown =
            crate::Services::new(&store).lyrics().of(arch, chorus_domain::catalog::HiddenRows::Exclude).await.unwrap();
        assert_eq!(shown.len(), 1, "the plain text shares the synced one's slot");
        assert_eq!(shown[0].stored.source, LyricsSource::Lrclib);
        assert_eq!(shown[0].lyrics.sync(), chorus_domain::lyrics::LyricsSync::Line);
    }
}
