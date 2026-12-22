//! Link management: Alistral's `unlinked` and `wrong-mapping` tools as use cases behind the
//! native API and `chorusd listens …` (docs/design/SCROBBLES.md §Link management).
//!
//! * [`Scrobbles::unlinked`]: keys without a link, most listened first, with MusicBrainz's cached
//!   answer when it was asked.
//! * [`Scrobbles::suspicious`]: automatic links whose text doesn't read like the recording they
//!   point at (Alistral compares "artist title" with Sørensen–Dice and flags anything below 1; we
//!   score with `chorus_domain::matching`, so the length counts too), worst first. A person's
//!   links are never listed: confirming a link (linking it manually to the same recording) is
//!   how one is taken off the list, like Alistral's whitelist.
//! * [`Scrobbles::link_key`] / [`Scrobbles::unlink_key`]: a person's decision, applied to every
//!   listen and like with the key; the change log tells the clients.
//! * [`Scrobbles::resolve_now`]: run the library resolver over the user's unlinked keys and
//!   likes, and wake the MusicBrainz sweep if it is on.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use chorus_domain::id::{RecordingId, UserId};
use chorus_domain::link::TextState;
use chorus_domain::listen::MessyKey;
use chorus_domain::matching::{self, Candidate, Score};
use chorus_store::{RecordingFacts, Relinked, ReviewLink, TextProgress, UnlinkedGroup};
use tracing::info;

use super::{ScrobbleError, Scrobbles, likes, resolve};

/// Below this score a link is listed as possibly wrong (unless the caller asks otherwise).
pub const SUSPICIOUS_BELOW: f64 = 0.9;
/// Keys and likes the on-demand resolver reads at a time.
const RESOLVE_PAGE: u32 = 10_000;

/// A link that may be wrong: the link, what it points at, and how the text scores against it.
#[derive(Debug, Clone, PartialEq)]
pub struct Suspect {
    pub link: ReviewLink,
    pub recording: RecordingFacts,
    pub score: Score,
}

/// What [`Scrobbles::resolve_now`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolveReport {
    /// Keys and likes linked by the library resolver now.
    pub linked: u32,
    /// Whether the MusicBrainz sweep was woken (it is off unless the server enables it).
    pub musicbrainz: bool,
}

/// How a listen's text scores against a library recording.
pub fn score_against(link: &ReviewLink, facts: &RecordingFacts) -> Score {
    let c = Candidate {
        titles: facts.names.titles.clone(),
        artist: facts.names.artist.clone(),
        length: facts.length,
        releases: facts.names.releases.clone(),
    };
    matching::score(&link.text, &c)
}

impl Scrobbles {
    /// `user`'s unlinked keys in `state` (`None`: all), most listened first, and how far all are.
    pub async fn unlinked(
        &self,
        user: UserId,
        state: Option<TextState>,
        limit: u32,
        offset: u32,
    ) -> Result<(Vec<UnlinkedGroup>, TextProgress), ScrobbleError> {
        let groups = self.store.unlinked_groups(user, state, limit, offset).await?;
        Ok((groups, self.store.text_progress(user).await?))
    }

    /// Automatic links scoring below `below`, or not accepted by the matcher at all, worst
    /// first (then most listened), at most `limit`. A clear match ([`Score::clear`]) is never asked
    /// about (owner, 2026-12-14).
    pub async fn suspicious(&self, user: UserId, below: f64, limit: usize) -> Result<Vec<Suspect>, ScrobbleError> {
        let mut facts: HashMap<RecordingId, Option<RecordingFacts>> = HashMap::new();
        let mut out = Vec::new();
        for link in self.store.links_for_review(user).await? {
            if let Entry::Vacant(e) = facts.entry(link.recording) {
                e.insert(self.store.recording_facts(link.recording).await?);
            }
            let Some(Some(f)) = facts.get(&link.recording) else { continue };
            let score = score_against(&link, f);
            if !score.clear && (score.value < below || !score.accepted()) {
                out.push(Suspect { link, recording: f.clone(), score });
            }
        }
        out.sort_by(|a, b| a.score.value.total_cmp(&b.score.value).then(b.link.listens.cmp(&a.link.listens)));
        out.truncate(limit);
        Ok(out)
    }

    /// A person links `key` to `recording`. `None` when the user has nothing with that key.
    pub async fn link_key(
        &self,
        user: UserId,
        key: &MessyKey,
        recording: RecordingId,
        who: &str,
    ) -> Result<Option<Relinked>, ScrobbleError> {
        let facts =
            self.store.recording_facts(recording).await?.ok_or(ScrobbleError::UnknownRecording(recording.raw()))?;
        let why = format!(
            "linked by {who} to “{} – {}”",
            facts.names.artist,
            facts.names.titles.first().map_or("", String::as_str)
        );
        let mut tx = self.store.write().await?;
        let done = tx.link_manually(user, key, recording, &why).await?;
        tx.commit().await?;
        if let Some(d) = &done {
            self.likes_moved(d);
            info!(
                user = user.raw(),
                key = key.as_str(),
                recording = recording.raw(),
                listens = d.listens,
                likes = d.likes,
                "key linked by hand"
            );
        }
        Ok(done)
    }

    /// Likes that moved are news for the services that get them.
    fn likes_moved(&self, done: &Relinked) {
        if done.likes > 0 {
            self.outbox_wake.notify_one();
        }
    }

    /// A person removes `key`'s link; with `keep`, the resolver won't link it again until a
    /// person does. `None` when the user has nothing with that key.
    pub async fn unlink_key(
        &self,
        user: UserId,
        key: &MessyKey,
        keep: bool,
    ) -> Result<Option<Relinked>, ScrobbleError> {
        let mut tx = self.store.write().await?;
        let done = tx.unlink(user, key, keep).await?;
        tx.commit().await?;
        if let Some(d) = &done {
            self.likes_moved(d);
            info!(
                user = user.raw(),
                key = key.as_str(),
                keep,
                listens = d.listens,
                likes = d.likes,
                "key unlinked by hand"
            );
        }
        Ok(done)
    }

    /// Run the library resolver over `user`'s unlinked keys and likes now, and wake the
    /// MusicBrainz sweep (if the server runs one).
    pub async fn resolve_now(&self, user: UserId) -> Result<ResolveReport, ScrobbleError> {
        let mut linked = resolve::link_unlinked(&self.store, user, RESOLVE_PAGE).await?;
        linked += likes::link_unlinked_likes(&self.store, user, RESOLVE_PAGE).await?;
        let musicbrainz = self.musicbrainz_enabled();
        if musicbrainz {
            self.musicbrainz_wake.notify_one();
        }
        if linked > 0 {
            self.outbox_wake.notify_one();
        }
        Ok(ResolveReport { linked, musicbrainz })
    }
}
