//! Scrobbles: the use cases every ingress adapter calls (docs/design/SCROBBLES.md).
//!
//! * [`Scrobbles::submit`]: listens counted by the client (ListenBrainz API, Audioscrobbler,
//!   Subsonic `scrobble`) or imported. Deduplicated by the store, then linked by the [`resolve`]r.
//! * [`Scrobbles::play_events`]: raw events from our own clients; the store judges each play and
//!   this module turns the listens it adds into stored listens.
//! * [`Scrobbles::library_listen`]: a play of one of our tracks reported as counted (Subsonic).
//! * Now playing: kept in memory per user ([`NowPlaying`]); it means nothing after a restart. A
//!   new track is also handed to [`Scrobbles::forward_now_playing`]'s receiver (best effort, never
//!   queued: a full channel drops the report).
//! * [`reports`]: apps that report their position (Jellyfin's, OpenSubsonic's), turned into events.
//! * [`apps`]: what such apps play now, and telling them what to do.
//! * [`outbox`]: delivery to ListenBrainz/Last.fm through the [`outbox::ScrobbleSink`] seam.
//!   [`Scrobbles::outbox_wake`] is notified whenever a forwarded listen is stored, so the
//!   delivery task doesn't have to wait for its timer.
//! * [`likes`]: love/hate per recording (Subsonic stars, ListenBrainz feedback, Last.fm loves,
//!   the native API) and listen deletes, both mirrored to the services through the outbox.
//! * [`links`]: link management (unlinked and possibly wrong links, a person's link or unlink).
//! * [`musicbrainz`]: the resolver's MusicBrainz step, a background sweep, off by default;
//!   [`Scrobbles::musicbrainz_wake`] asks it for a pass now.

pub mod apps;
mod guesses;
pub mod likes;
pub mod links;
mod loves_by_id;
pub mod musicbrainz;
mod origin;
pub mod outbox;
pub mod reports;
pub mod resolve;
pub mod streams;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use chorus_domain::id::{DeviceId, ListenId, TrackId, UserId};
use chorus_domain::listen::{ListenOrigin, ListenText, NewListen, PlayEvent, PlayId, split_listen_at};
use chorus_domain::time::{DurationMs, UnixMs};
use chorus_store::{ListenInsert, PlayHeader, PlayRefusal, Store, StoreError, TrackListenFacts};
use thiserror::Error;
use tokio::sync::{Notify, mpsc};
use tracing::{debug, info, warn};

#[derive(Debug, Error)]
pub enum ScrobbleError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("track {0} is not in the library")]
    UnknownTrack(i64),
    #[error("recording {0} is not in the library")]
    UnknownRecording(i64),
    #[error("{0}")]
    Refused(&'static str),
    /// A link without a usable reason (a bug in the resolver's wording).
    #[error(transparent)]
    Why(#[from] chorus_domain::why::WhyError),
}

/// Without a known length, a "now playing" report is forgotten after this long.
const NOW_PLAYING_TTL_MS: i64 = 10 * 60 * 1000;

/// What a user is playing right now, as last reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NowPlaying {
    pub text: ListenText,
    pub device: DeviceId,
    pub since: UnixMs,
    /// The song of the library it is, when the report named one.
    pub track: Option<TrackId>,
}

impl NowPlaying {
    /// Still current at `now`: within the track's length (or 10 minutes when unknown).
    fn current(&self, now: UnixMs) -> bool {
        self.lasts_from(self.since, now)
    }

    /// Whether the track, still playing at `heard`, may be playing at `now`.
    fn lasts_from(&self, heard: UnixMs, now: UnixMs) -> bool {
        let ttl = self.text.duration.map_or(NOW_PLAYING_TTL_MS, |d| i64::try_from(d.0).unwrap_or(i64::MAX));
        now.0.saturating_sub(heard.0) <= ttl
    }
}

/// The result of one batch of a play's events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayResult {
    pub play: PlayId,
    pub heard: u64,
    pub ended: bool,
    /// Listens this playthrough has produced in all (with the plays it was handed over from or to).
    pub listens_total: u32,
    /// Listens made by this batch.
    pub new_listens: Vec<ListenId>,
    pub new_events: u32,
}

/// A track that started playing, for the services' "now playing".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NowPlayingReport {
    pub user: UserId,
    pub text: ListenText,
}

/// The scrobble use cases. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Scrobbles {
    store: Store,
    now_playing: Arc<Mutex<HashMap<UserId, NowPlaying>>>,
    outbox_wake: Arc<Notify>,
    now_playing_out: Arc<OnceLock<mpsc::Sender<NowPlayingReport>>>,
    reports: Arc<reports::Reports>,
    apps: Arc<apps::Apps>,
    musicbrainz_on: Arc<AtomicBool>,
    musicbrainz_wake: Arc<Notify>,
}

