//! The resolver's MusicBrainz step (docs/design/SCROBBLES.md §Matching): for texts the library
//! steps couldn't link, ask MusicBrainz what recording the text names, score the answers
//! (`chorus_domain::matching`), cache the verdict per text, and link the key when the library has
//! that recording (by its MBID, one of its ISRCs, or MusicBrainz's own spelling of artist and
//! title).
//!
//! **On by default** (owner, open question 17); it sends listen texts to musicbrainz.org, and
//! `chorusd serve --musicbrainz false` turns it off. It never runs on the request
//! path: a background [`sweep`] works through unlinked texts at MusicBrainz's pace (one request a
//! second), and the API's "resolve" only wakes it.
//!
//! [`RecordingLookup`] is the seam: chorus-providers' HTTP client implements it in chorus-server;
//! tests use a scripted fake or a local mock server.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;

use chorus_domain::entity::Recording;
use chorus_domain::id::{Isrc, Mbid, UserId};
use chorus_domain::link::{Link, LinkMethod};
use chorus_domain::listen::ListenText;
use chorus_domain::matching::{self, MbRecording, Score, detune};
use chorus_domain::retry::RetryClass;
use chorus_metadata::lookup::Together;
use chorus_store::{MbCached, Store, UnlinkedKey};
use tracing::{debug, info, warn};

use super::{ScrobbleError, loves_by_id, now, resolve};

/// A failed MusicBrainz call: how to treat it, and a short text (no URL, no credential).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookupError {
    pub class: RetryClass,
    pub message: String,
}

/// MusicBrainz, as the resolver needs it.
pub trait RecordingLookup: Send + Sync {
    /// Recordings matching this artist and title, MusicBrainz's relevance order.
    fn search(&self, artist: &str, title: &str) -> impl Future<Output = Result<Vec<MbRecording>, LookupError>> + Send;
    /// What `search` would find for any of these (artist, title), in one request. `None`: it can't, or it is
    /// too much for one answer; fewer are asked about then.
    fn search_any(
        &self,
        _songs: &[(String, String)],
    ) -> impl Future<Output = Result<Option<Vec<MbRecording>>, LookupError>> + Send {
        std::future::ready(Ok(None))
    }
    /// The recording with this MBID (following merges), if MusicBrainz has it.
    fn recording(&self, mbid: Mbid<Recording>)
    -> impl Future<Output = Result<Option<MbRecording>, LookupError>> + Send;
    /// Many recordings by MBID in few requests; one that is missing is asked for by itself.
    fn recordings(
        &self,
        _mbids: &[Mbid<Recording>],
    ) -> impl Future<Output = Result<Vec<MbRecording>, LookupError>> + Send {
        std::future::ready(Ok(Vec::new()))
    }
    /// Recordings with this ISRC.
    fn by_isrc(&self, isrc: &Isrc) -> impl Future<Output = Result<Vec<MbRecording>, LookupError>> + Send;
}

/// Hits within this much of the best score are the same song to us (MusicBrainz has
/// duplicates); the first of them the library has wins.
const TIE: f64 = 0.02;
/// A submitted MBID is trusted unless MusicBrainz's names for it are this far from the text
/// (a client that sent the wrong MBID).
const SUBMITTED_MBID_FLOOR: f64 = 0.6;
/// Keys looked up over the network per user and pass (about two minutes at one a second when none can be asked
/// about together). The next pass continues.
pub const NETWORK_PER_PASS: u32 = 100;
/// Keys that carry an MBID looked up together per user and pass: ten requests.
const BY_ID_PER_PASS: usize = 500;
/// Keys read at once: cached matches, page by page to the last, and the next ones to ask about.
const LOCAL_PER_PASS: u32 = 5_000;

/// What searches asked together found, by their words (artist, title).
type Told = HashMap<(String, String), Arc<Vec<MbRecording>>>;

