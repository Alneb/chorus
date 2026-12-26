//! Resolver v1: link a listen's text (its MessyKey) to a library recording, with a reason.
//!
//! Steps, strongest first; the first that finds exactly one recording wins
//! (docs/design/SCROBBLES.md §Linking):
//! 1. the submitted recording MBID is in the library;
//! 2. the submitted ISRC is on exactly one library recording;
//! 3. everybody who linked the same text by hand chose one recording;
//! 4. the normalised artist credit and title equal exactly one library recording's (any alias of
//!    the title), narrowed by the release when that leaves exactly one; a submitted credit with
//!    guests the library doesn't name ("ALI feat. AKLO") is tried by its main artist last. Of several, the one on the
//!    submitted album or as long; of none, a song written otherwise that agrees in one of these ([`by_sound`]);
//! 5. MusicBrainz ([`super::musicbrainz`]): not here, as it needs the network; a background
//!    sweep, off by default, links what these steps leave (docs/design/SCROBBLES.md §Matching).
//!
//! An id can name another take: clients keep the studio song's MBID when they send its live version,
//! and the ISRC beside it is the live one's. So an id's answer gives way to a library recording of the
//! submitted name that fits the text where the id's own doesn't ([`fits_better`]).
//!
//! A link found here never overrides a person's link or a stronger one (`LinkMethod::may_replace`,
//! enforced by the store), so running the resolver again is always safe.

use std::collections::HashMap;

use chorus_domain::entity::Recording;
use chorus_domain::id::{Isrc, Mbid, RecordingId, UserId};
use chorus_domain::identity::{REVIEW_LENGTH_MS, SAME_LENGTH_MS};
use chorus_domain::link::{Link, LinkMethod};
use chorus_domain::listen::{ListenText, MessyKey, normalise};
use chorus_domain::matching::{
    self, Candidate, LENGTH_GRACE_MS, credit_matches, credit_matches_without_guests, title_key,
};
use chorus_domain::stream_match::{Aliases, Heard, heard, only_ends_alike, same_album, wanted_version};
use chorus_domain::time::DurationMs;
use chorus_domain::title::{RecordingVersion, Title};
use chorus_store::{MbCached, RecordingFacts, RecordingNames, Store, StoreError};
use tracing::{debug, info};

use super::ScrobbleError;
use crate::discover::identify::add_library_names;

/// Recordings of one title compared by the text step. A title more recordings share is too common
/// to decide on ("Intro"); the step then finds nothing, which is the honest answer.
const TEXT_CANDIDATES: u32 = 2_000;

/// Find a link for `text` in the library, without storing it.
pub async fn find(store: &Store, text: &ListenText) -> Result<Option<Link>, ScrobbleError> {
    let named = match store.agreed_song(&text.key()).await? {
        Some(agreed) => Some(agreed),
        None => by_names(store, text).await?,
    };
    let Some(by_id) = by_id(store, text).await? else { return Ok(named) };
    if let Some(named) = named
        && named.found.target != by_id.found.target
        && fits_better(store, text, named.found.target, by_id.found.target).await?
    {
        let why = "artist and title match a library recording, and the submitted id is another version's";
        return Ok(Some(link(named.found.target, named.method, why.to_owned())?));
    }
    Ok(Some(by_id))
}

/// Step 4, unless what it finds is another take than was heard (a concert for the album's, minutes longer).
async fn by_names(store: &Store, text: &ListenText) -> Result<Option<Link>, ScrobbleError> {
    let Some(found) = by_text(store, text).await? else { return Ok(None) };
    Ok((!is_not_heard_as(store, text, found.found.target).await?).then_some(found))
}

/// Steps 1 and 2: the submitted ids.
async fn by_id(store: &Store, text: &ListenText) -> Result<Option<Link>, ScrobbleError> {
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
    Ok(None)
}

/// Whether the recording a text names is meant, not the one its id gives. The lengths tell: it runs as
/// long as the text says and the id's doesn't. A text without a length is told by its album and title
/// together, both of which only the named one has.
async fn fits_better(
    store: &Store,
    text: &ListenText,
    named: RecordingId,
    by_id: RecordingId,
) -> Result<bool, ScrobbleError> {
    let (Some(named), Some(by_id)) = (store.recording_facts(named).await?, store.recording_facts(by_id).await?) else {
        return Ok(false);
    };
    if let Some(said) = text.duration {
        let off = |of: Option<DurationMs>| of.map(|d| d.0.abs_diff(said.0));
        return Ok(off(named.length).is_some_and(|d| d <= SAME_LENGTH_MS)
            && off(by_id.length).is_some_and(|d| d > REVIEW_LENGTH_MS));
    }
    let (title, release) = (title_key(text.title()), text.release().map(normalise));
    let on_it = |names: &RecordingNames| {
        release.as_ref().is_some_and(|rel| names.releases.iter().any(|r| normalise(r) == *rel))
    };
    let called_so = |names: &RecordingNames| names.titles.iter().any(|t| title_key(t) == title);
    Ok(on_it(&named.names) && !on_it(&by_id.names) && !called_so(&by_id.names))
}

