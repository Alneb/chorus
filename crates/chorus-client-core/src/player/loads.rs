//! Songs on their way to the audio backend: finding what plays one, loading the next ahead, and what the
//! backend says of them.

use std::collections::HashSet;
use std::time::Duration;

use chorus_domain::id::TrackUid;
use chorus_domain::listen::EndReason;
use chorus_domain::queue::EntryId;
use chorus_domain::time::Position;
use tokio::task::AbortHandle;
use tracing::{info, warn};

use super::{
    AWAY_FIRST, AWAY_MOST, AWAY_TRIES, Actor, Current, Found, MENDED_MS, NEAR_END_MS, PRELOAD_AGAIN, PRELOAD_WITHIN_MS,
    Playable, Preload, SILENT_AT_MOST, SOUNDS_ON, Skips, Transport,
};
use crate::audio::{BackendEvent, LoadId};

impl Actor {
    /// Resolve a track off the actor's loop, once `wait` has passed; the answer comes back as a message.
    pub(super) fn resolve(&self, load: LoadId, track: TrackUid, wait: Duration) -> AbortHandle {
        let source = self.source.clone();
        let tx = self.resolved_tx.clone();
        tokio::spawn(async move {
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
            let mut found = source.source(track);
            let answer = if let Ok(answer) = tokio::time::timeout(SOUNDS_ON, &mut found).await {
                answer
            } else {
                let _ = tx.send((load, Found::Slow));
                found.await
            };
            let _ = tx.send((load, Found::Source(answer)));
        })
        .abort_handle()
    }

    pub(super) async fn found(&mut self, load: LoadId, found: Found) {
        match found {
            // Only a song just begun has another one before it.
            Found::Slow if self.current.as_ref().is_some_and(|c| c.load == load && !c.loaded && c.play.is_none()) => {
                self.backend.stop();
            }
            Found::Slow => {}
            Found::Source(res) => self.resolved(load, res).await,
            Found::Skips(segments) => self.skips_found(load, segments),
        }
    }

    /// `entry` can't be played ([`Self::error`] is for `why`). Without the server the music goes on with
    /// the next song that is on this device, and when none is it waits for the server, saying so; a server that
    /// is there has other songs. It pauses, or stops, when all of that led nowhere.
    pub(super) async fn cannot_play(&mut self, entry: EntryId, play: bool, why: String) {
        let kept = self.source.kept_while_away().await;
        let next = kept.as_ref().filter(|_| play).and_then(|kept| self.next_of(entry, kept));
        if let Some(next) = next {
            self.start(next, true, EndReason::Error).await;
            self.error = Some("Without the server, only the songs on this device play.".into());
            return;
        }
        let waits = self.current.as_ref().map_or(0, |c| c.waits);
        if play && kept.is_some() && waits < AWAY_TRIES {
            if let Some(cur) = self.current.as_mut() {
                cur.waits += 1;
            }
            self.load_again(self.position(), (AWAY_FIRST * 2u32.saturating_pow(waits)).min(AWAY_MOST));
            self.error = Some(format!("{}. The music goes on when it is back.", why.trim_end_matches('.')));
            return;
        }
        if kept.is_some() {
            // It keeps its place for whoever presses play next, and nobody who paused is told of anything.
            if play {
                self.want(false).await;
                self.failures = self.failures.wrapping_add(1);
            }
            self.rest(self.position());
            self.error = play.then_some(why);
            return;
        }
        self.silent += 1;
        // One song is passed over; several in a row mean that something else is wrong, and running through the
        // queue would only lose the place in it.
        if play
            && self.silent < SILENT_AT_MOST
            && self.after(entry, false).is_some_and(|next| next != entry)
            && let Some(next) = self.advance_from(entry, false)
        {
            self.start(next, true, EndReason::Error).await;
            self.error = Some(why);
            return;
        }
        self.silent = 0;
        self.halt(EndReason::Error).await;
        self.transport = Transport::Stopped;
        self.failures = self.failures.wrapping_add(1);
        self.error = Some(why);
    }

    /// The server is back: the song and the edits that would be tried again in a while are tried now.
    pub(super) fn wait_no_more(&mut self) {
        // Once found, the backend loads it already.
        let sleeps = self.looking.as_ref().is_some_and(|l| !l.is_finished());
        if sleeps && self.current.as_ref().is_some_and(|c| c.waits > 0 && !c.loaded) {
            self.load_again(self.position(), Duration::ZERO);
        }
        if self.retry {
            self.retry = false;
            self.pump();
        }
    }