/// The words a text is searched by, and ListenBrainz's second chance: without the decorations.
fn words(text: &ListenText) -> ((String, String), Option<(String, String)>) {
    let first = (text.artist().to_owned(), text.title().to_owned());
    let (a, t) = (detune(text.artist(), true), detune(text.title(), false));
    let second = (a.is_some() || t.is_some())
        .then(|| (a.unwrap_or_else(|| first.0.clone()), t.unwrap_or_else(|| first.1.clone())));
    (first, second)
}

/// Search for these texts several at a time: most were never published, and one answer says so of ten. Those it
/// can't tell of, or not now, are left out and searched for by themselves.
async fn search_together<L: RecordingLookup>(l: &L, keys: &[&UnlinkedKey]) -> Told {
    let mut songs: Vec<(String, String)> = Vec::new();
    // An ISRC is asked about first, and mostly answers.
    for k in keys.iter().filter(|k| k.text.isrc.is_none()) {
        let (first, second) = words(&k.text);
        for w in std::iter::once(first).chain(second) {
            if !songs.contains(&w) {
                songs.push(w);
            }
        }
    }
    let mut told = Told::new();
    let mut parts = Together::of(songs.len());
    while let Some(part) = parts.take() {
        match l.search_any(&songs[part.clone()]).await {
            Ok(Some(hits)) => {
                let hits = Arc::new(hits);
                told.extend(songs[part].iter().map(|w| (w.clone(), hits.clone())));
            }
            Ok(None) => parts.halve(&part),
            Err(e) if e.class == RetryClass::Permanent => {
                debug!(error = %e.message, "MusicBrainz refused several texts together; they are asked one by one");
            }
            Err(_) => break,
        }
    }
    told
}

async fn search<L: RecordingLookup>(
    l: &L,
    told: &Told,
    words: &(String, String),
) -> Result<Vec<MbRecording>, LookupError> {
    match told.get(words) {
        Some(hits) => Ok(hits.to_vec()),
        None => l.search(&words.0, &words.1).await,
    }
}

/// What MusicBrainz says a text is: the accepted hits, best first, with the reason.
async fn ask<L: RecordingLookup>(
    l: &L,
    text: &ListenText,
    told: &Told,
) -> Result<Vec<(MbRecording, Score)>, LookupError> {
    if let Some(m) = text.recording_mbid
        && let Some(hit) = l.recording(m).await?
    {
        if let Some(found) = submitted(text, hit) {
            return Ok(vec![found]);
        }
        debug!(%m, "submitted MBID names another recording; searching instead");
    }
    if let Some(isrc) = &text.isrc {
        let hits = l.by_isrc(isrc).await?;
        let found = owned(matching::accepted(text, &hits));
        if !found.is_empty() {
            return Ok(found
                .into_iter()
                .map(|(h, mut s)| {
                    s.why = format!("ISRC {} ({})", isrc.as_str(), s.why);
                    (h, s)
                })
                .collect());
        }
    }
    let (first, second) = words(text);
    let hits = search(l, told, &first).await?;
    let found = owned(matching::accepted(text, &hits));
    if !found.is_empty() {
        return Ok(found);
    }
    let Some(second) = second else { return Ok(Vec::new()) };
    let hits = search(l, told, &second).await?;
    Ok(owned(matching::accepted(text, &hits)))
}

fn owned(v: Vec<(&MbRecording, Score)>) -> Vec<(MbRecording, Score)> {
    v.into_iter().map(|(h, s)| (h.clone(), s)).collect()
}

fn describe(hit: &MbRecording) -> String {
    format!("MusicBrainz “{}” by {}", hit.title, hit.artist)
}

