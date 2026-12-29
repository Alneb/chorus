//! Searching the stream providers (DISCOVERY.md §9). What a person asked for is then shown each
//! thing once ([`super::once`]).
//!
//! Every provider runs at once, each in its own task, and the answer is assembled at the
//! deadline. Rules:
//! * a provider never fails the search: a failure, an open breaker or lateness is reported per
//!   provider ([`SearchStatus`]);
//! * a late provider keeps running; when it answers, its rows go into the answer cache, so the
//!   same search a moment later shows them; asked again before that, it waits for the same answer;
//! * who shows rows as they come says how many answers they have ([`Wait::answered`]), and gets the next one as
//!   soon as it is there;
//! * the rows come in the owner's provider order (YouTube Music, Bandcamp, YouTube, SoundCloud),
//!   each provider's own order kept.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use chorus_domain::concert::is_concert_of;
use chorus_domain::provider::ProviderRef;
use chorus_domain::stream::{ProviderId, RemoteRef, StreamRef, is_link};
use chorus_domain::time::{DurationMs, UnixMs};
use chorus_providers::stream::budget::{self, Who};
use chorus_providers::stream::{Kinds, RemoteHit, SearchQuery, StreamError, StreamProvider, Tongue};
use futures_util::StreamExt as _;
use futures_util::stream::FuturesUnordered;
use tokio::sync::oneshot;
use tracing::{debug, info};

use super::Discover;
use super::cache::Key;
use super::identify::{Identified, NotFound};
use crate::error::{Result, ServiceError};

/// How long a search waits for the providers (§9: results stream in until 1.5 s).
pub const DEFAULT_DEADLINE: Duration = Duration::from_millis(1500);
/// The longest a caller may ask to wait (a cold extractor start takes a few seconds).
pub const MAX_DEADLINE: Duration = Duration::from_secs(10);

/// Several answers that come together are one: a list that grows twice in a blink only moves under the finger.
const TOGETHER: Duration = Duration::from_millis(80);

/// How long a search waits.
#[derive(Debug, Clone, Copy)]
pub struct Wait {
    pub at_most: Duration,
    /// No longer than until more providers than this have answered. `None`: for all of them.
    pub answered: Option<usize>,
}

impl From<Duration> for Wait {
    fn from(at_most: Duration) -> Self {
        Self { at_most, answered: None }
    }
}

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

type Answer = (std::result::Result<Vec<RemoteHit>, StreamError>, Duration);

/// How a provider that gave no rows did, in words for a person.
fn stopped(e: &StreamError) -> SearchStatus {
    let reason = e.said();
    match *e {
        StreamError::CircuitOpen(_, until, _) => SearchStatus::Paused { until, reason },
        _ => SearchStatus::Failed { reason },
    }
}
type Pending = oneshot::Receiver<Answer>;

/// The providers that gave no answer when a person asked them last, and why.
#[derive(Debug, Default)]
pub(super) struct Silent(Mutex<BTreeMap<ProviderId, (Instant, StreamError)>>);

impl Silent {
    /// A failure older than this says nothing about the answer at hand: longer than a search waits.
    const NEWS: Duration = Duration::from_secs(30);

    /// How a person's question to `provider` went. "Not found" is an answer.
    pub(super) fn heard(&self, provider: ProviderId, failure: Option<&StreamError>) {
        let silent =
            |e: &&StreamError| e.trips_breaker() || matches!(e, StreamError::CircuitOpen(..) | StreamError::Busy(..));
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match failure.filter(silent) {
            Some(e) => drop(all.insert(provider, (Instant::now(), e.clone()))),
            None => drop(all.remove(&provider)),
        }
    }

    fn why(&self) -> Option<String> {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.values().find(|(at, _)| at.elapsed() < Self::NEWS).map(|(_, e)| e.said())
    }
}

/// One question to one provider. Who asks is part of it: one that somebody waits for may be let through
/// where chorus's own isn't.
type Question = (Key, Who);