    /// The current song waits paused at `at`, with nothing loaded: play asks for it again ([`Actor::play`]).
    pub(super) fn rest(&mut self, at: Position) {
        let Some(cur) = self.current.as_mut() else { return };
        (cur.loaded, cur.want_play, cur.start_at, cur.dry) = (false, false, at, false);
        (cur.waits, cur.broke_at) = (0, None);
        if self.preload.take().is_some_and(|p| p.handed) {
            self.backend.cancel_preload();
        }
        self.silent = 0;
        self.transport = Transport::Paused;
    }

    /// The first entry after `entry` whose track is one of `these`.
    pub(super) fn next_of(&self, entry: EntryId, these: &HashSet<TrackUid>) -> Option<EntryId> {
        let mut at = entry;
        for _ in 1..self.queue.entries().len() {
            at = self.after(at, false)?;
            if self.track_of(at).is_some_and(|t| these.contains(&t)) {
                return Some(at);
            }
        }
        None
    }

    pub(super) async fn resolved(&mut self, load: LoadId, res: Result<Playable, String>) {
        if let Some(cur) = self.current.as_mut().filter(|c| c.load == load && !c.loaded) {
            match res {
                Ok(found) => {
                    if let Some(b) = &mut cur.begin {
                        b.found(tokio::time::Instant::now(), &found);
                    }
                    cur.skips.duration = found.duration;
                    cur.sought = None;
                    if found.duration.is_some_and(|d| cur.start_at.0 + NEAR_END_MS >= d.0) {
                        cur.start_at = Position(0);
                    }
                    let ask = found.streamed.then_some(cur.track);
                    self.backend.describe(load, found.sound);
                    self.backend.load(load, found.source, cur.start_at, cur.want_play);
                    if !cur.want_play {
                        cur.loaded = true;
                        self.transport = Transport::Paused;
                    }
                    if let Some(track) = ask {
                        self.ask_skips(load, track);
                    }
                }
                Err(e) => {
                    warn!(error = %e, "player: the track can't be played");
                    let (entry, play) = (cur.entry, cur.want_play);
                    self.cannot_play(entry, play, e).await;
                }
            }
        } else if let Some(p) = self.preload.as_mut().filter(|p| p.load == load) {
            match res {
                Ok(found) => {
                    self.backend.describe(load, found.sound);
                    self.backend.preload(load, found.source);
                    p.handed = true;
                    p.skips.duration = found.duration;
                    let ask = found.streamed.then_some(p.track);
                    if let Some(track) = ask {
                        self.ask_skips(load, track);
                    }
                }
                Err(_) => self.preload_failed(),
            }
        }
    }

    /// Tried again in a while, and in any case when it becomes current.
    pub(super) fn preload_failed(&mut self) {
        self.preload = None;
        self.preload_rests = Some(self.clock.monotonic() + PRELOAD_AGAIN);
    }

    /// Keep the right entry preloaded for gapless playback, once the end is near.
    pub(super) fn refresh_preload(&mut self) {
        let near = |c: &Current| c.skips.duration.is_none_or(|d| self.position().0 + PRELOAD_WITHIN_MS >= d.0);
        let wanted = match &self.current {
            Some(c) if c.loaded && near(c) => self.after(c.entry, true),
            _ => None,
        };
        if self.preload_rests.is_some_and(|until| self.clock.monotonic() < until) {
            return;
        }
        self.preload_rests = None;
        if self.preload.as_ref().map(|p| p.entry) == wanted {
            return;
        }
        if self.preload.take().is_some_and(|p| p.handed) {
            self.backend.cancel_preload();
        }
        if let Some(entry) = wanted
            && let Some(track) = self.track_of(entry)
        {
            let load = self.new_load();
            self.preload = Some(Preload { load, entry, track, handed: false, skips: Skips::default() });
            self.resolve(load, track, Duration::ZERO);
        }
    }

    pub(super) async fn backend_event(&mut self, ev: BackendEvent) {
        let current = self.current.as_ref().map(|c| c.load);
        match ev {
            BackendEvent::Started { load } if Some(load) == current => self.started().await,
            BackendEvent::Advanced { from, ended_at, load } if Some(from) == current => {
                self.end_play_at(ended_at, EndReason::Completed).await;
                self.took_over(load).await;
            }
            BackendEvent::Ended { load, at } if Some(load) == current => {
                self.end_play_at(at, EndReason::Completed).await;
                self.go_on().await;
            }
            BackendEvent::Failed { load, at, error } if Some(load) == current => self.broke_off(load, at, error).await,
            BackendEvent::Failed { load, .. } if self.preload.as_ref().is_some_and(|p| p.load == load) => {
                self.preload_failed();
            }
            BackendEvent::Dry { load } | BackendEvent::Flows { load } if Some(load) == current => {
                if let Some(c) = self.current.as_mut() {
                    c.dry = matches!(ev, BackendEvent::Dry { .. });
                }
            }
            // About a load that was replaced since: nothing to do (the race LoadIds exist for).
            BackendEvent::Started { .. }
            | BackendEvent::Advanced { .. }
            | BackendEvent::Ended { .. }
            | BackendEvent::Failed { .. }
            | BackendEvent::Dry { .. }
            | BackendEvent::Flows { .. } => {}
        }
    }

