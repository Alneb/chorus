//! Searching the stream providers (DISCOVERY.md §9, phase 2 of the merged search; B5 adds the
//! library and catalogue phase, clustering and the ranking rules).
//!
//! Every provider runs at once, each in its own task, and the answer is assembled at the
//! deadline. Rules:
//! * a provider never fails the search: a failure, an open breaker or lateness is reported per
//!   provider ([`SearchStatus`]);
//! * a late provider keeps running; when it answers, its rows go into the answer cache, so the
//!   same search a moment later shows them;
//! * the rows come in the owner's provider order (YouTube Music, SoundCloud, Bandcamp, YouTube),
//!   each provider's own order kept. Ranking across providers is B5's.

use std::time::{Duration, Instant};

use chorus_domain::stream::ProviderId;
use chorus_domain::time::UnixMs;
use chorus_providers::stream::{Kinds, RemoteHit, SearchQuery, StreamError};
use tokio::sync::oneshot;
use tracing::{debug, info};

use super::Discover;
use super::cache::Key;
use crate::error::{Result, ServiceError};

/// How long a search waits for the providers (§9: results stream in until 1.5 s).
pub const DEFAULT_DEADLINE: Duration = Duration::from_millis(1500);
/// The longest a caller may ask to wait (a cold extractor start takes a few seconds).
pub const MAX_DEADLINE: Duration = Duration::from_secs(10);

