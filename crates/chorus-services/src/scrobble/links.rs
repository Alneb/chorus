//! Link management: Alistral's `unlinked` and `wrong-mapping` tools as use cases behind the
//! native API and `chorusd listens …` (docs/design/SCROBBLES.md §Link management).
//!
//! * [`Scrobbles::unlinked`]: keys without a link, most listened first, with MusicBrainz's cached
//!   answer when it was asked.
//! * [`Scrobbles::suspicious`]: automatic links whose text doesn't read like the recording they
//!   point at (Alistral compares "artist title" with Sørensen–Dice and flags anything below 1; we
//!   score with `chorus_domain::matching`, so the length counts too), worst first. One that
//!   `chorus_domain::stream_match::heard` settles either way is no question. A person's
//!   links are never listed: confirming a link (linking it manually to the same recording) is
//!   how one is taken off the list, like Alistral's whitelist.
//! * [`Scrobbles::link_key`] / [`Scrobbles::unlink_key`]: a person's decision, applied to every
//!   listen and like with the key; the change log tells the clients.
//! * [`Scrobbles::resolve_now`]: run the library resolver over the user's unlinked keys and
//!   likes, and wake the MusicBrainz sweep if it is on.

use std::collections::HashMap;

use chorus_domain::id::{RecordingId, UserId};
use chorus_domain::link::TextState;
use chorus_domain::listen::{ListenText, MessyKey};
use chorus_domain::matching::{self, Candidate, Score};
use chorus_domain::stream_match::{Aliases, Heard, heard, same_artist_with};
use chorus_store::{Reached, RecordingFacts, Relinked, ReviewLink, StoredLink, TextProgress, UnlinkedGroup};
use tracing::info;

use super::judged::{self, Judged};
use super::{ScrobbleError, Scrobbles, likes, resolve};

/// Below this score a link is listed as possibly wrong (unless the caller asks otherwise).
pub const SUSPICIOUS_BELOW: f64 = resolve::SURE;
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
    /// about (owner, 2026-12-14), nor one the names, the album and the length settle ([`heard`]): the same song
    /// written otherwise, or another one, whose link goes when they are next looked at
    /// ([`resolve::drop_other_songs`]).
    pub async fn suspicious(&self, user: UserId, below: f64, limit: usize) -> Result<Vec<Suspect>, ScrobbleError> {
        let facts = self.store.facts_for_review(user).await?;
        let known = self.judged.of(user);
        let (mut now, mut out) = (HashMap::new(), Vec::new());
        for link in self.store.links_for_review(user).await? {
            let Some(f) = facts.get(&link.recording) else { continue };
            let song = resolve::candidate(f);
            let of = judged::key(&link.text, &song);
            let seen = known.get(&of).copied();
            if seen.is_none() {
                // Thousands after a start: the other requests get their turn in between.
                tokio::task::yield_now().await;
            }
            let judged = now.entry(of).or_insert_with(|| seen.unwrap_or_else(|| Judged::new(&link.text, &song)));
            if judged.clear || (judged.value >= below && judged.accepted) {
                continue;
            }
            let first = judged.heard(&link.text, &song);
            match self.judge(&link, &song, first).await? {
                Heard::Same => {}
                Heard::Another if resolve::rests_on_names(link.method) => {}
                Heard::Another | Heard::Unsure => {
                    let score = matching::score(&link.text, &song);
                    out.push(Suspect { link, recording: f.clone(), score });
                }
            }
        }
        self.judged.keep(user, now);
        out.sort_by(|a, b| a.score.value.total_cmp(&b.score.value).then(b.link.listens.cmp(&a.link.listens)));
        out.truncate(limit);
        Ok(out)
    }

    /// [`heard`], which said `first` of the names as they stand; what else the artist is called is looked up only
    /// where their names differ.
    async fn judge(&self, link: &ReviewLink, song: &Candidate, first: Heard) -> Result<Heard, ScrobbleError> {
        if first != Heard::Unsure
            || same_artist_with(link.text.artist(), std::slice::from_ref(&song.artist), &Aliases::default())
        {
            return Ok(first);
        }
        let known = self.store.mb_cached(&link.key).await?;
        let names = self.names_for(&link.text, known.as_ref()).await?;
        Ok(heard(&link.text, song, &names))
    }

    /// Let go of everybody's links to another song than was heard ([`resolve::drop_other_songs`]): a new version
    /// may judge the old ones otherwise. What the library has for the texts without a song is linked at once, by the
    /// same rules. Returns how many went, and how many came.
    pub async fn judge_links_again(&self) -> Result<(u32, u32), ScrobbleError> {
        let (mut gone, mut came) = (0, 0);
        for user in self.store.users_with_listens().await? {
            gone += resolve::drop_other_songs(&self.store, user).await?;
            came += resolve::link_unlinked(&self.store, user, RESOLVE_PAGE).await?;
            // The list to check then opens at once.
            self.suspicious(user, SUSPICIOUS_BELOW, 0).await?;
        }
        Ok((gone, came))
    }

    /// The song a text means to `user`: the one their listens of it are linked to, else the one the library
    /// is sure of. Nothing is kept.
    pub async fn song_named(&self, user: UserId, text: &ListenText) -> Result<Option<RecordingId>, ScrobbleError> {
        if let Some(link) = self.store.link_of(user, &text.key()).await? {
            return Ok(Some(link.recording));
        }
        let Some(found) = resolve::find(&self.store, text).await?.map(|l| l.found.target) else { return Ok(None) };
        let told = self.store.told_of(Reached::Recording, vec![found.raw()]).await?;
        Ok(told.first().map(|_| found))
    }

    /// What `user`'s listens of a text are linked to, and how.
    pub async fn link_of(&self, user: UserId, key: &MessyKey) -> Result<Option<StoredLink>, ScrobbleError> {
        Ok(self.store.link_of(user, key).await?)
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
        self.relinked(user, key, done.as_ref(), "linked");
        Ok(done)
    }

    /// Say what a person did with a link; likes that moved are news for the services that get them.
    fn relinked(&self, user: UserId, key: &MessyKey, done: Option<&Relinked>, how: &str) {
        let Some(d) = done else { return };
        if d.likes > 0 || d.others > 0 {
            self.outbox_wake.notify_one();
        }
        info!(
            user = user.raw(),
            key = key.as_str(),
            listens = d.listens,
            likes = d.likes,
            others = d.others,
            how,
            "a key's link was changed by hand"
        );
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
        self.relinked(user, key, done.as_ref(), if keep { "unlinked for good" } else { "unlinked" });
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
