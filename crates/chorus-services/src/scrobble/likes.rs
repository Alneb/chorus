//! Likes and listen deletes: the use cases behind Subsonic `star`/`unstar`, ListenBrainz
//! feedback and `delete-listen`, Last.fm `track.love`/`track.unlove` and the native API
//! (docs/design/SCROBBLES.md §Likes, §Deletes).
//!
//! A like target is made concrete here: a recording when the library has it (directly, through
//! the listen link of its text, or by the resolver), else the text or MBID the client named.
//! The store keeps the row, logs the change and queues the feedback jobs in one transaction;
//! the outbox task is then woken so the services hear about it soon.

use chorus_domain::id::{ArtistId, ListenId, PlaylistId, RecordingId, ReleaseId, TrackId, UserId};
use chorus_domain::like::{Feeling, LikeTarget, after_unstar};
use chorus_domain::listen::{ListenText, MessyKey};
use chorus_domain::playlist::{EntryHints, EntryMatch};
use chorus_domain::rating::{Stars, Target};
use chorus_store::{DeletedListen, LikeKey, Mark, Store, UnlinkedLike};
use tracing::info;

use super::{ScrobbleError, Scrobbles, resolve};

/// What [`Scrobbles::like_playlist`] did, counted by entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlaylistLikes {
    /// Newly loved.
    pub liked: u32,
    /// Loved already, or hated (a hate is the person's own word and stays).
    pub kept: u32,
    /// Without a title and artist to name them by.
    pub skipped: u32,
}

/// What setting a like did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LikeResult {
    /// The library recording it is about, if chorus knows it.
    pub recording: Option<RecordingId>,
    pub before: Option<Feeling>,
    pub after: Option<Feeling>,
    /// False when the feeling was already that (nothing logged or forwarded).
    pub changed: bool,
}

/// What rating a track did ([`Scrobbles::rate_track`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RatingResult {
    /// False when the track already had that rating.
    pub rating_changed: bool,
    /// What the rating did to love/hate (5 → love, 1 → hate, 2–4 → cleared); `None` when the
    /// rating was cleared (the feeling is left alone).
    pub like: Option<LikeResult>,
}

impl Scrobbles {
    /// The store's key for a target: the recording when chorus can find it, plus the text and
    /// MBID that identify it outside the library.
    async fn like_key(&self, user: UserId, target: LikeTarget) -> Result<LikeKey, ScrobbleError> {
        let store = &self.store;
        Ok(match target {
            LikeTarget::Recording(r) => {
                // A guest's love goes out under the names they know (design/GUESTS.md).
                let known = store.guest_tracks(user, &[r]).await?.remove(&r).map(|t| t.song);
                let text = match known.and_then(|s| ListenText::new(&s.artist, &s.title, s.album.as_deref()).ok()) {
                    Some(text) => text,
                    None => store.recording_text(r).await?.ok_or(ScrobbleError::UnknownRecording(r.raw()))?,
                };
                LikeKey { recording: Some(r), recording_mbid: text.recording_mbid, text: Some(text) }
            }
            LikeTarget::Text(text) => {
                let text = *text;
                let recording = match store.link_of(user, &text.key()).await? {
                    Some(link) => Some(link.recording),
                    None => resolve::find(store, &text).await?.map(|l| l.found.target),
                };
                LikeKey { recording, recording_mbid: text.recording_mbid, text: Some(text) }
            }
            LikeTarget::Mbid(m) => match store.recording_by_mbid(m).await? {
                Some(r) => {
                    let text = store.recording_text(r).await?;
                    LikeKey { recording: Some(r), text, recording_mbid: Some(m) }
                }
                // A love by its id only may have its names or its song by now.
                None => store.like_with_mbid(user, m).await?.unwrap_or(LikeKey {
                    recording: None,
                    text: None,
                    recording_mbid: Some(m),
                }),
            },
        })
    }

    /// Set how `user` feels about `target` (`None` clears it).
    pub async fn set_like(
        &self,
        user: UserId,
        target: LikeTarget,
        wish: Option<Feeling>,
    ) -> Result<LikeResult, ScrobbleError> {
        self.change_like(user, target, |_| wish).await
    }

