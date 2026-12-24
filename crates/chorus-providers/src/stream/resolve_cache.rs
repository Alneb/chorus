//! Resolved stream URLs kept until shortly before they expire (DISCOVERY.md §3 "not stored":
//! in memory, until `expire` minus 10 minutes), and one resolve per id at a time.
//!
//! **Why**: a YouTube resolve costs 3–12 s (a page, two player
//! API calls and a JS challenge), while its URL stays valid for 6 h. A second play, a seek that
//! re-opens the stream, or a pre-resolve that the play then uses, all answer at once from here.
//! Two concurrent resolves of one id (the pre-resolve and the play itself) share one call.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use chorus_domain::stream::StreamRef;
use chorus_domain::time::UnixMs;

use super::Resolved;

/// A URL is not handed out when it expires within this margin (a long track must finish).
pub const EXPIRY_MARGIN_MS: i64 = 10 * 60 * 1000;
/// URLs without an expiry are kept this long (Bandcamp and SoundCloud say nothing).
pub const NO_EXPIRY_TTL_MS: i64 = 30 * 60 * 1000;
/// The most URLs kept; past it the one expiring first goes.
pub const CAPACITY: usize = 2048;

#[derive(Debug, Default)]
struct Inner {
    urls: HashMap<StreamRef, (Resolved, UnixMs)>,
    /// One lock per id being resolved: the second caller waits, then finds the URL.
    flights: HashMap<StreamRef, Arc<tokio::sync::Mutex<()>>>,
}

#[derive(Debug, Default)]
pub struct ResolveCache {
    inner: Mutex<Inner>,
}

impl ResolveCache {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A URL still good at `now` (with the margin).
    pub fn get(&self, r: &StreamRef, now: UnixMs) -> Option<Resolved> {
        let mut g = self.lock();
        match g.urls.get(r) {
            Some((res, good_until)) if now.0 < good_until.0 => Some(res.clone()),
            Some(_) => {
                g.urls.remove(r);
                None
            }
            None => None,
        }
    }

    /// Keep `res` until its expiry minus the margin; a URL already inside the margin is not kept.
    pub fn put(&self, res: Resolved, now: UnixMs) {
        let good_until = res.expires_at.map_or(UnixMs(now.0 + NO_EXPIRY_TTL_MS), |e| UnixMs(e.0 - EXPIRY_MARGIN_MS));
        if good_until.0 <= now.0 {
            return;
        }
        let mut g = self.lock();
        if g.urls.len() >= CAPACITY && !g.urls.contains_key(&res.stream) {
            g.urls.retain(|_, (_, until)| until.0 > now.0);
            if g.urls.len() >= CAPACITY
                && let Some(first) = g.urls.iter().min_by_key(|(_, (_, until))| until.0).map(|(k, _)| k.clone())
            {
                g.urls.remove(&first);
            }
        }
        g.urls.insert(res.stream.clone(), (res, good_until));
    }

    /// Drop `r`'s URL when it is still `url`, which stopped working before its time. Several readers of one song find
    /// that out one after another: the later ones must not throw away the fresh URL of the first.
    pub fn forget(&self, r: &StreamRef, url: &str) {
        let mut g = self.lock();
        if g.urls.get(r).is_some_and(|(res, _)| res.url == url) {
            g.urls.remove(r);
        }
    }

    /// The lock of `r`'s resolve (held while resolving it).
    pub fn flight(&self, r: &StreamRef) -> Arc<tokio::sync::Mutex<()>> {
        self.lock().flights.entry(r.clone()).or_default().clone()
    }

    /// Whether somebody resolves `r` right now.
    pub fn in_flight(&self, r: &StreamRef) -> bool {
        // One dropped half-way leaves its lock behind: held by nobody, it says nothing.
        self.lock().flights.get(r).is_some_and(|f| Arc::strong_count(f) > 1)
    }

    /// Drop `r`'s lock once nobody holds it.
    pub fn land(&self, r: &StreamRef) {
        let mut g = self.lock();
        if g.flights.get(r).is_some_and(|f| Arc::strong_count(f) == 1) {
            g.flights.remove(r);
        }
    }

    pub fn len(&self) -> usize {
        self.lock().urls.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::Transport;
    use chorus_domain::stream::VideoId;

    fn res(id: &str, expires: Option<i64>) -> Resolved {
        Resolved {
            stream: StreamRef::YtMusic(VideoId::parse(id).unwrap()),
            url: format!("https://example.invalid/{id}"),
            format_id: None,
            container: None,
            codec: None,
            bitrate_kbps: None,
            sample_rate: None,
            size: None,
            transport: Transport::File,
            headers: Vec::new(),
            expires_at: expires.map(UnixMs),
            available_at: None,
            duration_ms: None,
            skips: Vec::new(),
            tags: Vec::new(),
            mirror: None,
        }
    }

    #[test]
    fn urls_live_until_their_expiry_minus_the_margin() {
        let c = ResolveCache::default();
        let hour = 3_600_000;
        let r = res("4IJI6soiQhI", Some(6 * hour));
        c.put(r.clone(), UnixMs(0));
        assert_eq!(c.get(&r.stream, UnixMs(hour)), Some(r.clone()));
        assert_eq!(c.get(&r.stream, UnixMs(6 * hour - EXPIRY_MARGIN_MS)), None, "inside the margin");
        assert!(c.is_empty(), "an expired URL is dropped when seen");
        // Already inside the margin: never kept.
        c.put(res("tIOBLlehkpA", Some(EXPIRY_MARGIN_MS / 2)), UnixMs(0));
        assert!(c.is_empty());
        // No expiry: the fixed TTL.
        let b = res("h5jz8xdpR0M", None);
        c.put(b.clone(), UnixMs(0));
        assert!(c.get(&b.stream, UnixMs(NO_EXPIRY_TTL_MS - 1)).is_some());
        assert!(c.get(&b.stream, UnixMs(NO_EXPIRY_TTL_MS)).is_none());
    }

    #[test]
    fn only_the_url_that_stopped_working_is_forgotten() {
        let c = ResolveCache::default();
        let old = res("4IJI6soiQhI", None);
        let fresh = Resolved { url: "https://example.invalid/fresh".into(), ..old.clone() };
        c.put(fresh.clone(), UnixMs(0));
        c.forget(&old.stream, &old.url);
        assert_eq!(c.get(&old.stream, UnixMs(1)), Some(fresh.clone()), "another reader's fresh one stays");
        c.forget(&old.stream, &fresh.url);
        assert!(c.is_empty());
    }

    #[test]
    fn flights_are_shared_and_dropped_when_idle() {
        let c = ResolveCache::default();
        let r = res("4IJI6soiQhI", None).stream;
        let a = c.flight(&r);
        let b = c.flight(&r);
        assert!(Arc::ptr_eq(&a, &b));
        drop((a, b));
        c.land(&r);
        assert!(c.lock().flights.is_empty());
        // Whoever resolved it was dropped half-way and landed nothing.
        let left = c.flight(&r);
        assert!(c.in_flight(&r));
        drop(left);
        assert!(!c.in_flight(&r));
    }
}
