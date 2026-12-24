//! The provider answer cache (DISCOVERY.md §3: "provider search answers: an in-memory LRU of
//! 10 minutes"). Not stored anywhere: remote hits are stateless.
//!
//! Album and artist pages are remembered the same way, and the album lists of the metadata sources.
//!
//! For searches it serves two purposes: a repeated search (typing, paging back) doesn't ask the providers
//! again, and a provider that answered after the deadline (`late`) still has its answer shown
//! the next time the same search runs.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use chorus_domain::stream::ProviderId;
use chorus_providers::stream::{Kinds, SearchQuery, Tongue};

/// How long an answer is reused.
pub const TTL: Duration = Duration::from_secs(10 * 60);
/// How long a page of an album or an artist is: they change by the day at most.
pub const PAGE_TTL: Duration = Duration::from_secs(6 * 3600);
/// Answers kept; the oldest goes first beyond this.
pub const CAPACITY: usize = 512;

/// What a cached answer is for: the provider, the query folded to lower case, the kinds and the
/// limit.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    provider: ProviderId,
    text: String,
    kinds: (bool, bool, bool),
    limit: u8,
    tongue: Option<Tongue>,
}

impl Key {
    pub fn new(provider: ProviderId, q: &SearchQuery, kinds: Kinds) -> Self {
        Self {
            provider,
            // Two links may differ in nothing but their case.
            text: if q.text().contains("://") { q.text().to_owned() } else { q.text().to_lowercase() },
            kinds: (kinds.tracks, kinds.albums, kinds.artists),
            limit: q.limit(),
            tongue: q.tongue(),
        }
    }
}

#[derive(Debug)]
pub struct AnswerCache<K, V> {
    map: Mutex<HashMap<K, (Instant, V)>>,
    ttl: Duration,
    capacity: usize,
}

impl<K, V> Default for AnswerCache<K, V> {
    fn default() -> Self {
        Self::lasting(TTL)
    }
}

impl<K, V> AnswerCache<K, V> {
    pub fn lasting(ttl: Duration) -> Self {
        Self { map: Mutex::default(), ttl, capacity: CAPACITY }
    }

    /// The same, for this many answers.
    #[must_use]
    pub fn holding(self, capacity: usize) -> Self {
        Self { capacity, ..self }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<K: Eq + Hash + Clone, V: Clone> AnswerCache<K, V> {
    pub fn get(&self, key: &K) -> Option<V> {
        let mut map = lock(&self.map);
        match map.get(key) {
            Some((at, answer)) if at.elapsed() < self.ttl => Some(answer.clone()),
            Some(_) => {
                map.remove(key);
                None
            }
            None => None,
        }
    }

    /// What the answers that still count are for.
    pub fn keys(&self) -> Vec<K> {
        let map = lock(&self.map);
        map.iter().filter(|(_, (at, _))| at.elapsed() < self.ttl).map(|(key, _)| key.clone()).collect()
    }

    pub fn put(&self, key: K, answer: V) {
        let mut map = lock(&self.map);
        if map.len() >= self.capacity {
            map.retain(|_, (at, _)| at.elapsed() < self.ttl);
            if map.len() >= self.capacity
                && let Some(oldest) = map.iter().min_by_key(|(_, (at, _))| *at).map(|(k, _)| k.clone())
            {
                map.remove(&oldest);
            }
        }
        map.insert(key, (Instant::now(), answer));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_fold_case_and_the_oldest_goes_at_capacity() {
        let q = |s: &str| SearchQuery::new(s, 10).unwrap();
        let c: AnswerCache<Key, Vec<()>> = AnswerCache::default();
        c.put(Key::new(ProviderId::YtMusic, &q("Karma Police"), Kinds::ALL), Vec::new());
        assert!(c.get(&Key::new(ProviderId::YtMusic, &q("karma police"), Kinds::ALL)).is_some());
        assert!(c.get(&Key::new(ProviderId::YouTube, &q("karma police"), Kinds::ALL)).is_none());
        assert!(c.get(&Key::new(ProviderId::YtMusic, &q("karma police"), Kinds::TRACKS)).is_none());
        for i in 0..CAPACITY {
            c.put(Key::new(ProviderId::YtMusic, &q(&format!("q{i}")), Kinds::ALL), Vec::new());
        }
        assert_eq!(lock(&c.map).len(), CAPACITY);
        assert!(c.get(&Key::new(ProviderId::YtMusic, &q("karma police"), Kinds::ALL)).is_none(), "the oldest went");
    }
}