    /// Love every song of `playlist` (one `user` may see) in one transaction: a song in the
    /// library by its recording, any other by its title and artist (linked when it arrives, as an
    /// old Last.fm love is). The owner, 2026-12-13: their all-time-hits playlist "should be likes".
    /// `forward` false keeps them here: brought-in likes would reach ListenBrainz and Last.fm as a
    /// flood of loves.
    pub async fn like_playlist(
        &self,
        user: UserId,
        playlist: PlaylistId,
        forward: bool,
    ) -> Result<PlaylistLikes, ScrobbleError> {
        let mut keys = Vec::new();
        let mut done = PlaylistLikes::default();
        for entry in self.store.playlist_entries(user, playlist).await? {
            let key = match entry_target(entry.matched, &entry.hints) {
                Some(LikeTarget::Recording(song)) => match self.like_key(user, LikeTarget::Recording(song)).await {
                    // Its last copy is gone from the library: the entry still says what it is.
                    Err(ScrobbleError::UnknownRecording(_)) => named(&entry.hints).map(|text| LikeKey {
                        recording: Some(song),
                        recording_mbid: text.recording_mbid,
                        text: Some(text),
                    }),
                    key => Some(key?),
                },
                Some(target) => Some(self.like_key(user, target).await?),
                None => None,
            };
            match key {
                Some(key) => keys.push(key),
                None => done.skipped += 1,
            }
        }
        let mut tx = self.store.write().await?;
        for key in &keys {
            if tx.feeling_of(user, key).await?.is_some() {
                done.kept += 1;
                continue;
            }
            let set = if forward {
                tx.set_like(user, key, Some(Feeling::Love)).await?
            } else {
                tx.set_like_here_only(user, key, Some(Feeling::Love)).await?
            };
            if let (true, Some(song)) = (set.changed, key.recording) {
                tx.own_loved(user, song).await?;
            }
            done.liked += u32::from(set.changed);
        }
        tx.commit().await?;
        if forward && done.liked > 0 {
            self.outbox_wake.notify_one();
        }
        info!(user = user.raw(), playlist = playlist.raw(), ?done, forward, "a playlist's songs liked");
        Ok(done)
    }

    /// "No longer loved" (Subsonic `unstar`, Last.fm `track.unlove`): clears a love, leaves a
    /// hate (`after_unstar`), decided inside the write transaction.
    pub async fn unlove(&self, user: UserId, target: LikeTarget) -> Result<LikeResult, ScrobbleError> {
        self.change_like(user, target, after_unstar).await
    }

    /// Take back one of `user`'s own mark changes (`/api/me/journal`, `mark.rs`). A like is
    /// set back with its full key, so its sinks hear about it as about any like.
    pub async fn undo_mark(&self, user: UserId, event: i64) -> Result<i64, ScrobbleError> {
        let key = match self.store.own_mark(user, event).await? {
            Mark::Like { recording, .. } => Some(self.like_key(user, LikeTarget::Recording(recording)).await?),
            _ => None,
        };
        let mut tx = self.store.write().await?;
        let new = tx.undo_mark(user, event, key.as_ref()).await?;
        tx.commit().await?;
        if key.is_some() {
            self.outbox_wake.notify_one();
        }
        info!(user = user.raw(), event, undone_by = new, "own mark undone");
        Ok(new)
    }

    /// Subsonic `star` (`on`) or `unstar` of a library track.
    pub async fn star_track(&self, user: UserId, track: TrackId, on: bool) -> Result<LikeResult, ScrobbleError> {
        let recording = self.store.recording_of_track(track).await?.ok_or(ScrobbleError::UnknownTrack(track.raw()))?;
        let target = LikeTarget::Recording(recording);
        if on { self.set_like(user, target, Some(Feeling::Love)).await } else { self.unlove(user, target).await }
    }

    /// Subsonic `setRating` of a library track (`None` clears the rating): [`Self::rate_recording`]
    /// on its recording.
    pub async fn rate_track(
        &self,
        user: UserId,
        track: TrackId,
        stars: Option<Stars>,
    ) -> Result<RatingResult, ScrobbleError> {
        let recording = self.store.recording_of_track(track).await?.ok_or(ScrobbleError::UnknownTrack(track.raw()))?;
        self.rate_recording(user, recording, stars).await
    }

    /// Rate a recording (`None` clears the rating). **The rating wins over love/hate** (owner,
    /// 2026-12-11; `Stars::feeling_after_rating`): 5★ loves, 1★ hates, 2–4★ clear love and hate,
    /// in the same write transaction as the rating. Clearing the rating leaves the feeling alone.
    /// A feeling that changed is forwarded like any like. Every rating path for a song (native
    /// API, Subsonic) comes through here, so they can't disagree.
    pub async fn rate_recording(
        &self,
        user: UserId,
        recording: RecordingId,
        stars: Option<Stars>,
    ) -> Result<RatingResult, ScrobbleError> {
        let key = match stars {
            Some(_) => Some(self.like_key(user, LikeTarget::Recording(recording)).await?),
            None => None,
        };
        let mut tx = self.store.write().await?;
        let rating_changed = tx.set_rating(user, Target::Recording(recording), stars).await?;
        let like = match (&key, stars) {
            (Some(key), Some(stars)) => {
                let wish = stars.feeling_after_rating();
                let set = tx.set_like(user, key, wish).await?;
                if set.changed && wish == Some(Feeling::Love) {
                    tx.own_loved(user, recording).await?;
                }
                Some(LikeResult { recording: Some(recording), before: set.before, after: wish, changed: set.changed })
            }
            _ => None,
        };
        tx.commit().await?;
        if let Some(l) = like.as_ref().filter(|l| l.changed) {
            self.outbox_wake.notify_one();
            info!(user = user.raw(), recording = recording.raw(), before = ?l.before, after = ?l.after, "like set by a rating");
        }
        Ok(RatingResult { rating_changed, like })
    }