/// The library recording MusicBrainz's `hit` is, if the library has exactly one: by MBID, by
/// one of its ISRCs, then by MusicBrainz's artist and title through the library text step.
pub async fn library_link(
    store: &Store,
    hit: &MbRecording,
    match_score: f64,
    why: &str,
) -> Result<Option<Link>, ScrobbleError> {
    let confidence = match_score * LinkMethod::MusicBrainz.confidence();
    let link = |r, how: String| {
        Link::scored(r, LinkMethod::MusicBrainz, confidence, format!("{}: {how}; {why}", describe(hit)))
    };
    if let Some(r) = store.recording_by_mbid(hit.mbid).await? {
        return Ok(Some(link(r, format!("its MBID {} is in the library", hit.mbid))?));
    }
    for isrc in &hit.isrcs {
        if let [r] = store.recordings_by_isrc(isrc).await?.as_slice() {
            return Ok(Some(link(*r, format!("its ISRC {} is on one library recording", isrc.as_str()))?));
        }
    }
    let Ok(mut canonical) = ListenText::new(&hit.artist, &hit.title, None) else { return Ok(None) };
    canonical.duration = hit.length;
    if let Some(found) = resolve::by_text(store, &canonical).await? {
        return Ok(Some(link(found.found.target, "its artist and title match one library recording".to_owned())?));
    }
    Ok(None)
}

/// What a sweep did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SweepReport {
    /// Texts MusicBrainz was asked about.
    pub looked_up: u32,
    pub matched: u32,
    pub no_match: u32,
    /// Keys linked to a library recording (from new answers or cached ones).
    pub linked: u32,
    /// Why the pass stopped early (MusicBrainz down or rate limiting us), if it did.
    pub stopped: Option<String>,
}

impl SweepReport {
    /// Whether the pass used its whole `limit`, so there may be more to ask now. Every text asked
    /// about gets an answer or a wait, so passes that follow each other come to an end.
    pub fn is_full(&self, limit: u32) -> bool {
        self.stopped.is_none() && self.looked_up >= limit
    }
}

/// Link `key` from MusicBrainz's answers (best first; ties tried in order). A submitted MBID that names
/// the song in another take (a concert's, or minutes longer) says what the song is, not that the
/// library's is what was heard. Returns whether it
/// linked, and the hit the cache should keep (the linked one, else the best).
async fn link_from_hits(
    store: &Store,
    user: UserId,
    k: &UnlinkedKey,
    hits: &[(MbRecording, Score)],
) -> Result<bool, ScrobbleError> {
    let Some(best) = hits.first().map(|(_, s)| s.value) else { return Ok(false) };
    for (hit, s) in hits.iter().take_while(|(_, s)| best - s.value <= TIE).filter(|(_, s)| !s.another_version) {
        // MusicBrainz's song may be the one heard, and the library's of that name another take.
        if let Some(link) = library_link(store, hit, s.value, &s.why).await?
            && !resolve::is_not_heard_as(store, &k.text, link.found.target).await?
        {
            let mut tx = store.write().await?;
            tx.put_mb_match(&k.key, hit, s.value, &s.why).await?;
            let changed = tx.link_key(user, &k.key, &link).await?;
            tx.commit().await?;
            return Ok(changed);
        }
    }
    let (hit, s) = &hits[0];
    let mut tx = store.write().await?;
    tx.put_mb_match(&k.key, hit, s.value, &s.why).await?;
    tx.commit().await?;
    Ok(false)
}

/// Those of `ids` MusicBrainz knows, asked about together; none when it refuses. The error is MusicBrainz being busy.
pub(super) async fn recordings_together<L: RecordingLookup>(
    lookup: &L,
    ids: &[Mbid<Recording>],
) -> Result<Vec<MbRecording>, String> {
    match lookup.recordings(ids).await {
        Ok(hits) => Ok(hits),
        Err(e) if e.class == RetryClass::Permanent => Ok(Vec::new()),
        Err(e) => Err(e.message),
    }
}