    /// The current load began to sound.
    async fn started(&mut self) {
        let Some(c) = self.current.as_mut() else { return };
        c.loaded = true;
        if std::mem::take(&mut c.waits) > 0 {
            self.error = None;
        }
        self.silent = 0;
        let (goes_on, wanted, sought) = (c.play.is_some(), c.want_play, c.sought.take());
        let slow = c.begin.take().filter(|_| wanted).and_then(|b| b.sounds(tokio::time::Instant::now()));
        if let Some(says) = slow {
            info!("player: {says}");
            self.slow.add(&says);
        }
        if let Some(to) = sought {
            self.backend.seek(to);
        }
        if !wanted {
            // Paused while it loaded.
            self.backend.pause();
            self.transport = Transport::Paused;
            return;
        }
        self.transport = Transport::Playing;
        if !goes_on {
            self.begin_play(sought.unwrap_or_else(|| self.backend.position())).await;
        }
        self.refresh_preload();
    }

    /// The current load can't be played any more.
    async fn broke_off(&mut self, load: LoadId, at: Position, error: String) {
        if self.mend(load, at, &error).await {
            return;
        }
        // Paused in the middle: nobody waits for it, and whoever comes back finds it where it was.
        if self.current.as_ref().is_some_and(|c| !c.want_play && c.play.is_some()) {
            warn!(error, at = at.0, "player: the song broke off while it was paused");
            self.rest(at);
            return;
        }
        self.end_play_at(at, EndReason::Error).await;
        if let Some((entry, play)) = self.current.as_ref().map(|c| (c.entry, c.want_play)) {
            self.cannot_play(entry, play, error).await;
        }
    }

    /// The song loaded ahead plays since the last one's end.
    async fn took_over(&mut self, load: LoadId) {
        let Some(p) = self.preload.take_if(|p| p.load == load) else {
            // The one that took over broke at once, or is no longer wanted: what comes next is
            // begun like after any other end (owner, 2026-12-22: "it just does not play the next one").
            self.go_on().await;
            return;
        };
        // Paused as the last one ended: this one waits, and its play begins with the next press of play.
        let play = self.current.as_ref().is_none_or(|c| c.want_play);
        // The queue advances itself; should it pick another entry than the preloaded one
        // (a new pass reshuffled), what already plays is made current instead.
        if let Some(ended) = self.current.as_ref().map(|c| c.entry) {
            let _ = self.advance_from(ended, true);
        }
        self.mark_current(p.entry);
        self.current = Some(Current {
            load,
            entry: p.entry,
            track: p.track,
            loaded: true,
            want_play: play,
            start_at: Position(0),
            play: None,
            skips: p.skips,
            sought: None,
            broke_at: None,
            waits: 0,
            dry: false,
            begin: None,
        });
        self.preload_rests = None;
        if play {
            self.transport = Transport::Playing;
            self.begin_play(Position(0)).await;
        } else {
            self.backend.pause();
            self.transport = Transport::Paused;
        }
        self.refresh_preload();
    }

    /// The current song has ended: the next one, which waits when pause was pressed at the very end.
    pub(super) async fn go_on(&mut self) {
        let (entry, play) = self.current.as_ref().map_or((None, true), |c| (Some(c.entry), c.want_play));
        let next = entry.and_then(|e| self.advance_from(e, true));
        self.start_or(next, play, EndReason::Completed, Transport::Stopped).await;
    }

    /// A song that plays broke off at `at` (its connection died, perhaps in a long pause): it is asked for once
    /// more from there. So is one that waits paused in the middle and never sounded: a transcode still being made
    /// can't be sought in, and stopped, the song would lose its place. `false`: that was just done, or nobody waits
    /// for it.
    pub(super) async fn mend(&mut self, load: LoadId, at: Position, error: &str) -> bool {
        let Some(cur) = self.current.as_mut().filter(|c| c.load == load && (c.want_play || c.play.is_none())) else {
            return false;
        };
        if cur.broke_at.is_some_and(|before| at.0 < before.0 + MENDED_MS) {
            return false;
        }
        warn!(error, at = at.0, "player: the song broke off; asking for it again");
        cur.broke_at = Some(at);
        if cur.loaded && cur.skips.duration.is_some_and(|d| at.0 + NEAR_END_MS >= d.0) {
            self.end_play_at(at, EndReason::Completed).await;
            self.go_on().await;
        } else {
            self.load_again(at, Duration::ZERO);
        }
        true
    }
}
