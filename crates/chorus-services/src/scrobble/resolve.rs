//! Resolver v1: link a listen's text (its MessyKey) to a library recording, with a reason.
//!
//! Steps, strongest first; the first that finds exactly one recording wins
//! (docs/design/SCROBBLES.md §Linking):
//! 1. the submitted recording MBID is in the library;
//! 2. the submitted ISRC is on exactly one library recording;
//! 3. the normalised artist credit and title equal exactly one library recording's (any alias of
//!    the title), narrowed by the release when that leaves exactly one;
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
use chorus_store::{RecordingNames, Store};
use tracing::{debug, info};

use super::ScrobbleError;

/// Candidates fetched for the text step. A title word shared by more recordings than this is
/// too common to decide on ("Intro"); the step then finds nothing, which is the honest answer.
const TEXT_CANDIDATES: u32 = 200;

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
    let title = normalise(text.title());
    // The longest word is the most selective for the LIKE prefilter; the comparison is exact.
    let Some(word) = title.split(' ').max_by_key(|w| w.chars().count()) else { return Ok(None) };
    let candidates = store.recordings_with_title_word(word, TEXT_CANDIDATES).await?;
    let artist = normalise(text.artist());
    let same: Vec<&RecordingNames> = candidates
        .iter()
        .filter(|c| c.titles.iter().any(|t| normalise(t) == title) && credit_matches(&normalise(&c.artist), &artist))
        .collect();
    let release = text.release().map(normalise);
    let on_release: Vec<&&RecordingNames> = match &release {
        Some(rel) => same.iter().filter(|c| c.releases.iter().any(|r| normalise(r) == *rel)).collect(),
        None => Vec::new(),
    };
    let (who, why) = match (on_release.as_slice(), same.as_slice()) {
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

/// The submitted artist is the library's whole credit, or its first part ("Metric" for "Metric
/// feat. Brie Larson"): scrobblers often send only the main artist.
fn credit_matches(library: &str, submitted: &str) -> bool {
    !submitted.is_empty()
        && (library == submitted || library.strip_prefix(submitted).is_some_and(|rest| rest.starts_with(' ')))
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

/// Try to link up to `limit` of `user`'s unlinked keys (after a scan added recordings, or on
/// demand). Returns how many were linked.
pub async fn link_unlinked(store: &Store, user: UserId, limit: u32) -> Result<u32, ScrobbleError> {
    let keys = store.unlinked_keys(user, limit).await?;
    let mut linked = 0;
    for k in &keys {
        if link_text(store, user, &k.text).await? {
            linked += 1;
        }
    }
    info!(looked_at = keys.len(), linked, "resolver: linked unlinked listen texts");
    Ok(linked)
}

/// [`link_unlinked`] for every user with listens: run after each finished scan, as new
/// recordings may match texts that found nothing before; unlinked likes too. Returns how many
/// keys and likes were linked.
pub async fn link_unlinked_all(store: &Store, limit_per_user: u32) -> Result<u32, ScrobbleError> {
    let mut linked = 0;
    for user in store.users_with_listens().await? {
        linked += link_unlinked(store, user, limit_per_user).await?;
    }
    // Likes of tracks that weren't in the library (Last.fm loves, LB feedback by MBID).
    for user in store.users_with_unlinked_likes().await? {
        let n = super::likes::link_unlinked_likes(store, user, limit_per_user).await?;
        info!(linked = n, "resolver: linked unlinked likes");
        linked += n;
    }
    Ok(linked)
}