/// The texts that came with an MBID, asked about together: most scrobblers send one, and one request
/// answers for 50 of them. Returns the keys settled; the inner error is MusicBrainz being busy. A text
/// whose id is unknown or names something else is left for the ordinary way.
async fn by_id<L: RecordingLookup>(
    store: &Store,
    lookup: &L,
    user: UserId,
    due: &[UnlinkedKey],
    r: &mut SweepReport,
) -> Result<Result<HashSet<String>, String>, ScrobbleError> {
    let with: Vec<(&UnlinkedKey, Mbid<Recording>)> =
        due.iter().filter_map(|k| Some((k, k.text.recording_mbid?))).take(BY_ID_PER_PASS).collect();
    let mut done = HashSet::new();
    // One alone gains nothing here.
    if with.len() < 2 {
        return Ok(Ok(done));
    }
    let mut ids: Vec<Mbid<Recording>> = Vec::new();
    for (_, m) in &with {
        if !ids.contains(m) {
            ids.push(*m);
        }
    }
    let hits = match recordings_together(lookup, &ids).await {
        Ok(hits) => hits,
        Err(busy) => return Ok(Err(busy)),
    };
    for (k, m) in with {
        let Some(hit) = hits.iter().find(|h| h.mbid == m) else { continue };
        if let Some(found) = submitted(&k.text, hit.clone()) {
            r.looked_up += 1;
            r.matched += 1;
            if link_from_hits(store, user, k, &[found]).await? {
                r.linked += 1;
            }
            done.insert(k.key.as_str().to_owned());
        }
    }
    Ok(Ok(done))
}

/// The recording a submitted MBID names, unless its names are too far from the text's.
fn submitted(text: &ListenText, hit: MbRecording) -> Option<(MbRecording, Score)> {
    let mut s = matching::score(text, &hit.candidate());
    if s.value < SUBMITTED_MBID_FLOOR {
        return None;
    }
    s.why = format!("the submitted recording MBID ({})", s.why);
    Some((hit, s))
}

/// Link `user`'s texts MusicBrainz already knows to what the library has by now: every one of them,
/// `page` at a time (the most listened alone would leave the rest unlinked for good).
pub(super) async fn link_cached(
    store: &Store,
    user: UserId,
    page: u32,
    r: &mut SweepReport,
) -> Result<(), ScrobbleError> {
    let mut after = None;
    loop {
        let keys = store.mb_matched_unlinked(user, after, page).await?;
        let Some(last) = keys.last() else { return Ok(()) };
        after = Some(last.first);
        for k in &keys {
            if let Some(MbCached::Matched { hit, score, why }) = store.mb_cached(&k.key).await?
                && !matching::score(&k.text, &hit.candidate()).another_version
                && let Some(link) = library_link(store, &hit, score, &why).await?
                && !resolve::is_not_heard_as(store, &k.text, link.found.target).await?
            {
                let mut tx = store.write().await?;
                if tx.link_key(user, &k.key, &link).await? {
                    r.linked += 1;
                }
                tx.commit().await?;
            }
        }
    }
}

/// Answers kept before the artists' other names were (2026-12-22), asked for again together: a
/// stream service may write an artist only by another of them. The inner error is MusicBrainz being busy.
async fn learn_names<L: RecordingLookup>(
    store: &Store,
    lookup: &L,
    user: UserId,
) -> Result<Result<(), String>, ScrobbleError> {
    let mut nameless = Vec::new();
    for k in store.mb_matched_unlinked(user, None, LOCAL_PER_PASS).await? {
        if let Some(MbCached::Matched { hit, .. }) = store.mb_cached(&k.key).await?
            && hit.known_as.is_empty()
        {
            nameless.push((k.key, hit));
            if nameless.len() == BY_ID_PER_PASS {
                break;
            }
        }
    }
    if nameless.is_empty() {
        return Ok(Ok(()));
    }
    let mut ids: Vec<Mbid<Recording>> = nameless.iter().map(|(_, h)| h.mbid).collect();
    ids.sort_unstable_by_key(ToString::to_string);
    ids.dedup();
    let told = match recordings_together(lookup, &ids).await {
        Ok(told) => told,
        Err(busy) => return Ok(Err(busy)),
    };
    let mut tx = store.write().await?;
    for (key, mut hit) in nameless {
        let names = told.iter().find(|t| t.mbid == hit.mbid).map(|t| t.known_as.clone()).unwrap_or_default();
        // Merged away since: its own name, so it isn't asked about for ever.
        hit.known_as = if names.is_empty() { vec![vec![hit.artist.clone()]] } else { names };
        tx.put_mb_names(&key, &hit).await?;
    }
    tx.commit().await?;
    Ok(Ok(()))
}