/// What [`find`] reads of a text: its key (normalised artist, title and release), the submitted
/// recording MBID, the ISRC and the length. Texts equal in these get the same answer from the same library.
type FindKey = (MessyKey, Option<Mbid<Recording>>, Option<Isrc>, Option<DurationMs>);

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
        let k: FindKey = (text.key(), text.recording_mbid, text.isrc.clone(), text.duration);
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

/// Step 4: normalised artist and title, then the release to break ties.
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
        (_, []) => return by_sound(store, text).await,
        (_, many) => {
            // Takes of one song, or one song on several albums.
            let Some(one) = closest(store, text, many.iter().map(|c| c.id)).await? else {
                debug!(candidates = many.len(), title = text.title(), "ambiguous text; left unlinked");
                return Ok(None);
            };
            (one, "artist and title match, and of several this one's album or length")
        }
    };
    Ok(Some(link(who, LinkMethod::LibraryText, why.to_owned())?))
}

/// Songs of about that title compared by their album and length.
const COMPARED: u32 = 120;

/// Step 4 for a song written otherwise: "Harbour - 2002 Remaster" for "Harbour", "Fields" for "The Fields", names in
/// another order. [`heard`] says that it is the same one, and its album or its length has to agree too.
async fn by_sound(store: &Store, text: &ListenText) -> Result<Option<Link>, ScrobbleError> {
    let title = Title::parse(text.title());
    let called = store.recordings_called(title.core(), COMPARED).await?;
    let Some(one) = closest(store, text, called.into_iter()).await? else { return Ok(None) };
    Ok(Some(link(one, LinkMethod::LibraryText, "the same song written otherwise, by its album or length".to_owned())?))
}