/// The questions under way, with those who wait for each.
#[derive(Debug, Default)]
pub(super) struct Asked(Mutex<HashMap<Question, Vec<oneshot::Sender<Answer>>>>);

impl Asked {
    fn now(&self) -> MutexGuard<'_, HashMap<Question, Vec<oneshot::Sender<Answer>>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A question under way: over when this is dropped, whatever became of the task.
struct UnderWay {
    of: Discover,
    question: Question,
    /// Told already: the same question may be under way anew, and that one is not ours to end.
    answered: bool,
}

impl UnderWay {
    fn answer(mut self, answer: &Answer) {
        let waiting = self.of.inner.asked.now().remove(&self.question).unwrap_or_default();
        self.answered = true;
        for tx in waiting {
            let _ = tx.send(answer.clone()); // its search may have moved on: the cache has it
        }
    }
}

impl Drop for UnderWay {
    fn drop(&mut self) {
        if !self.answered {
            self.of.inner.asked.now().remove(&self.question);
        }
    }
}

/// A provider's search once started: answered from the cache already, or still running.
enum Started {
    Cached(Vec<RemoteHit>),
    Running(Pending),
}

fn query(text: &str, limit: u8) -> Result<SearchQuery> {
    SearchQuery::new(text, limit).ok_or_else(|| ServiceError::Refused("the query is empty".into()))
}

/// What was typed into the search.
enum Asks<'a> {
    Words,
    Page(RemoteRef),
    /// A Spotify song's id: no service here, but the catalogue file tells which song it is.
    SpotifySong(&'a str),
}

fn asks(text: &str) -> Result<Asks<'_>> {
    if !is_link(text) {
        return Ok(Asks::Words);
    }
    if let Some(id) = ProviderRef::spotify_track(text) {
        return Ok(Asks::SpotifySong(id));
    }
    RemoteRef::from_url(text).map(Asks::Page).ok_or_else(|| {
        ServiceError::Refused(
            "chorus can’t read this link. It knows songs, albums and artists of YouTube Music and Bandcamp, videos \
             of YouTube and songs of Spotify."
                .into(),
        )
    })
}

impl Discover {
    /// Search every provider for `text`, waiting at most `deadline` (clamped to
    /// [`MAX_DEADLINE`]). `limit` rows per provider and kind. A link is asked for at the provider it leads to.
    pub async fn search(
        &self,
        text: &str,
        kinds: Kinds,
        limit: u8,
        deadline: impl Into<Wait> + Send,
    ) -> Result<SearchAnswer> {
        let deadline = deadline.into();
        match asks(text)? {
            Asks::Words => self.search_at(|_| true, text, kinds, limit, deadline).await,
            Asks::Page(at) => self.search_at(|p| p == at.provider(), text.trim(), kinds, limit, deadline).await,
            Asks::SpotifySong(id) => {
                let found = self.spotify_song(id, limit, deadline.at_most).await?;
                let hits = if kinds.tracks { found.hits } else { Vec::new() };
                Ok(SearchAnswer { query: text.trim().to_owned(), hits, ..found })
            }
        }
    }

    /// The song the address `link` leads to. YouTube Music has every video of YouTube, and is asked for one when
    /// YouTube isn't.
    pub(crate) async fn song_at(&self, link: &str) -> Result<Identified> {
        // An address of a service that isn't asked, or of an album: nothing to find, now or later.
        let Some(RemoteRef::Track { stream, .. }) = RemoteRef::from_url(link) else {
            return Ok(Identified::NotFound(NotFound::NoName));
        };
        let mut found = self.asked_at(link).await?;
        if let (Identified::NotFound(NotFound::NoProvider), StreamRef::YouTube(video)) = (&found, &stream) {
            found = self.asked_at(&format!("https://music.youtube.com/watch?v={}", video.as_str())).await?;
        }
        Ok(found)
    }