impl Scrobbles {
    pub fn new(store: Store) -> Self {
        Self {
            store,
            now_playing: Arc::default(),
            outbox_wake: Arc::default(),
            now_playing_out: Arc::default(),
            reports: Arc::default(),
            apps: Arc::default(),
            musicbrainz_on: Arc::default(),
            musicbrainz_wake: Arc::default(),
        }
    }

    /// The MusicBrainz sweep runs (the server turned it on); [`Self::musicbrainz_wake`] reaches it.
    pub fn enable_musicbrainz(&self) {
        self.musicbrainz_on.store(true, Ordering::Relaxed);
    }

    /// Whether a MusicBrainz sweep is running.
    pub fn musicbrainz_enabled(&self) -> bool {
        self.musicbrainz_on.load(Ordering::Relaxed)
    }

    /// Notified when someone asks for resolution now (the sweep's task waits on it).
    pub fn musicbrainz_wake(&self) -> Arc<Notify> {
        self.musicbrainz_wake.clone()
    }

    pub const fn store(&self) -> &Store {
        &self.store
    }

    /// The services over the same store, for an adapter that holds only this handle
    /// (chorus-lb): its reads go through them, never the store.
    pub const fn services(&self) -> crate::Services<'_> {
        crate::Services::new(&self.store)
    }

    /// Notified (one stored permit) whenever a listen that goes to the outbox is stored.
    pub fn outbox_wake(&self) -> Arc<Notify> {
        self.outbox_wake.clone()
    }

    /// Start handing each newly playing track to the returned receiver (at most `capacity`
    /// waiting; more are dropped, as "now playing" is never worth queueing). Only the first call
    /// gets a working receiver.
    pub fn forward_now_playing(&self, capacity: usize) -> mpsc::Receiver<NowPlayingReport> {
        let (tx, rx) = mpsc::channel(capacity.max(1));
        if self.now_playing_out.set(tx).is_err() {
            warn!("now-playing forwarding was already started; this receiver gets nothing");
        }
        rx
    }

    /// Store listens counted elsewhere, all in one transaction (a ListenBrainz `import` is all or
    /// nothing), then try to link the text of the new ones.
    pub async fn submit(&self, listens: &[NewListen]) -> Result<Vec<ListenInsert>, ScrobbleError> {
        self.submit_with(listens, &mut resolve::FindCache::default()).await
    }

    /// [`Self::submit`] with a lookup cache kept across calls (imports: one per run), so each
    /// distinct text is resolved once, not once per listen.
    pub async fn submit_with(
        &self,
        listens: &[NewListen],
        cache: &mut resolve::FindCache,
    ) -> Result<Vec<ListenInsert>, ScrobbleError> {
        self.submit_import(listens, cache, false).await
    }

    /// [`Self::submit_with`] for an import, whose listens stay here unless it asks to `forward` them
    /// (owner: opt-in per import) [G-080]. One already imported without it is then sent on too.
    pub async fn submit_import(
        &self,
        listens: &[NewListen],
        cache: &mut resolve::FindCache,
        forward: bool,
    ) -> Result<Vec<ListenInsert>, ScrobbleError> {
        // Resolve first (reads only), so a link can also catch a duplicate spelled differently.
        let mut found = Vec::with_capacity(listens.len());
        for l in listens {
            // Unlinked texts, and linked ones this listen's MBID or ISRC could link better (Q28).
            let resolve =
                l.recording.is_none()
                    && self.store.link_of(l.user, &l.text.key()).await?.is_none_or(|old| {
                        old.method.upgradable_by(l.text.recording_mbid.is_some(), l.text.isrc.is_some())
                    });
            found.push(if resolve { cache.find(&self.store, &l.text).await? } else { None });
        }
        let mut tx = self.store.write().await?;
        let mut out = Vec::with_capacity(listens.len());
        for (l, link) in listens.iter().zip(&found) {
            let stored = tx.insert_listen(l, None, link.as_ref()).await?;
            if forward && let Some(id) = stored.id() {
                tx.forward_import(id).await?;
            }
            out.push(stored);
        }
        tx.commit().await?;
        let inserted = out.iter().filter(|r| matches!(r, ListenInsert::Inserted(_))).count();
        let forwarded = forward
            || listens.iter().zip(&out).any(|(l, r)| l.origin.forwarded() && matches!(r, ListenInsert::Inserted(_)));
        if forwarded {
            self.outbox_wake.notify_one();
        }
        info!(submitted = listens.len(), inserted, duplicates = listens.len() - inserted, "listens stored");
        if let Some(l) = listens.first() {
            self.clear_now_playing_if(l.user, &l.text);
        }
        Ok(out)
    }

    /// A play of library track `track` that the client counted itself (Subsonic
    /// `scrobble?submission=true`), started at `at`, or reported now at its end when `at` is
    /// `None` ([`estimated_start`]).
    pub async fn library_listen(
        &self,
        user: UserId,
        device: DeviceId,
        track: TrackId,
        at: Option<UnixMs>,
    ) -> Result<ListenInsert, ScrobbleError> {
        let facts = self.store.track_listen_facts(track).await?.ok_or(ScrobbleError::UnknownTrack(track.raw()))?;
        let text = facts.text;
        let at = at.unwrap_or_else(|| estimated_start(now(), text.duration));
        let listen = NewListen {
            user,
            at,
            text,
            origin: ListenOrigin::External { client: device },
            recording: Some(facts.recording),
        };
        Ok(self.submit(std::slice::from_ref(&listen)).await?.remove(0))
    }

    /// The text of a library track (for "now playing" reports of library tracks).
    pub async fn track_text(&self, track: TrackId) -> Result<ListenText, ScrobbleError> {
        Ok(self.store.track_listen_facts(track).await?.ok_or(ScrobbleError::UnknownTrack(track.raw()))?.text)
    }

    /// What a listen of `track` says: the library's names, or, for a guest, the names the song was found
    /// under (design/GUESTS.md). A song the guest never reached is an unknown one.
    async fn facts_for(&self, user: UserId, track: TrackId) -> Result<TrackListenFacts, ScrobbleError> {
        let unknown = || ScrobbleError::UnknownTrack(track.raw());
        let mut facts = self.store.track_listen_facts(track).await?.ok_or_else(unknown)?;
        if self.store.user_by_id(user).await?.is_some_and(|u| u.standing.is_guest()) {
            let mut reached = self.store.guest_tracks(user, &[facts.recording]).await?;
            let song = reached.remove(&facts.recording).ok_or_else(unknown)?.song;
            let mut text = ListenText::new(&song.artist, &song.title, song.album.as_deref()).map_err(|_| unknown())?;
            text.duration = song.duration_ms.map(DurationMs);
            facts.text = text;
        }
        Ok(facts)
    }

    /// Our clients' raw events for one play of `track`, from `device`. Resent events are
    /// ignored; when the play crosses the listen rule (again, for a looped track), the new
    /// listens are stored in the same transaction, stamped from the play's start.
    pub async fn play_events(
        &self,
        user: UserId,
        device: DeviceId,
        play: PlayId,
        track: TrackId,
        events: &[PlayEvent],
    ) -> Result<PlayResult, ScrobbleError> {
        let facts = self.facts_for(user, track).await?;
        let header = PlayHeader { user, device, play, track, duration: facts.text.duration };
        let began = events.iter().map(|e| e.at).min().unwrap_or_else(now);
        let origin = if self.store.has_play(play).await? {
            None
        } else {
            origin::of(&self.store, user, &facts, began, now()).await
        };
        let mut tx = self.store.write().await?;
        let progress = match tx.append_play_events(&header, events).await? {
            Ok(p) => p,
            Err(r) => return Err(ScrobbleError::Refused(refusal(r))),
        };
        if let Some(origin) = origin {
            tx.put_play_origin(play, origin).await?;
        }
        let v = progress.verdict;
        let mut new_listens = Vec::new();
        if progress.listens > progress.emitted
            && let Some(start) = progress.since
        {
            let mut text = facts.text.clone();
            text.page = tx.page_of_play(play).await?;
            for n in progress.emitted..progress.listens {
                let l = NewListen {
                    user,
                    at: split_listen_at(start, n, progress.duration.or(facts.text.duration)),
                    text: text.clone(),
                    origin: ListenOrigin::Played { device },
                    recording: Some(facts.recording),
                };
                match tx.insert_listen(&l, Some(play), None).await? {
                    ListenInsert::Inserted(id) => new_listens.push(id),
                    // Another source (Pano watching the same phone) got there first: one listen.
                    ListenInsert::Duplicate(id) => debug!(listen = id.raw(), "play matched an existing listen"),
                    // The user deleted this listen before (a replayed play): stays deleted.
                    ListenInsert::Tombstoned => debug!("play matched a deleted listen"),
                }
            }
            tx.add_listens_emitted(play, progress.listens - progress.emitted).await?;
        }
        tx.commit().await?;
        if !new_listens.is_empty() {
            self.outbox_wake.notify_one();
        }
        if v.ended.is_some() {
            self.clear_now_playing_if(user, &facts.text);
        } else if let Some(last) = events.iter().map(|e| e.at).max() {
            let playing =
                NowPlaying { text: facts.text, device, since: v.started_at.unwrap_or(last), track: Some(track) };
            // A phone that was offline sends plays of days ago, some without their end: they are
            // not playing now. Judged by the newest event, so one resumed after a long pause is.
            if playing.lasts_from(last, now()) {
                self.set_now_playing(user, playing);
            }
        }
        Ok(PlayResult {
            play,
            heard: v.heard.get(),
            ended: v.ended.is_some(),
            listens_total: progress.listens.max(progress.emitted),
            new_listens,
            new_events: progress.new_events,
        })
    }

    /// Record what `user` is playing. A track that wasn't already the current one is also
    /// forwarded (see [`Self::forward_now_playing`]); repeated reports of the same play are not.
    pub fn set_now_playing(&self, user: UserId, np: NowPlaying) {
        let Ok(mut m) = self.now_playing.lock() else {
            warn!("now-playing map poisoned; report dropped");
            return;
        };
        let new_track = m.get(&user).is_none_or(|old| !old.current(now()) || old.text.key() != np.text.key());
        let text = np.text.clone();
        m.insert(user, np);
        drop(m);
        if new_track && let Some(out) = self.now_playing_out.get() {
            // Best effort: a full channel (the services are slow) drops the report.
            if out.try_send(NowPlayingReport { user, text }).is_err() {
                debug!("now-playing report not forwarded (busy or stopped)");
            }
        }
    }

    /// The song an app only names, without saying where it is in it (Subsonic's `scrobble` with
    /// `submission=false`): playing from now on.
    pub async fn app_names(&self, user: UserId, device: DeviceId, track: TrackId) -> Result<(), ScrobbleError> {
        let facts = self.facts_for(user, track).await?;
        let r = reports::Report {
            track,
            length: facts.text.duration,
            at: None,
            paused: false,
            speed: chorus_domain::time::Speed::default(),
            volume: None,
            kind: reports::ReportKind::Start,
        };
        self.app_said(user, device, r, (facts.recording, facts.text.clone()));
        self.set_now_playing(user, NowPlaying { text: facts.text, device, since: now(), track: Some(track) });
        Ok(())
    }

    /// What `user` is playing at `now`, if still current.
    pub fn now_playing(&self, user: UserId, now: UnixMs) -> Option<NowPlaying> {
        let m = self.now_playing.lock().ok()?;
        m.get(&user).filter(|np| np.current(now)).cloned()
    }

    /// What `user` plays is no longer shown, until something reports again. `client`: only when that client
    /// (its name, without its version) reported it. Whether nothing is left to clear.
    pub fn clear_now_playing(&self, user: UserId, client: Option<&str>) -> bool {
        let Ok(mut m) = self.now_playing.lock() else { return false };
        let theirs = |np: &NowPlaying| {
            let by = np.text.client.as_deref().unwrap_or_default();
            client.is_none_or(|c| by == c || by.strip_prefix(c).is_some_and(|rest| rest.starts_with(' ')))
        };
        if m.get(&user).is_some_and(|np| np.current(now()) && !theirs(np)) {
            return false;
        }
        m.remove(&user);
        true
    }

    /// A listen of the track now playing ends the "now playing".
    fn clear_now_playing_if(&self, user: UserId, text: &ListenText) {
        if let Ok(mut m) = self.now_playing.lock()
            && m.get(&user).is_some_and(|np| np.text.key() == text.key())
        {
            m.remove(&user);
        }
    }
}

const fn refusal(r: PlayRefusal) -> &'static str {
    match r {
        PlayRefusal::OtherDevice => "this play id belongs to another device",
        PlayRefusal::OtherTrack => "this play id was started with another track",
        PlayRefusal::MixedPlays => "events of one play must name that play",
        PlayRefusal::TooManyEvents => {
            "a play holds at most 1000 events (MAX_EVENTS_PER_PLAY); nothing of this batch was stored for it"
        }
    }
}

/// The start of a listen reported without one (Subsonic `scrobble` without `time`): the
/// report comes at the end of the play, so the start is estimated one track length earlier.
pub fn estimated_start(reported: UnixMs, duration: Option<DurationMs>) -> UnixMs {
    let back = duration.map_or(0, |d| i64::try_from(d.0).unwrap_or(0));
    UnixMs(reported.0.saturating_sub(back))
}

/// The current wall-clock time.
pub fn now() -> UnixMs {
    UnixMs::from(std::time::SystemTime::now())
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod links_tests;
