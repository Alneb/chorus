//! Resolver v1: link a listen's text (its MessyKey) to a library recording, with a reason.
//!
//! Steps, strongest first; the first that finds exactly one recording wins
//! (docs/design/SCROBBLES.md §Linking):
//! 1. the submitted recording MBID is in the library;
//! 2. the submitted ISRC is on exactly one library recording;
//! 3. the normalised artist credit and title equal exactly one library recording's (any alias of
//!    the title), narrowed by the release when that leaves exactly one; a submitted credit with
//!    guests the library doesn't name ("ALI feat. AKLO") is tried by its main artist last;
//! 4. MusicBrainz ([`super::musicbrainz`]): not here, as it needs the network; a background
//!    sweep, off by default, links what these steps leave (docs/design/SCROBBLES.md §Matching).
//!
//! A link found here never overrides a person's link or a stronger one (`LinkMethod::may_replace`,
//! enforced by the store), so running the resolver again is always safe.

use std::collections::HashMap;

use chorus_domain::entity::Recording;
use chorus_domain::id::{Isrc, Mbid, RecordingId, UserId};
use chorus_domain::link::{Link, LinkMethod};
use chorus_domain::listen::{ListenText, MessyKey, normalise};
use chorus_domain::matching::{credit_matches, credit_matches_without_guests, title_key};
use chorus_store::{RecordingNames, Store};
use tracing::{debug, info};

use super::ScrobbleError;

/// Recordings of one title compared by the text step. A title more recordings share is too common
/// to decide on ("Intro"); the step then finds nothing, which is the honest answer.
const TEXT_CANDIDATES: u32 = 2_000;

/// Find a link for `text` in the library, without storing it.
pub async fn find(store: &Store, text: &ListenText) -> Result<Option<Link>, ScrobbleError> {
    if let Some(m) = text.recording_mbid
        && let Some(r) = store.recording_by_mbid(m).await?
    {
        return Ok(Some(link(r, LinkMethod::Mbid, format!("recording MBID {m} is in the library"))?));
    }
    if let Some(isrc) = &text.isrc
        && let [r] = store.recordings_by_isrc(isrc).await?.as_slice()
    {
        return Ok(Some(link(*r, LinkMethod::Isrc, format!("ISRC {} is on one library recording", isrc.as_str()))?));
    }
    by_text(store, text).await
}

/// What [`find`] reads of a text: its key (normalised artist, title and release), the submitted
/// recording MBID and the ISRC. Texts equal in these get the same answer from the same library.
type FindKey = (MessyKey, Option<Mbid<Recording>>, Option<Isrc>);

/// Remembered [`find`] answers, for a run that submits many listens of the same texts (an
/// import: 100k listens are typically a few thousand distinct texts). Semantics are those of
/// [`find`] as long as the library doesn't change during the run; a scan finishing mid-import
/// is caught by the relink sweep after it, as for any listen stored before a scan.
#[derive(Debug, Default)]
pub struct FindCache {
    found: HashMap<FindKey, Option<Link>>,
    /// Lookups answered from the cache / from the library.
    pub hits: u64,
    pub misses: u64,
}

/// Entries kept at most (a few MiB); the cache starts over when full.
const CACHE_ENTRIES: usize = 50_000;

impl FindCache {
    /// [`find`], once per distinct text.
    pub async fn find(&mut self, store: &Store, text: &ListenText) -> Result<Option<Link>, ScrobbleError> {
        let k: FindKey = (text.key(), text.recording_mbid, text.isrc.clone());
        if let Some(found) = self.found.get(&k) {
            self.hits += 1;
            return Ok(found.clone());
        }
        self.misses += 1;
        let found = find(store, text).await?;
        if self.found.len() >= CACHE_ENTRIES {
            self.found.clear();
        }
        self.found.insert(k, found.clone());
        Ok(found)
    }
}