/// The one of `songs` that was heard: those on the text's album first, then the nearest in length. `None` when none
/// agrees in either, or nothing tells two of them apart.
async fn closest(
    store: &Store,
    text: &ListenText,
    songs: impl Iterator<Item = RecordingId>,
) -> Result<Option<RecordingId>, ScrobbleError> {
    let mut names = Aliases::default();
    add_library_names(store, text.artist(), &mut names).await?;
    let mut fit = Vec::new();
    for id in songs.take(COMPARED as usize) {
        let Some(facts) = store.recording_facts(id).await? else { continue };
        let song = candidate(&facts);
        if heard(text, &song, &names) != Heard::Same {
            continue;
        }
        let off = text.duration.zip(song.length).map(|(a, b)| a.0.abs_diff(b.0));
        let on_it = same_album(text, &song.releases);
        if on_it || off.is_some_and(|by| by <= LENGTH_GRACE_MS) {
            fit.push((!on_it, off, id));
        }
    }
    fit.sort_by_key(|(elsewhere, off, id)| (*elsewhere, off.unwrap_or(u64::MAX), id.raw()));
    Ok(match fit.as_slice() {
        [(false, None, _), (false, None, _), ..] | [] => None,
        [(_, _, one), ..] => Some(*one),
    })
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

/// Look again at `user`'s links made by an id whose recording isn't as long as the text says, or whose
/// text says no length: the version it names may have come into the library since. Returns how many
/// moved to another recording.
pub async fn relink_by_id(store: &Store, user: UserId) -> Result<u32, ScrobbleError> {
    let mut moved = 0;
    for l in store.links_for_review(user).await? {
        if !matches!(l.method, LinkMethod::Mbid | LinkMethod::Isrc) {
            continue;
        }
        if let (Some(said), Some(has)) = (l.text.duration, store.recording_duration(l.recording).await?)
            && said.0.abs_diff(has.0) <= REVIEW_LENGTH_MS
        {
            continue;
        }
        let Some(found) = find(store, &l.text).await?.filter(|f| f.found.target != l.recording) else { continue };
        let mut tx = store.write().await?;
        moved += u32::from(tx.move_link(user, &l.key, l.recording, &found).await?);
        tx.commit().await?;
    }
    Ok(moved)
}

/// Whether `song` can't be what was heard, whatever row of a provider it was found by: another version of it
/// by its own title (a slowed upload, a cover, a concert), or a song that shares only the end of its title.
/// `said`: what the text calls it, and what MusicBrainz does. One of the very length is what was heard.
pub(crate) fn another_song(
    said: &[(&str, Option<&str>)],
    artist: &str,
    length: Option<DurationMs>,
    song: &RecordingFacts,
) -> bool {
    let names = &song.names;
    let credits: Vec<String> = [artist, names.artist.as_str()]
        .into_iter()
        .chain(names.releases.iter().map(String::as_str))
        .map(str::to_owned)
        .collect();
    let known_as = |title: &str| names.titles.iter().any(|t| !only_ends_alike(title, t, &credits));
    if !names.titles.is_empty() && !said.iter().any(|(title, _)| known_as(title)) {
        return true;
    }
    if let (Some(said), Some(has)) = (length, song.length)
        && said.0.abs_diff(has.0) <= REVIEW_LENGTH_MS
    {
        return false;
    }
    let version = names.titles.first().map_or(RecordingVersion::Original, |t| Title::parse(t).version());
    version != RecordingVersion::Original
        && said.iter().all(|(title, release)| wanted_version(title, *release) != version)
}

/// At this score (and accepted) a link is not judged further.
pub const SURE: f64 = 0.9;

/// What `song` is called and how long it is, to be scored against a text.
pub(super) fn candidate(song: &RecordingFacts) -> Candidate {
    Candidate {
        titles: song.names.titles.clone(),
        artist: song.names.artist.clone(),
        length: song.length,
        releases: song.names.releases.clone(),
    }
}

/// Whether the names, the album and the length say that `song` is not what was heard ([`heard`]).
pub(super) fn is_not_heard(text: &ListenText, song: &RecordingFacts) -> bool {
    let song = candidate(song);
    // Names nearly the same are not the same: "Tide, Pt. 1" for "Tide, Pt. 2" scores high.
    !matching::score(text, &song).clear && heard(text, &song, &Aliases::default()) == Heard::Another
}

/// Whether a link found this way rests on names and may be let go for them. An id is somebody's word for it.
pub(super) const fn rests_on_names(method: LinkMethod) -> bool {
    matches!(method, LinkMethod::Provider | LinkMethod::LibraryText | LinkMethod::MusicBrainz)
}

/// [`is_not_heard`] for a song of the library.
pub(super) async fn is_not_heard_as(store: &Store, text: &ListenText, song: RecordingId) -> Result<bool, StoreError> {
    Ok(store.recording_facts(song).await?.is_some_and(|song| is_not_heard(text, &song)))
}

/// Whether a provider's row that got its place as `song` is not what `text` says was heard: [`is_not_heard`], or
/// [`another_song`] with what MusicBrainz said of it.
fn is_another(text: &ListenText, known: Option<&MbCached>, song: &RecordingFacts) -> bool {
    let mut said = vec![(text.title(), text.release())];
    if let Some(MbCached::Matched { hit, .. }) = known {
        said.push((hit.title.as_str(), None));
    }
    is_not_heard(text, song) || another_song(&said, text.artist(), text.duration, song)
}

/// [`is_another`] for a song of the library.
pub(crate) async fn is_another_song(
    store: &Store,
    text: &ListenText,
    known: Option<&MbCached>,
    song: RecordingId,
) -> Result<bool, StoreError> {
    Ok(store.recording_facts(song).await?.is_some_and(|song| is_another(text, known, &song)))
}

/// Look again at the links of `user`'s that rest on names: one to another song or another take is let go, and
/// the text looked up anew. The same rules stand before every new link, so it doesn't come back. Returns how
/// many were.
pub async fn drop_other_songs(store: &Store, user: UserId) -> Result<u32, ScrobbleError> {
    let songs = store.facts_for_review(user).await?;
    let mut dropped = 0;
    for l in store.links_for_review(user).await?.iter().filter(|l| rests_on_names(l.method)) {
        let Some(song) = songs.get(&l.recording) else { continue };
        let another = if l.method == LinkMethod::Provider {
            is_another(&l.text, store.mb_cached(&l.key).await?.as_ref(), song)
        } else {
            is_not_heard(&l.text, song)
        };
        if !another {
            continue;
        }
        let mut tx = store.write().await?;
        dropped += u32::from(tx.drop_link(user, &l.key, l.recording).await?);
        tx.commit().await?;
    }
    Ok(dropped)
}

/// [`link_unlinked`] for every user with listens: run after each finished scan, as new
/// recordings may match texts that found nothing before; unlinked likes too, and links by an id that
/// names another version ([`relink_by_id`]); links to another song go first ([`drop_other_songs`]). Returns how many keys and likes were linked.
pub async fn link_unlinked_all(store: &Store, page: u32) -> Result<u32, ScrobbleError> {
    let mut linked = 0;
    for user in store.users_with_listens().await? {
        let dropped = drop_other_songs(store, user).await?;
        if dropped > 0 {
            info!(dropped, "resolver: listens let go of a song that wasn't the one heard");
        }
        linked += link_unlinked(store, user, page).await?;
        let moved = relink_by_id(store, user).await?;
        if moved > 0 {
            info!(moved, "resolver: listens moved from the version their id names to the one played");
        }
        linked += moved;
    }
    // Likes of tracks that weren't in the library (Last.fm loves, LB feedback by MBID).
    for user in store.users_with_unlinked_likes().await? {
        let n = super::likes::link_unlinked_likes(store, user, page).await?;
        info!(linked = n, "resolver: linked unlinked likes");
        linked += n;
    }
    Ok(linked)
}