    async fn asked_at(&self, link: &str) -> Result<Identified> {
        let answer = self.search(link, Kinds::TRACKS, 1, MAX_DEADLINE).await?;
        if let Some(hit) = answer.hits.into_iter().next() {
            return Ok(Identified::Sure(Box::new(hit)));
        }
        let answered = answer.providers.iter().any(|p| matches!(p.status, SearchStatus::Ok { .. }));
        Ok(Identified::NotFound(if answered { NotFound::NoResult } else { NotFound::NoProvider }))
    }

    /// The whole concerts of `artist` that YouTube has, as it ranks them; none when its search is off [G-476].
    pub async fn concerts_of(&self, artist: &str) -> Result<Vec<RemoteHit>> {
        /// Rows read: most are single songs.
        const ROWS: u8 = 40;
        let words = format!("{artist} full concert live");
        let at = |p| p == ProviderId::YouTube;
        let mut hits = self.search_at(at, &words, Kinds::TRACKS, ROWS, MAX_DEADLINE).await?.hits;
        hits.retain(|h| {
            let channel = h.artists.first().map_or("", String::as_str);
            h.duration_ms.is_some_and(|ms| is_concert_of(artist, &h.title, channel, DurationMs(ms)))
        });
        Ok(hits)
    }

    /// [`Self::search`] at some of the providers.
    pub(super) async fn search_at(
        &self,
        at: impl Fn(ProviderId) -> bool + Send,
        text: &str,
        kinds: Kinds,
        limit: u8,
        deadline: impl Into<Wait> + Send,
    ) -> Result<SearchAnswer> {
        let q = query(text, limit)?;
        self.ask(at, q, kinds, deadline.into()).await
    }

    /// The songs YouTube Music has for `text`, with their names in `tongue`. No other service translates names.
    pub(super) async fn songs_told_in(
        &self,
        tongue: Tongue,
        text: &str,
        limit: u8,
        deadline: Duration,
    ) -> Result<SearchAnswer> {
        let q = query(text, limit)?;
        self.ask(|p| p == ProviderId::YtMusic, q.told_in(tongue), Kinds::TRACKS, deadline.into()).await
    }