/// How one provider did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchStatus {
    Ok {
        took: Duration,
        cached: bool,
    },
    /// Still running at the deadline.
    Late,
    /// Its breaker is open.
    Paused {
        until: UnixMs,
        reason: String,
    },
    Failed {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderOutcome {
    pub provider: ProviderId,
    pub status: SearchStatus,
    pub hits: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchAnswer {
    pub query: String,
    pub hits: Vec<RemoteHit>,
    pub providers: Vec<ProviderOutcome>,
}

type Pending = oneshot::Receiver<(std::result::Result<Vec<RemoteHit>, StreamError>, Duration)>;

/// A provider's search once started: answered from the cache already, or still running.
enum Started {
    Cached(Vec<RemoteHit>),
    Running(Pending),
}

/// Resolve the first song row in the background: the provider keeps its URL until shortly
/// before it expires, and a play that starts meanwhile joins this resolve instead of starting
/// its own. Only the top one: each resolve costs YouTube three requests and a JS challenge.
fn pre_resolve(p: &std::sync::Arc<dyn chorus_providers::stream::StreamProvider>, hits: &[RemoteHit]) {
    use chorus_domain::stream::{RemoteRef, TrackKind};
    let Some(stream) = hits.iter().find_map(|h| match &h.target {
        RemoteRef::Track { stream, kind: TrackKind::Song } => Some(stream.clone()),
        _ => None,
    }) else {
        return;
    };
    let p = p.clone();
    tokio::spawn(async move {
        let t = Instant::now();
        let out = p.resolve(&stream).await;
        debug!(provider = %p.id(), took_ms = t.elapsed().as_millis(), ok = out.is_ok(), "top hit pre-resolved");
    });
}

impl Discover {
    /// Search every provider for `text`, waiting at most `deadline` (clamped to
    /// [`MAX_DEADLINE`]). `limit` rows per provider and kind.
    pub async fn search(&self, text: &str, kinds: Kinds, limit: u8, deadline: Duration) -> Result<SearchAnswer> {
        let q = SearchQuery::new(text, limit).ok_or_else(|| ServiceError::Refused("the query is empty".into()))?;
        let until = Instant::now() + deadline.min(MAX_DEADLINE);
        // Start everything first, so the providers run in parallel.
        let mut started: Vec<(ProviderId, Started)> = Vec::new();
        for p in &self.inner.providers {
            let key = Key::new(p.id(), &q, kinds);
            if let Some(hits) = self.inner.cache.get(&key) {
                started.push((p.id(), Started::Cached(hits)));
                continue;
            }
            let (tx, rx) = oneshot::channel();
            let id = p.id();
            let (p, q, me) = (p.clone(), q.clone(), self.clone());
            tokio::spawn(async move {
                let t = Instant::now();
                let out = p.search(&q, kinds).await;
                if let Ok(hits) = &out {
                    me.inner.cache.put(key, hits.clone());
                    if me.pre_resolve() {
                        pre_resolve(&p, hits);
                    }
                }
                let took = t.elapsed();
                debug!(provider = %p.id(), took_ms = took.as_millis(), ok = out.is_ok(), "provider search answered");
                let _ = tx.send((out, took)); // the search may have moved on: the cache has it
            });
            started.push((id, Started::Running(rx)));
        }
        let mut hits = Vec::new();
        let mut providers = Vec::with_capacity(started.len());
        for (provider, s) in started {
            let (status, rows) = match s {
                Started::Cached(rows) => (SearchStatus::Ok { took: Duration::ZERO, cached: true }, rows),
                Started::Running(rx) => match tokio::time::timeout_at(until.into(), rx).await {
                    Ok(Ok((Ok(rows), took))) => (SearchStatus::Ok { took, cached: false }, rows),
                    Ok(Ok((Err(StreamError::CircuitOpen(_, until)), _))) => {
                        (SearchStatus::Paused { until, reason: "paused after repeated failures".into() }, Vec::new())
                    }
                    Ok(Ok((Err(e), _))) => (SearchStatus::Failed { reason: e.to_string() }, Vec::new()),
                    Ok(Err(_)) => (SearchStatus::Failed { reason: "the search task ended".into() }, Vec::new()),
                    Err(_) => (SearchStatus::Late, Vec::new()),
                },
            };
            providers.push(ProviderOutcome { provider, status, hits: rows.len() });
            hits.extend(rows);
        }
        info!(
            query_chars = q.text().chars().count(),
            hits = hits.len(),
            late = providers.iter().filter(|p| p.status == SearchStatus::Late).count(),
            "discover search"
        );
        Ok(SearchAnswer { query: q.text().to_owned(), hits, providers })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chorus_domain::stream::{AlbumRef, ArtistRef, RemoteRef, StreamRef, TrackKind, VideoId};
    use chorus_domain::title::RecordingVersion;
    use chorus_providers::stream::{
        BoxFuture, ProviderHealth, ProviderState, RemoteAlbum, RemoteArtist, Resolved, StreamProvider,
    };

    use super::*;

    /// A provider that answers one row after `delay`, or fails.
    #[derive(Debug)]
    struct Fake {
        id: ProviderId,
        delay: Duration,
        fail: bool,
        resolved: std::sync::atomic::AtomicUsize,
    }

    fn hit(id: ProviderId) -> RemoteHit {
        let v = VideoId::parse("4IJI6soiQhI").unwrap();
        let stream = if id == ProviderId::YouTube { StreamRef::YouTube(v) } else { StreamRef::YtMusic(v) };
        RemoteHit {
            target: RemoteRef::Track { stream, kind: TrackKind::Song },
            title: "Karma Police".into(),
            artists: vec!["Radiohead".into()],
            album: None,
            duration_ms: Some(264_000),
            year: None,
            thumbnail: None,
            explicit: false,
            version: RecordingVersion::Original,
            album_type: None,
            plays: None,
        }
    }

    impl StreamProvider for Fake {
        fn id(&self) -> ProviderId {
            self.id
        }
        fn search<'a>(
            &'a self,
            _: &'a SearchQuery,
            _: Kinds,
        ) -> BoxFuture<'a, std::result::Result<Vec<RemoteHit>, StreamError>> {
            Box::pin(async move {
                tokio::time::sleep(self.delay).await;
                if self.fail { Err(StreamError::Unavailable(self.id, "down".into())) } else { Ok(vec![hit(self.id)]) }
            })
        }
        fn resolve<'a>(&'a self, _: &'a StreamRef) -> BoxFuture<'a, std::result::Result<Resolved, StreamError>> {
            self.resolved.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async { Err(StreamError::NotFound) })
        }
        fn album<'a>(&'a self, _: &'a AlbumRef) -> BoxFuture<'a, std::result::Result<RemoteAlbum, StreamError>> {
            Box::pin(async { Err(StreamError::NotFound) })
        }
        fn artist<'a>(&'a self, _: &'a ArtistRef) -> BoxFuture<'a, std::result::Result<RemoteArtist, StreamError>> {
            Box::pin(async { Err(StreamError::NotFound) })
        }
        fn health(&self) -> BoxFuture<'_, ProviderHealth> {
            Box::pin(async { ProviderHealth { provider: self.id, state: ProviderState::Ok, extractor: None } })
        }
    }

    #[tokio::test]
    async fn late_and_failed_providers_never_fail_the_search_and_late_answers_are_kept() {
        let ms = Duration::from_millis;
        let d = Discover::new(
            vec![
                Arc::new(Fake {
                    id: ProviderId::YouTube,
                    delay: ms(400),
                    fail: false,
                    resolved: std::sync::atomic::AtomicUsize::default(),
                }),
                Arc::new(Fake {
                    id: ProviderId::YtMusic,
                    delay: ms(10),
                    fail: false,
                    resolved: std::sync::atomic::AtomicUsize::default(),
                }),
                Arc::new(Fake {
                    id: ProviderId::SoundCloud,
                    delay: ms(10),
                    fail: true,
                    resolved: std::sync::atomic::AtomicUsize::default(),
                }),
            ],
            None,
        );
        let a = d.search("karma police", Kinds::ALL, 5, ms(150)).await.unwrap();
        // The owner's order, whatever the answer order.
        let order: Vec<_> = a.providers.iter().map(|p| p.provider).collect();
        assert_eq!(order, [ProviderId::YtMusic, ProviderId::SoundCloud, ProviderId::YouTube]);
        assert!(matches!(a.providers[0].status, SearchStatus::Ok { cached: false, .. }));
        assert!(matches!(a.providers[1].status, SearchStatus::Failed { .. }));
        assert_eq!(a.providers[2].status, SearchStatus::Late);
        assert_eq!(a.hits.len(), 1);
        // The late provider finishes in the background; the same search now has its rows.
        tokio::time::sleep(ms(400)).await;
        let a = d.search("Karma Police", Kinds::ALL, 5, ms(150)).await.unwrap();
        assert!(matches!(a.providers[2].status, SearchStatus::Ok { cached: true, .. }));
        assert_eq!(a.hits.len(), 2);
        assert!(matches!(d.search("  ", Kinds::ALL, 5, ms(10)).await, Err(ServiceError::Refused(_))));
    }

    #[tokio::test]
    async fn the_top_song_is_pre_resolved_when_asked() {
        let ms = Duration::from_millis;
        let fake = Arc::new(Fake {
            id: ProviderId::YtMusic,
            delay: ms(1),
            fail: false,
            resolved: std::sync::atomic::AtomicUsize::default(),
        });
        let d = Discover::new(vec![fake.clone()], None);
        d.search("karma police", Kinds::ALL, 5, ms(200)).await.unwrap();
        tokio::time::sleep(ms(20)).await;
        assert_eq!(fake.resolved.load(std::sync::atomic::Ordering::SeqCst), 0, "off by default");
        d.set_pre_resolve(true);
        d.search("teardrop", Kinds::ALL, 5, ms(200)).await.unwrap();
        tokio::time::sleep(ms(20)).await;
        assert_eq!(fake.resolved.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_dead_provider_is_paused_by_its_breaker_and_the_others_keep_answering() {
        use chorus_providers::stream::guard::Guarded;
        let ms = Duration::from_millis;
        let fake = |id, fail| Fake { id, delay: ms(1), fail, resolved: std::sync::atomic::AtomicUsize::default() };
        let d = Discover::new(
            vec![
                Arc::new(Guarded::new(fake(ProviderId::YtMusic, false))),
                Arc::new(Guarded::new(fake(ProviderId::SoundCloud, true))),
                Arc::new(Guarded::new(fake(ProviderId::Bandcamp, false))),
            ],
            None,
        );
        // Different queries, so no answer comes from the cache.
        for q in ["a", "b", "c"] {
            let a = d.search(q, Kinds::ALL, 5, ms(500)).await.unwrap();
            assert!(matches!(a.providers[1].status, SearchStatus::Failed { .. }), "{q}: {:?}", a.providers[1]);
        }
        let a = d.search("d", Kinds::ALL, 5, ms(500)).await.unwrap();
        assert!(matches!(a.providers[1].status, SearchStatus::Paused { .. }), "{:?}", a.providers[1]);
        assert!(matches!(a.providers[0].status, SearchStatus::Ok { .. }));
        assert!(matches!(a.providers[2].status, SearchStatus::Ok { .. }));
        assert_eq!(a.hits.len(), 2);
    }
}