/// One pass for one user: cached matches first (local, no requests), then the names of loves that came
/// with an MBID only (half of `network_limit` at most), then, all in all, up to
/// `network_limit` texts MusicBrainz hasn't been asked about (or whose miss is due again).
/// Stops asking at the first transient or rate-limit failure (MusicBrainz is busy: the next pass
/// continues); nothing about a failure is cached.
pub async fn sweep_user<L: RecordingLookup>(
    store: &Store,
    lookup: &L,
    user: UserId,
    network_limit: u32,
) -> Result<SweepReport, ScrobbleError> {
    let mut r = SweepReport::default();
    link_cached(store, user, LOCAL_PER_PASS, &mut r).await?;
    if let Err(busy) = learn_names(store, lookup, user).await? {
        r.stopped = Some(busy);
        return Ok(r);
    }
    let alone = match loves_by_id::name_loves(store, lookup, user, network_limit.div_ceil(2), &mut r).await? {
        Ok(alone) => alone,
        Err(busy) => {
            r.stopped = Some(busy);
            return Ok(r);
        }
    };
    let due = store.mb_work(user, now(), LOCAL_PER_PASS).await?;
    let done = match by_id(store, lookup, user, &due, &mut r).await? {
        Ok(done) => done,
        Err(busy) => {
            r.stopped = Some(busy);
            return Ok(r);
        }
    };
    let left = network_limit.saturating_sub(alone) as usize;
    let rest: Vec<&UnlinkedKey> = due.iter().filter(|k| !done.contains(k.key.as_str())).take(left).collect();
    let told = search_together(lookup, &rest).await;
    for k in rest {
        r.looked_up += 1;
        match ask(lookup, &k.text, &told).await {
            Ok(hits) if hits.is_empty() => {
                r.no_match += 1;
                let mut tx = store.write().await?;
                let again = tx.put_mb_miss(&k.key).await?;
                tx.commit().await?;
                debug!(artist = k.text.artist(), title = k.text.title(), again = again.0, "MusicBrainz: no good match");
            }
            Ok(hits) => {
                r.matched += 1;
                if link_from_hits(store, user, k, &hits).await? {
                    r.linked += 1;
                }
            }
            // A query MusicBrainz refuses (odd characters) won't improve by asking again soon:
            // treated as a miss, asked again after the miss backoff.
            Err(e) if e.class == RetryClass::Permanent => {
                warn!(error = %e.message, "MusicBrainz refused a lookup; treated as no match");
                r.no_match += 1;
                let mut tx = store.write().await?;
                tx.put_mb_miss(&k.key).await?;
                tx.commit().await?;
            }
            Err(e) => {
                r.looked_up -= 1;
                r.stopped = Some(e.message);
                break;
            }
        }
    }
    Ok(r)
}

/// [`sweep_user`] for every user with listens or with loves that have no song.
pub async fn sweep<L: RecordingLookup>(
    store: &Store,
    lookup: &L,
    network_limit: u32,
) -> Result<SweepReport, ScrobbleError> {
    let mut total = SweepReport::default();
    let mut users = store.users_with_listens().await?;
    for user in store.users_with_unlinked_likes().await? {
        if !users.contains(&user) {
            users.push(user);
        }
    }
    for user in users {
        let r = sweep_user(store, lookup, user, network_limit).await?;
        total.looked_up += r.looked_up;
        total.matched += r.matched;
        total.no_match += r.no_match;
        total.linked += r.linked;
        if r.stopped.is_some() {
            total.stopped = r.stopped;
            break;
        }
    }
    info!(
        looked_up = total.looked_up,
        matched = total.matched,
        no_match = total.no_match,
        linked = total.linked,
        stopped = total.stopped.as_deref().unwrap_or(""),
        "MusicBrainz sweep"
    );
    Ok(total)
}