    /// Resolve the target, then set the feeling `decide` picks from the current one.
    async fn change_like(
        &self,
        user: UserId,
        target: LikeTarget,
        decide: impl FnOnce(Option<Feeling>) -> Option<Feeling>,
    ) -> Result<LikeResult, ScrobbleError> {
        let key = self.like_key(user, target).await?;
        let mut tx = self.store.write().await?;
        let wish = decide(tx.feeling_of(user, &key).await?);
        let set = tx.set_like(user, &key, wish).await?;
        if let (true, Some(Feeling::Love), Some(song)) = (set.changed, wish, key.recording) {
            tx.own_loved(user, song).await?;
        }
        tx.commit().await?;
        if set.changed {
            self.outbox_wake.notify_one();
            info!(user = user.raw(), recording = ?key.recording.map(chorus_domain::id::Id::raw), ?wish, "like set");
        }
        Ok(LikeResult { recording: key.recording, before: set.before, after: wish, changed: set.changed })
    }

    /// A text of `user`'s for a key (ListenBrainz clients name a track by the MSID chorus gave
    /// them, which is its key): from a stored listen, or from what is playing now.
    pub async fn text_for_key(&self, user: UserId, key: &MessyKey) -> Result<Option<ListenText>, ScrobbleError> {
        if let Some(t) = self.store.text_of_key(user, key).await? {
            return Ok(Some(t));
        }
        Ok(self.now_playing(user, super::now()).map(|np| np.text).filter(|t| t.key() == *key))
    }

    /// Subsonic `star`/`unstar` of an album. Not forwarded (neither service has album loves).
    pub async fn star_album(&self, user: UserId, release: ReleaseId, on: bool) -> Result<bool, ScrobbleError> {
        let mut tx = self.store.write().await?;
        let changed = tx.star_album(user, release, on).await?;
        tx.commit().await?;
        Ok(changed)
    }

    /// Subsonic `star`/`unstar` of an artist. Not forwarded.
    pub async fn star_artist(&self, user: UserId, artist: ArtistId, on: bool) -> Result<bool, ScrobbleError> {
        let mut tx = self.store.write().await?;
        let changed = tx.star_artist(user, artist, on).await?;
        tx.commit().await?;
        Ok(changed)
    }

    /// Delete one of `user`'s listens; ListenBrainz is asked to delete it too if it had it.
    /// `None` if the user has no such listen.
    pub async fn delete_listen(&self, user: UserId, listen: ListenId) -> Result<Option<DeletedListen>, ScrobbleError> {
        let mut tx = self.store.write().await?;
        let done = tx.delete_listen(user, listen).await?;
        tx.commit().await?;
        if let Some(d) = &done {
            if !d.deleting_at.is_empty() {
                self.outbox_wake.notify_one();
            }
            info!(user = user.raw(), listen = listen.raw(), deleting_at = ?d.deleting_at, kept_at = ?d.kept_at, "listen deleted");
        }
        Ok(done)
    }
}

/// Link `user`'s unlinked likes whose track the library now has (by MBID, by the link of their
/// text, or by the resolver), unless a person keeps its text unlinked. Run after each scan.
/// Read `page` at a time. Returns how many were linked.
pub async fn link_unlinked_likes(store: &Store, user: UserId, page: u32) -> Result<u32, ScrobbleError> {
    let (mut linked, mut after) = (0, 0);
    loop {
        let likes = store.unlinked_likes(user, after, page).await?;
        linked += link_likes(store, user, &likes).await?;
        match likes.last() {
            Some(last) if likes.len() >= page as usize => after = last.id,
            _ => return Ok(linked),
        }
    }
}

/// Those of `likes` whose track the library has are linked. Returns how many.
async fn link_likes(store: &Store, user: UserId, likes: &[UnlinkedLike]) -> Result<u32, ScrobbleError> {
    let mut linked = 0;
    for like in likes {
        let mut found = match like.recording_mbid {
            Some(m) => store.recording_by_mbid(m).await?,
            None => None,
        };
        if found.is_none()
            && let Some(text) = &like.text
        {
            found = match store.link_of(user, &text.key()).await? {
                Some(l) => Some(l.recording),
                None => resolve::find(store, text).await?.map(|l| l.found.target),
            };
        }
        if let Some(r) = found {
            let mut tx = store.write().await?;
            // A person's "keep unlinked" on the like's text holds here too (link_like_found).
            if tx.link_like_found(user, like.id, r).await? {
                linked += 1;
            }
            tx.commit().await?;
        }
    }
    Ok(linked)
}

/// What a playlist entry names: its recording, else its title and artist (with the MBID if any).
fn entry_target(matched: EntryMatch, hints: &EntryHints) -> Option<LikeTarget> {
    if let EntryMatch::Resolved(recording) = matched {
        return Some(LikeTarget::Recording(recording));
    }
    named(hints).map(|text| LikeTarget::Text(Box::new(text)))
}

/// The song as its playlist entry names it.
fn named(hints: &EntryHints) -> Option<ListenText> {
    let mut text = ListenText::new(hints.artist.as_deref()?, hints.title.as_deref()?, hints.album.as_deref()).ok()?;
    text.recording_mbid = hints.recording_mbid.as_deref().and_then(|m| chorus_domain::id::Mbid::parse(m).ok());
    Some(text)
}