/// Step 3: normalised artist and title, then the release to break ties.
pub(crate) async fn by_text(store: &Store, text: &ListenText) -> Result<Option<Link>, ScrobbleError> {
    let title = title_key(text.title());
    let candidates = store.recordings_titled(text.title(), TEXT_CANDIDATES).await?;
    // The key found them; a title not keyed yet is compared here.
    let named: Vec<&RecordingNames> =
        candidates.iter().filter(|c| c.titles.iter().any(|t| title_key(t) == title)).collect();
    if named.len() >= TEXT_CANDIDATES as usize {
        debug!(title = text.title(), "a title too many recordings share; left unlinked");
        return Ok(None);
    }
    let artist = normalise(text.artist());
    let mut same = credited(&named, &artist, credit_matches);
    let without_guests = same.is_empty();
    if without_guests {
        same = credited(&named, &artist, credit_matches_without_guests);
    }
    let release = text.release().map(normalise);
    let on_release: Vec<&&RecordingNames> = match &release {
        Some(rel) => same.iter().filter(|c| c.releases.iter().any(|r| normalise(r) == *rel)).collect(),
        None => Vec::new(),
    };
    let (who, why) = match (on_release.as_slice(), same.as_slice()) {
        ([one], _) if without_guests => (one.id, "title, release and the artist without its guests match the library"),
        (_, [one]) if without_guests => (one.id, "title and the artist without its guests match one library recording"),
        ([one], _) => (one.id, "artist, title and release match the library"),
        (_, [one]) => (one.id, "artist and title match one library recording"),
        (_, []) => return Ok(None),
        (_, many) => {
            debug!(candidates = many.len(), title = text.title(), "ambiguous text; left unlinked");
            return Ok(None);
        }
    };
    Ok(Some(link(who, LinkMethod::LibraryText, why.to_owned())?))
}

/// Those of `named` whose artist credit (normalised) and the submitted `artist` satisfy `rule`.
fn credited<'a>(named: &[&'a RecordingNames], artist: &str, rule: fn(&str, &str) -> bool) -> Vec<&'a RecordingNames> {
    named.iter().copied().filter(|c| rule(&normalise(&c.artist), artist)).collect()
}

fn link(r: RecordingId, method: LinkMethod, why: String) -> Result<Link, ScrobbleError> {
    Ok(Link::new(r, method, why)?)
}

/// Find and store a link for `text`'s key (if the resolver finds one). Returns whether a link
/// was stored or improved.
pub async fn link_text(store: &Store, user: UserId, text: &ListenText) -> Result<bool, ScrobbleError> {
    let Some(found) = find(store, text).await? else { return Ok(false) };
    let mut tx = store.write().await?;
    let changed = tx.link_key(user, &text.key(), &found).await?;
    tx.commit().await?;
    Ok(changed)
}

/// Try to link each of `user`'s unlinked keys (after a scan added recordings, or on demand), read
/// `page` at a time. Returns how many were linked.
pub async fn link_unlinked(store: &Store, user: UserId, page: u32) -> Result<u32, ScrobbleError> {
    let (mut looked_at, mut linked, mut after) = (0, 0, None);
    loop {
        let keys = store.unlinked_keys(user, after, page).await?;
        for k in &keys {
            if link_text(store, user, &k.text).await? {
                linked += 1;
            }
        }
        looked_at += keys.len();
        match keys.last() {
            Some(last) if keys.len() >= page as usize => after = Some(last.first),
            _ => break,
        }
    }
    info!(looked_at, linked, "resolver: linked unlinked listen texts");
    Ok(linked)
}

/// [`link_unlinked`] for every user with listens: run after each finished scan, as new
/// recordings may match texts that found nothing before; unlinked likes too. Returns how many
/// keys and likes were linked.
pub async fn link_unlinked_all(store: &Store, page: u32) -> Result<u32, ScrobbleError> {
    let mut linked = 0;
    for user in store.users_with_listens().await? {
        linked += link_unlinked(store, user, page).await?;
    }
    // Likes of tracks that weren't in the library (Last.fm loves, LB feedback by MBID).
    for user in store.users_with_unlinked_likes().await? {
        let n = super::likes::link_unlinked_likes(store, user, page).await?;
        info!(linked = n, "resolver: linked unlinked likes");
        linked += n;
    }
    Ok(linked)
}