    async fn ask(
        &self,
        at: impl Fn(ProviderId) -> bool + Send,
        q: SearchQuery,
        kinds: Kinds,
        wait: Wait,
    ) -> Result<SearchAnswer> {
        let mut until = Instant::now() + wait.at_most.min(MAX_DEADLINE);
        // Everything is started first, so the providers run in parallel.
        let mut answers: Vec<(ProviderId, SearchStatus, Vec<RemoteHit>)> = Vec::new();
        let mut running = FuturesUnordered::new();
        for p in self.inner.providers.iter().filter(|p| at(p.id())) {
            let (i, id) = (answers.len(), p.id());
            answers.push(match self.start(p, &q, kinds) {
                Started::Cached(rows) => (id, SearchStatus::Ok { took: Duration::ZERO, cached: true }, rows),
                Started::Running(rx) => {
                    running.push(async move { (i, rx.await) });
                    (id, SearchStatus::Late, Vec::new())
                }
            });
        }
        let mut enough = false;
        while !running.is_empty() {
            if !enough && wait.answered.is_some_and(|had| answers.len() - running.len() > had) {
                enough = true;
                until = until.min(Instant::now() + TOGETHER);
            }
            let Ok(Some((i, said))) = tokio::time::timeout_at(until.into(), running.next()).await else { break };
            let (_, status, rows) = &mut answers[i];
            (*status, *rows) = match said {
                Ok((Ok(rows), took)) => (SearchStatus::Ok { took, cached: false }, rows),
                Ok((Err(e), _)) => (stopped(&e), Vec::new()),
                Err(_) => (SearchStatus::Failed { reason: "the search task ended".into() }, Vec::new()),
            };
        }
        let mut hits = Vec::new();
        let mut providers = Vec::with_capacity(answers.len());
        for (provider, status, rows) in answers {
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

    /// What `p` has for the words, or what the link in their place leads to.
    async fn found_by(
        &self,
        p: &Arc<dyn StreamProvider>,
        q: &SearchQuery,
        kinds: Kinds,
    ) -> std::result::Result<Vec<RemoteHit>, StreamError> {
        let one = match RemoteRef::from_url(q.text()) {
            None => return p.search(q, kinds).await,
            Some(RemoteRef::Track { stream, .. }) if kinds.tracks => p.song(&stream).await?,
            Some(RemoteRef::Album(at)) if kinds.albums => self.album(&at).await?.as_hit(),
            Some(RemoteRef::Artist(at)) if kinds.artists => self.artist(&at).await?.as_hit(),
            Some(_) => return Ok(Vec::new()),
        };
        Ok(vec![one])
    }

    /// Why what a person just had looked for got no answer, in words for them; `None`: nobody failed, or it only
    /// took too long.
    pub fn silence(&self) -> Option<String> {
        self.inner.silent.why()
    }

    /// Whether one of the providers was asked this already: its answer is here or on its way.
    pub(super) fn begun(&self, text: &str, kinds: Kinds, limit: u8) -> bool {
        let Some(q) = SearchQuery::new(text, limit) else { return false };
        let who = budget::who();
        let asked = self.inner.asked.now();
        self.inner.providers.iter().any(|p| {
            let question = (Key::new(p.id(), &q, kinds), who);
            asked.contains_key(&question) || self.inner.cache.get(&question.0).is_some()
        })
    }

    /// Ask one provider, unless its answer is here or on its way.
    fn start(&self, p: &Arc<dyn StreamProvider>, q: &SearchQuery, kinds: Kinds) -> Started {
        let question = (Key::new(p.id(), q, kinds), budget::who());
        let (tx, rx) = oneshot::channel();
        {
            // An answer is cached before its question is over: held, one of the two is found.
            let mut asked = self.inner.asked.now();
            if let Some(hits) = self.inner.cache.get(&question.0) {
                return Started::Cached(hits);
            }
            if let Some(waiting) = asked.get_mut(&question) {
                waiting.push(tx);
                return Started::Running(rx);
            }
            asked.insert(question.clone(), vec![tx]);
        }
        let (p, q) = (p.clone(), q.clone());
        let under_way = UnderWay { of: self.clone(), question, answered: false };
        tokio::spawn(async move {
            let t = Instant::now();
            let (key, who) = &under_way.question;
            let out = budget::asked_by(*who, under_way.of.found_by(&p, &q, kinds)).await;
            if let Ok(hits) = &out {
                under_way.of.inner.cache.put(key.clone(), hits.clone());
            }
            if *who == Who::Person {
                under_way.of.inner.silent.heard(p.id(), out.as_ref().err());
            }
            let took = t.elapsed();
            debug!(provider = %p.id(), took_ms = took.as_millis(), ok = out.is_ok(), "provider search answered");
            under_way.answer(&(out, took));
        });
        Started::Running(rx)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::stream::{AlbumRef, ArtistRef, StreamRef, TrackKind, VideoId};
    use chorus_domain::title::RecordingVersion;
    use chorus_providers::stream::guard::Priority;
    use chorus_providers::stream::{BoxFuture, ProviderHealth, ProviderState, RemoteAlbum, RemoteArtist, Resolved};

    use super::*;

    /// A provider that answers one row after `delay`, or fails.
    #[derive(Debug)]
    struct Fake {
        id: ProviderId,
        delay: Duration,
        fail: bool,
        /// Who each resolve ran for.
        resolved: std::sync::Mutex<Vec<Priority>>,
        searches: std::sync::atomic::AtomicU32,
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
            isrc: None,
            version: RecordingVersion::Original,
            album_type: None,
            plays: None,
            pages: Vec::new(),
            album_page: None,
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
                self.searches.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                tokio::time::sleep(self.delay).await;
                if self.fail { Err(StreamError::Unavailable(self.id, "down".into())) } else { Ok(vec![hit(self.id)]) }
            })
        }
        fn resolve<'a>(&'a self, _: &'a StreamRef) -> BoxFuture<'a, std::result::Result<Resolved, StreamError>> {
            Box::pin(async {
                self.resolved.lock().unwrap().push(chorus_providers::extract::priority());
                Err(StreamError::NotFound)
            })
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
                    resolved: std::sync::Mutex::default(),
                    searches: 0.into(),
                }),
                Arc::new(Fake {
                    id: ProviderId::YtMusic,
                    delay: ms(10),
                    fail: false,
                    resolved: std::sync::Mutex::default(),
                    searches: 0.into(),
                }),
                Arc::new(Fake {
                    id: ProviderId::SoundCloud,
                    delay: ms(10),
                    fail: true,
                    resolved: std::sync::Mutex::default(),
                    searches: 0.into(),
                }),
            ],
            None,
        );
        let a = d.search("karma police", Kinds::ALL, 5, ms(150)).await.unwrap();
        // The owner's order, whatever the answer order.
        let order: Vec<_> = a.providers.iter().map(|p| p.provider).collect();
        assert_eq!(order, [ProviderId::YtMusic, ProviderId::YouTube, ProviderId::SoundCloud]);
        assert!(matches!(a.providers[0].status, SearchStatus::Ok { cached: false, .. }));
        assert_eq!(a.providers[1].status, SearchStatus::Late);
        assert!(matches!(a.providers[2].status, SearchStatus::Failed { .. }));
        assert_eq!(a.hits.len(), 1);
        assert_eq!(d.silence().as_deref(), Some("SoundCloud gives this server nothing right now: down"));
        // The late provider finishes in the background; the same search now has its rows.
        tokio::time::sleep(ms(400)).await;
        let a = d.search("Karma Police", Kinds::ALL, 5, ms(150)).await.unwrap();
        assert!(matches!(a.providers[1].status, SearchStatus::Ok { cached: true, .. }));
        assert_eq!(a.hits.len(), 2);
        assert!(matches!(d.search("  ", Kinds::ALL, 5, ms(10)).await, Err(ServiceError::Refused(_))));
    }

    #[tokio::test]
    async fn a_link_is_looked_up_at_its_own_provider() {
        use chorus_providers::stream::canned::Canned;
        let songs = [("4IJI6soiQhI", "Karma Police", "Radiohead", 264), ("4IJI6soiQhJ", "Lucky", "Radiohead", 259)];
        let other = Canned { id: ProviderId::YouTube, ..Canned::ytmusic(&[]) };
        let d = Discover::new(vec![Arc::new(Canned::ytmusic(&songs)), Arc::new(other)], None);
        let ask = |text: &'static str| d.search(text, Kinds::ALL, 5, Duration::from_secs(5));
        let a = ask(" https://music.youtube.com/watch?v=4IJI6soiQhJ&si=x ").await.unwrap();
        assert_eq!(a.providers.iter().map(|p| p.provider).collect::<Vec<_>>(), [ProviderId::YtMusic]);
        assert_eq!(a.hits.iter().map(|h| h.title.as_str()).collect::<Vec<_>>(), ["Lucky"]);
        let gone = ask("https://music.youtube.com/watch?v=4IJI6soiQhK").await.unwrap();
        assert!(gone.hits.is_empty() && matches!(gone.providers[0].status, SearchStatus::Failed { .. }));
        assert!(matches!(ask("https://example.org/a").await, Err(ServiceError::Refused(_))));
    }

    /// The page asks again while a provider is late: that provider isn't sent the same question twice.
    #[tokio::test]
    async fn a_question_asked_again_waits_for_the_answer_under_way() {
        use chorus_providers::stream::canned::Canned;
        let ms = Duration::from_millis;
        let slow = Arc::new(Fake {
            id: ProviderId::YouTube,
            delay: ms(300),
            fail: false,
            resolved: std::sync::Mutex::default(),
            searches: 0.into(),
        });
        let d = Discover::new(vec![slow.clone()], None);
        let ask = |text: &'static str, wait| d.search(text, Kinds::ALL, 5, ms(wait));
        assert_eq!(ask("karma police", 20).await.unwrap().providers[0].status, SearchStatus::Late);
        assert_eq!(ask("Karma Police", 20).await.unwrap().providers[0].status, SearchStatus::Late);
        let (a, b) = tokio::join!(ask("karma police", 5000), ask("karma police", 5000));
        assert_eq!((a.unwrap().hits.len(), b.unwrap().hits.len()), (1, 1));
        assert_eq!(slow.searches.load(std::sync::atomic::Ordering::Relaxed), 1);
        let soon = Wait { at_most: ms(5000), answered: Some(0) };
        let quick =
            Canned { id: ProviderId::YtMusic, ..Canned::ytmusic(&[("4IJI6soiQhJ", "Lucky", "Radiohead", 259)]) };
        let two = Discover::new(vec![slow.clone(), Arc::new(quick)], None);
        let a = two.search("lucky", Kinds::ALL, 5, soon).await.unwrap();
        let late = a.providers.iter().filter(|p| p.status == SearchStatus::Late).count();
        assert_eq!((a.hits.len(), late), (1, 1), "the quick one's rows at once");
        let a = two.search("lucky", Kinds::ALL, 5, Wait { answered: Some(1), ..soon }).await.unwrap();
        assert_eq!(a.hits.len(), 2, "then as soon as the other has answered");
        assert_eq!(slow.searches.load(std::sync::atomic::Ordering::Relaxed), 2);
    }

    #[tokio::test]
    async fn what_plays_next_is_resolved_ahead_and_a_search_resolves_nothing() {
        let ms = Duration::from_millis;
        let fake = Arc::new(Fake {
            id: ProviderId::YtMusic,
            delay: ms(1),
            fail: false,
            resolved: std::sync::Mutex::default(),
            searches: 0.into(),
        });
        let d = Discover::new(vec![fake.clone()], None);
        d.set_pre_resolve(true);
        d.search("teardrop", Kinds::ALL, 5, ms(200)).await.unwrap();
        tokio::time::sleep(ms(20)).await;
        assert_eq!(*fake.resolved.lock().unwrap(), [], "each resolve is three requests");
        let video = VideoId::parse("4IJI6soiQhI").unwrap();
        d.prepare(vec![StreamRef::YtMusic(video.clone())], crate::discover::Ahead::Guess);
        tokio::time::sleep(ms(20)).await;
        d.prepare(vec![StreamRef::YtMusic(video)], crate::discover::Ahead::Playing);
        tokio::time::sleep(ms(20)).await;
        // A guess is shed when no worker is spare. What is about to play never is (review B2).
        assert_eq!(*fake.resolved.lock().unwrap(), [Priority::Background, Priority::Interactive]);
    }

    #[tokio::test]
    async fn a_dead_provider_is_paused_by_its_breaker_and_the_others_keep_answering() {
        use chorus_providers::stream::guard::Guarded;
        let ms = Duration::from_millis;
        let fake =
            |id, fail| Fake { id, delay: ms(1), fail, resolved: std::sync::Mutex::default(), searches: 0.into() };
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
            let a = d.search(q, Kinds::ALL, 5, ms(5000)).await.unwrap();
            assert!(matches!(a.providers[2].status, SearchStatus::Failed { .. }), "{q}: {:?}", a.providers[2]);
        }
        let a = d.search("d", Kinds::ALL, 5, ms(5000)).await.unwrap();
        assert!(matches!(a.providers[2].status, SearchStatus::Paused { .. }), "{:?}", a.providers[2]);
        assert!(matches!(a.providers[0].status, SearchStatus::Ok { .. }));
        assert!(matches!(a.providers[1].status, SearchStatus::Ok { .. }));
        assert_eq!(a.hits.len(), 2);
    }
}
