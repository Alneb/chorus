//! The player's rules with a fake backend and a hand-driven clock: what plays, and exactly which
//! play events come out (SCROBBLES.md's raw events, judged later by the server).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use chorus_domain::id::Uid;
use chorus_domain::time::DurationMs;

use super::*;
use crate::audio::Source;
use crate::audio::fake::{FakeControl, fake};
use crate::clock::ManualClock;

mod held;
mod pauses;
mod slow;

const T0: UnixMs = UnixMs(1_800_000_000_000);

#[derive(Debug, Default)]
struct VecSink(Mutex<Vec<PlayEventRecord>>, AtomicU32, AtomicBool);

impl EventSink for VecSink {
    fn record(&self, event: PlayEventRecord) -> BoxFuture<'_, Result<(), String>> {
        // `.2`: a sync is writing, for as long as it is set.
        if self.2.load(Ordering::SeqCst) {
            return Box::pin(std::future::pending());
        }
        // `.1`: how many more calls find the store busy.
        if self.1.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok() {
            return Box::pin(async { Err("database is locked".into()) });
        }
        self.0.lock().unwrap().push(event);
        Box::pin(async { Ok(()) })
    }
}

/// Track n plays from `t<n>`; track 99 can't be played. Tracks 80 to 89 need the server, which is away for
/// them until it is `back`; of the rest, 1 to 9 are on this device. Track 50 streams: a minute long, with a
/// 10 s intro and talk from 0:40 to its end. Track 60 is looked for without end.
#[derive(Debug)]
struct Urls {
    away: bool,
    back: Arc<AtomicBool>,
}

impl TrackSource for Urls {
    fn source(&self, track: TrackUid) -> BoxFuture<'static, Result<Playable, String>> {
        let n = num(track);
        let streamed = n == 50;
        let found = Playable {
            source: Source::Url(format!("t{n}").into()),
            streamed,
            duration: streamed.then_some(DurationMs(60_000)),
            sound: crate::audio::sound::TrackSound::default(),
        };
        let r = if (80..90).contains(&n) && !self.back.load(Ordering::SeqCst) {
            Err("not on this device".to_owned())
        } else if n == 99 {
            Err("no such file".to_owned())
        } else {
            Ok(found)
        };
        if n == 60 {
            return Box::pin(std::future::pending());
        }
        Box::pin(async move {
            if n == 62 {
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
            r
        })
    }

    fn known(&self, tracks: Vec<TrackUid>) -> BoxFuture<'static, crate::taste::Known> {
        if tracks.contains(&tid(61)) {
            return Box::pin(std::future::pending());
        }
        Box::pin(async { crate::taste::Known::default() })
    }

    fn kept_while_away(&self) -> BoxFuture<'static, Option<HashSet<TrackUid>>> {
        let away = self.away && !self.back.load(Ordering::SeqCst);
        Box::pin(async move { away.then(|| (1..10).map(tid).collect()) })
    }

    fn skips(&self, track: TrackUid) -> BoxFuture<'static, Vec<SkipSegment>> {
        assert_eq!(num(track), 50, "only a streamed track is asked about");
        let seg = |start_ms, end_ms| SkipSegment { start_ms, end_ms, kind: chorus_domain::skip::SkipKind::NonMusic };
        Box::pin(async move { vec![seg(0, 10_000), seg(40_000, 60_000)] })
    }
}

struct Rig {
    player: PlayerHandle,
    snaps: watch::Receiver<Snapshot>,
    ctl: FakeControl,
    clock: ManualClock,
    sink: Arc<VecSink>,
    /// The server is there again.
    back: Arc<AtomicBool>,
}

fn rig() -> Rig {
    rig_at(false)
}

fn rig_at(away: bool) -> Rig {
    let clock = ManualClock::new(T0);
    let (backend, ctl, events) = fake(Arc::new(clock.clone()));
    let sink = Arc::new(VecSink::default());
    let back = Arc::new(AtomicBool::new(false));
    let (player, snaps, _task) = spawn(PlayerParts {
        backend: Box::new(backend),
        backend_events: events,
        source: Arc::new(Urls { away, back: back.clone() }),
        sink: sink.clone(),
        clock: Arc::new(clock.clone()),
        queue_remote: None,
        pending: None,
    });
    Rig { player, snaps, ctl, clock, sink, back }
}

fn tracks(ids: &[i64]) -> Vec<TrackUid> {
    ids.iter().map(|&i| tid(i)).collect()
}

/// Track `n` of these tests (fixed uuids `…0001`, `…0002`).
fn tid(n: i64) -> TrackUid {
    Uid::from_u128(u128::from(n.unsigned_abs()))
}

fn num(t: TrackUid) -> i64 {
    i64::try_from(t.uuid().as_u128()).unwrap_or(-1)
}

impl Rig {
    async fn send(&self, c: Command) {
        self.player.send(c).await.unwrap();
    }

    async fn until(&mut self, what: &str, f: impl Fn(&Snapshot) -> bool) -> Snapshot {
        let got = match tokio::time::timeout(Duration::from_secs(2), self.snaps.wait_for(|s| f(s))).await {
            Ok(Ok(s)) => Some(s.clone()),
            _ => None,
        };
        got.unwrap_or_else(|| panic!("timed out waiting for {what}: {:?}", *self.snaps.borrow()))
    }

    /// The song breaks off, and the backend is given it once more. (Seen at the backend: the snapshot says
    /// "loading" for too short a time to be sure of it here.)
    async fn breaks_and_is_asked_for_again(&self, error: &str) {
        let (before, source, _) = self.ctl.loaded().unwrap();
        self.ctl.fail(error);
        let again = async {
            loop {
                if let Some((load, same, plays)) = self.ctl.loaded() {
                    return (load != before, same == source, plays);
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let got = tokio::time::timeout(Duration::from_secs(2), again).await;
        assert_eq!(got.ok(), Some((true, true, true)), "a new load of the same song, playing");
    }

    /// Wait until `track` plays.
    async fn playing(&mut self, track: i64) {
        self.until(&format!("track {track} playing"), |s| {
            s.transport == Transport::Playing && s.queue.current_track() == Some(tid(track))
        })
        .await;
    }

    async fn until_preloaded(&self) {
        for _ in 0..400 {
            if self.ctl.preloaded().is_some() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("nothing was preloaded");
    }

    /// The events so far as (track, seq, event), with `at` relative to T0 for the checks.
    fn events(&self) -> Vec<(i64, u32, i64, PlayEventKind)> {
        self.sink.0.lock().unwrap().iter().map(|e| (num(e.track), e.seq.0, e.at.0 - T0.0, e.kind)).collect()
    }

    fn plays(&self) -> Vec<PlayId> {
        let mut ids: Vec<PlayId> = Vec::new();
        for e in self.sink.0.lock().unwrap().iter() {
            if !ids.contains(&e.play) {
                ids.push(e.play);
            }
        }
        ids
    }
}

fn started(at: u64) -> PlayEventKind {
    PlayEventKind::Started { at: Position(at) }
}

fn ended(at: u64, reason: EndReason) -> PlayEventKind {
    PlayEventKind::Ended { at: Position(at), reason }
}

#[tokio::test]
async fn a_queue_plays_through_gaplessly_and_each_track_is_one_play() {
    let mut r = rig();
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1, 2]), start: 0 })).await;
    r.playing(1).await;
    r.until_preloaded().await;
    assert_eq!(r.ctl.preloaded().unwrap().1, Source::Url("t2".into()));
    r.clock.advance(Duration::from_secs(200));
    r.ctl.finish(); // gapless: the preload takes over
    r.playing(2).await;
    r.clock.advance(Duration::from_secs(30));
    r.ctl.finish(); // the last track ends: nothing follows
    r.until("stopped", |s| s.transport == Transport::Stopped).await;
    assert_eq!(
        r.events(),
        vec![
            (1, 0, 0, started(0)),
            (1, 1, 200_000, ended(200_000, EndReason::Completed)),
            (2, 0, 200_000, started(0)),
            (2, 1, 230_000, ended(30_000, EndReason::Completed)),
        ]
    );
    assert_eq!(r.plays().len(), 2);
    assert_eq!(r.ctl.loaded(), None, "the backend was stopped");
}

/// Without a connection the player stopped at the first song that wasn't on the phone (owner, 2026-12-17).
#[tokio::test]
async fn without_the_server_the_next_song_that_is_here_plays() {
    let mut r = rig_at(true);
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1, 80, 81, 2, 82]), start: 0 })).await;
    r.playing(1).await;
    r.send(Command::Next).await;
    r.playing(2).await;
    assert!(r.snaps.borrow().error.as_deref().unwrap().contains("on this device"));

    r.send(Command::Next).await;
    let s = r.until("none is left: it waits", |s| s.error.as_deref().is_some_and(|e| e.contains("back"))).await;
    assert_eq!(s.transport, Transport::Loading);

    // With the server there the song itself is at fault: the next one plays, wherever it is kept.
    let mut r = rig();
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[80, 20]), start: 0 })).await;
    r.playing(20).await;
    assert_eq!(r.snaps.borrow().error.as_deref(), Some("not on this device"));
}

/// "a play event could not be stored: database is locked" (owner, 2026-12-17): the event was dropped.
#[tokio::test]
async fn a_play_event_the_busy_store_refused_is_kept_in_order() {
    let mut r = rig();
    r.sink.1.store(1, Ordering::SeqCst);
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1]), start: 0 })).await;
    r.playing(1).await;
    r.clock.advance(Duration::from_secs(10));
    r.send(Command::Pause).await;
    for _ in 0..400 {
        if r.events().len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(r.events(), vec![(1, 0, 0, started(0)), (1, 1, 10_000, PlayEventKind::Paused { at: Position(10_000) })]);
    assert_eq!(r.snaps.borrow().error, None, "one busy moment is nobody's business");
}

/// "it took like 15 seconds to start while the previous song played" (owner, 2026-12-26): a play's note waited
/// for a sync that was writing, and the song with it.
#[tokio::test]
async fn a_song_does_not_wait_for_the_store() {
    let mut r = rig();
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1, 2]), start: 0 })).await;
    r.playing(1).await;
    r.sink.2.store(true, Ordering::SeqCst);
    r.send(Command::Next).await;
    r.playing(2).await;
    r.sink.2.store(false, Ordering::SeqCst);
    for _ in 0..600 {
        if r.events().len() == 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let of: Vec<_> = r.events().iter().map(|(track, seq, ..)| (*track, *seq)).collect();
    assert_eq!(of, [(1, 0), (1, 1), (2, 0)], "all are stored once it is free, in order");
}

/// The other half of it: the song before must not sound on while the next one is looked for.
#[tokio::test]
async fn the_song_before_falls_silent_when_the_next_takes_long() {
    let mut r = rig();
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1, 60]), start: 0 })).await;
    r.playing(1).await;
    r.send(Command::Next).await;
    let s = r.until("the next one looked for", |s| s.transport == Transport::Loading).await;
    assert!(s.wanted, "handed to another device now, it plays there");
    for _ in 0..400 {
        if r.ctl.loaded().is_none() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the first song sounds on");
}

#[tokio::test]
async fn pause_resume_seek_and_next_are_raw_events() {
    let mut r = rig();
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1, 2, 3]), start: 0 })).await;
    r.playing(1).await;
    r.clock.advance(Duration::from_secs(10));
    r.send(Command::Pause).await;
    r.clock.advance(Duration::from_secs(60)); // paused: no position change
    r.send(Command::Toggle).await;
    r.send(Command::Seek(Position(50_000))).await;
    r.clock.advance(Duration::from_secs(5));
    r.send(Command::Next).await;
    r.playing(2).await;
    assert_eq!(
        r.events(),
        vec![
            (1, 0, 0, started(0)),
            (1, 1, 10_000, PlayEventKind::Paused { at: Position(10_000) }),
            (1, 2, 70_000, PlayEventKind::Resumed { at: Position(10_000) }),
            (1, 3, 70_000, PlayEventKind::Seeked { from: Position(10_000), to: Position(50_000) }),
            (1, 4, 75_000, ended(55_000, EndReason::Skipped)),
            (2, 0, 75_000, started(0)),
        ]
    );
    let s = r.snaps.borrow().clone();
    assert_eq!(s.queue.current_track(), Some(tid(2)), "the queue follows what plays");
}

/// Its hours of waiting counted as heard.
#[tokio::test]
async fn a_song_that_broke_off_is_paused_while_it_waits() {
    let mut r = rig_at(true);
    r.back.store(true, Ordering::SeqCst);
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[80]), start: 0 })).await;
    r.playing(80).await;
    r.clock.advance(Duration::from_secs(20));
    r.back.store(false, Ordering::SeqCst);
    r.ctl.fail("the connection was lost");
    r.until("it waits", |s| s.transport == Transport::Loading && s.error.is_some()).await;
    r.send(Command::Pause).await;
    r.send(Command::Pause).await;
    r.clock.advance(Duration::from_secs(3600));
    r.send(Command::Play).await;
    r.send(Command::Seek(Position(30_000))).await;
    assert_eq!(
        r.events(),
        vec![
            (80, 0, 0, started(0)),
            (80, 1, 20_000, PlayEventKind::Paused { at: Position(20_000) }),
            (80, 2, 3_620_000, PlayEventKind::Resumed { at: Position(20_000) }),
            (80, 3, 3_620_000, PlayEventKind::Seeked { from: Position(20_000), to: Position(30_000) }),
        ]
    );
}

/// A streamed song takes a moment: where it was moved to meanwhile is where it begins.
#[tokio::test]
async fn a_seek_while_the_song_loads_is_where_it_starts() {
    let mut r = rig_at(true);
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[80]), start: 0 })).await;
    r.until("it waits", |s| s.transport == Transport::Loading && s.error.is_some()).await;
    r.send(Command::Seek(Position(50_000))).await;
    assert_eq!(r.snaps.borrow().position, Position(50_000), "shown at once");
    r.back.store(true, Ordering::SeqCst);
    r.playing(80).await;
    r.clock.advance(Duration::from_secs(5));
    assert_eq!(r.events(), vec![(80, 0, 0, started(50_000))]);
}

#[tokio::test]
async fn previous_goes_back_early_restarts_later_and_repeat_one_loops() {
    let mut r = rig();
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1, 2]), start: 1 })).await;
    r.playing(2).await;
    r.clock.advance(Duration::from_secs(1));
    r.send(Command::Previous).await; // 1 s in: the previous entry
    r.playing(1).await;
    r.clock.advance(Duration::from_secs(5));
    r.send(Command::Previous).await; // 5 s in: the same track again, as a new play
    r.playing(1).await;
    assert_eq!(r.plays().len(), 3);
    r.send(Command::Edit(QueueOp::SetRepeat { repeat: Repeat::One })).await;
    r.until_preloaded().await;
    assert_eq!(r.ctl.preloaded().unwrap().1, Source::Url("t1".into()), "repeat one preloads itself");
    r.clock.advance(Duration::from_secs(100));
    r.ctl.finish();
    r.playing(1).await;
    for _ in 0..100 {
        if r.plays().len() == 4 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(r.plays().len(), 4, "{:?}", r.events());
    let kinds: Vec<PlayEventKind> = r.events().into_iter().map(|e| e.3).collect();
    assert_eq!(
        kinds,
        vec![
            started(0),
            ended(1_000, EndReason::Skipped),
            started(0),
            ended(5_000, EndReason::Skipped),
            started(0),
            ended(100_000, EndReason::Completed),
            started(0),
        ]
    );
}

#[tokio::test]
async fn events_about_replaced_loads_are_ignored() {
    let mut r = rig();
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1, 2]), start: 0 })).await;
    r.playing(1).await;
    let (old, _, _) = r.ctl.loaded().unwrap();
    r.send(Command::Next).await;
    r.playing(2).await;
    // The old track's end and failure arrive late: they must change nothing.
    r.ctl.emit(BackendEvent::Ended { load: old, at: Position(1) });
    r.ctl.emit(BackendEvent::Failed { load: old, at: Position(1), error: "late".into() });
    r.ctl.emit(BackendEvent::Started { load: old });
    r.send(Command::SetVolume(Volume::new(150))).await; // a round trip through the actor
    tokio::time::sleep(Duration::from_millis(20)).await;
    let s = r.snaps.borrow().clone();
    assert_eq!((s.transport, s.queue.current_track(), s.error), (Transport::Playing, Some(tid(2)), None));
    assert_eq!(r.events().len(), 3, "{:?}", r.events());
    assert_eq!(r.ctl.volume(), Some(Volume::MAX), "volume is clamped to 100 %");
}

#[tokio::test]
async fn removing_or_clearing_the_playing_entry() {
    let mut r = rig();
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1, 2, 3]), start: 0 })).await;
    r.playing(1).await;
    let first = r.snaps.borrow().queue.entries()[0].id;
    r.send(Command::Edit(QueueOp::Remove { entries: vec![first] })).await;
    r.playing(2).await;
    r.clock.advance(Duration::from_secs(3));
    r.send(Command::Edit(QueueOp::Clear)).await;
    let s = r.until("idle", |s| s.transport == Transport::Idle).await;
    assert_eq!(s.queue.entries(), &[]);
    let kinds: Vec<(i64, PlayEventKind)> = r.events().into_iter().map(|e| (e.0, e.3)).collect();
    assert_eq!(
        kinds,
        vec![
            (1, started(0)),
            (1, ended(0, EndReason::Skipped)),
            (2, started(0)),
            (2, ended(3_000, EndReason::Stopped))
        ]
    );
    // An edit that doesn't fit the queue is refused and changes nothing.
    let bad = r.player.send(Command::Edit(QueueOp::Jump { entry: first })).await;
    assert!(matches!(bad, Err(PlayerError::Queue(QueueError::UnknownEntry(_)))), "{bad:?}");
}

#[tokio::test]
async fn an_unplayable_track_stops_with_a_reason_and_no_play() {
    let mut r = rig();
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[99]), start: 0 })).await;
    let s = r.until("stopped", |s| s.transport == Transport::Stopped).await;
    assert_eq!(s.error.as_deref(), Some("no such file"));
    assert_eq!(r.events(), vec![]);
    // A backend failure mid-play ends the play with `error` (never counted as a skip).
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1]), start: 0 })).await;
    r.playing(1).await;
    r.clock.advance(Duration::from_secs(7));
    r.breaks_and_is_asked_for_again("decoder error").await;
    r.until("plays again from there", |s| s.transport == Transport::Playing && s.position == Position(7_000)).await;
    r.ctl.fail("decoder error");
    let s = r.until("stopped again", |s| s.transport == Transport::Stopped).await;
    assert_eq!(s.error.as_deref(), Some("decoder error"));
    assert_eq!(r.events().last().map(|e| e.3), Some(ended(7_000, EndReason::Error)));
}

#[tokio::test]
async fn shutdown_ends_the_play_as_stopped() {
    let mut r = rig();
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1]), start: 0 })).await;
    r.playing(1).await;
    r.clock.advance(Duration::from_secs(42));
    r.player.shutdown().await;
    assert_eq!(r.events().last().map(|e| e.3), Some(ended(42_000, EndReason::Stopped)));
    assert!(matches!(r.player.send(Command::Play).await, Err(PlayerError::Gone)));
}

/// G-256: a streamed track's talk is jumped over, once; going back plays it; a skip to the end
/// lets the track end by itself, so the next one follows gaplessly.
#[tokio::test]
async fn parts_that_are_not_music_are_skipped_once() {
    let mut r = rig();
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[50, 2]), start: 0 })).await;
    let seeked = |from, to| PlayEventKind::Seeked { from: Position(from), to: Position(to) };
    r.until("the intro skipped", |s| s.position == Position(10_000)).await;
    r.send(Command::Seek(Position(2_000))).await;
    tokio::time::sleep(SKIP_TICK * 2).await;
    r.clock.advance(Duration::from_secs(39));
    r.until("the talk skipped", |s| s.position == Position(59_500)).await;
    r.until_preloaded().await;
    r.ctl.finish();
    r.playing(2).await;
    let kinds: Vec<_> = r.events().into_iter().filter(|e| e.0 == 50).map(|e| e.3).collect();
    assert_eq!(
        kinds,
        [
            started(0),
            seeked(0, 10_000),
            seeked(10_000, 2_000),
            seeked(41_000, 59_500),
            ended(59_500, EndReason::Completed)
        ]
    );
}

/// Skipping off the end with repeat all and shuffle on is the queue's own `Advance`: the next
/// pass is drawn again (G-151), where a `Jump` to the old first entry kept the old order.
#[tokio::test]
async fn a_repeat_all_wrap_draws_the_next_shuffled_pass() {
    let mut r = rig();
    let ids: Vec<i64> = (1..=8).collect();
    let source = chorus_domain::queue::ContextRef::Tracks;
    r.send(Command::Edit(QueueOp::PlayContext { source, tracks: tracks(&ids), start: None, seed: 42 })).await;
    r.send(Command::Edit(QueueOp::SetShuffle { shuffle: Some(chorus_domain::shuffle::Algorithm::Pure), seed: 42 }))
        .await;
    r.send(Command::Edit(QueueOp::SetRepeat { repeat: Repeat::All })).await;
    let order = |s: &Snapshot| s.queue.entries().iter().map(|e| num(e.track)).collect::<Vec<_>>();
    let set =
        r.until("shuffle and repeat set", |s| s.queue.shuffle().is_some() && s.queue.repeat() == Repeat::All).await;
    let first = order(&set);
    r.send(Command::Play).await;
    r.playing(first[0]).await;
    for want in &first[1..] {
        r.send(Command::Next).await;
        r.playing(*want).await;
    }
    r.send(Command::Next).await;
    let s = r.until("the next pass", |s| s.queue.current() == s.queue.entries().first().map(|e| e.id)).await;
    let second = order(&s);
    assert_ne!(second, first, "a new pass is a new order");
    let mut sorted = second.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, ids, "the same tracks");
    r.playing(second[0]).await;
}

/// A server that never answers: edits stay pending.
#[derive(Debug)]
struct Silent;

impl QueueRemote for Silent {
    fn edit(&self, _: Edit) -> BoxFuture<'static, Result<QueueDto, QueueEditError>> {
        Box::pin(std::future::pending())
    }
}

/// A server whose shuffle comes out in another order than this device's.
#[derive(Debug, Default)]
struct OtherOrder(Arc<Mutex<chorus_domain::queue::Queue>>);

impl QueueRemote for OtherOrder {
    fn edit(&self, edit: Edit) -> BoxFuture<'static, Result<QueueDto, QueueEditError>> {
        let mut q = self.0.lock().unwrap();
        let op = match edit.op {
            QueueOp::PlayContext { source, mut tracks, start, seed } => {
                tracks.reverse();
                QueueOp::PlayContext { source, tracks, start, seed }
            }
            other => other,
        };
        q.apply(op).unwrap();
        let dto = QueueDto {
            version: q.version(),
            entries: q.entries(),
            current: q.current(),
            repeat: q.repeat(),
            position_ms: 0,
            state: Some(Box::new(q.clone())),
        };
        Box::pin(async move { Ok(dto) })
    }
}

/// "Shuffle all" showed one song and played another (owner, 2026-12-12): the one heard is the
/// one shown.
#[tokio::test]
async fn what_plays_is_what_is_shown_when_the_server_shuffles_otherwise() {
    let mut r = rig_remote(Arc::new(OtherOrder::default()), None);
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[7]), start: 0 })).await;
    r.playing(7).await;
    let source = chorus_domain::queue::ContextRef::Library { whole: false };
    let op = QueueOp::PlayContext { source, tracks: tracks(&[1, 2, 3]), start: None, seed: 1 };
    r.send(Command::Edit(op)).await;
    r.until("the server's order", |s| s.pending_edits == 0 && s.queue.current_track() == Some(tracks(&[3])[0])).await;
    r.playing(3).await;
    let heard = r.ctl.loaded().map(|(_, source, _)| source);
    assert_eq!(heard, Some(Source::Url("t3".into())));
}

/// A server that can't be reached: when each edit was tried.
#[derive(Debug, Default)]
struct Gone(Arc<Mutex<Vec<tokio::time::Instant>>>);

impl QueueRemote for Gone {
    fn edit(&self, _: Edit) -> BoxFuture<'static, Result<QueueDto, QueueEditError>> {
        self.0.lock().unwrap().push(tokio::time::Instant::now());
        let away = crate::api::Failure::Away(crate::line::Why::NoAnswer);
        Box::pin(async move { Err(QueueEditError::Failed(away)) })
    }
}

/// An edit was tried every second for as long as the server was away, and never became late: a phone
/// back after hours replaced what the desktop played (0.0.10's test, 2026-12-17).
#[tokio::test(start_paused = true)]
async fn edits_without_a_server_are_tried_less_and_less_and_grow_late() {
    let gone = Gone::default();
    let tried = gone.0.clone();
    let mut r = rig_remote(Arc::new(gone), None);
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1, 2]), start: 0 })).await;
    tokio::time::sleep(Duration::from_secs(60)).await;
    let waits: Vec<u64> = tried.lock().unwrap().windows(2).map(|w| (w[1] - w[0]).as_secs()).collect();
    assert_eq!(waits, [1, 2, 4, 8, 16]);
    let mut theirs = chorus_domain::queue::Queue::default();
    theirs.apply(QueueOp::Replace { tracks: tracks(&[7]), start: 0 }).unwrap();
    let dto = QueueDto {
        version: theirs.version(),
        entries: theirs.entries(),
        current: theirs.current(),
        repeat: theirs.repeat(),
        position_ms: 0,
        state: Some(Box::new(theirs)),
    };
    r.send(Command::Pause).await;
    r.send(Command::Adopt(dto)).await;
    r.until("the desktop's queue", |s| s.pending_edits == 0 && s.queue.current_track() == Some(tracks(&[7])[0])).await;
}

/// The kept edits, in memory.
#[derive(Debug, Default)]
struct Kept(Mutex<Option<PendingQueue>>);

impl PendingStore for Kept {
    fn load(&self) -> BoxFuture<'static, Option<PendingQueue>> {
        let k = self.0.lock().unwrap().clone();
        Box::pin(async move { k })
    }

    fn save(&self, pending: Option<PendingQueue>, _known: bool) -> BoxFuture<'static, ()> {
        *self.0.lock().unwrap() = pending;
        Box::pin(async {})
    }
}

fn rig_with(kept: &Arc<Kept>) -> Rig {
    rig_remote(Arc::new(Silent), Some(kept.clone()))
}

fn rig_remote(remote: Arc<dyn QueueRemote>, pending: Option<Arc<Kept>>) -> Rig {
    let clock = ManualClock::new(T0);
    let (backend, ctl, events) = fake(Arc::new(clock.clone()));
    let sink = Arc::new(VecSink::default());
    let back = Arc::new(AtomicBool::new(false));
    let (player, snaps, _task) = spawn(PlayerParts {
        backend: Box::new(backend),
        backend_events: events,
        source: Arc::new(Urls { away: false, back: back.clone() }),
        sink: sink.clone(),
        clock: Arc::new(clock.clone()),
        queue_remote: Some(remote),
        pending: pending.map(|p| p as Arc<dyn PendingStore>),
    });
    Rig { player, snaps, ctl, clock, sink, back }
}

/// G-009: an edit the server hasn't confirmed survives a restart and is pending again.
#[tokio::test]
async fn unconfirmed_queue_edits_survive_a_restart() {
    let kept = Arc::new(Kept::default());
    let mut r = rig_with(&kept);
    r.send(Command::Edit(QueueOp::Append { tracks: tracks(&[1, 2]) })).await;
    r.until("the edit pending", |s| s.pending_edits == 1).await;
    for _ in 0..200 {
        if kept.0.lock().unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(kept.0.lock().unwrap().as_ref().map(|k| k.ops.len()), Some(1), "kept");
    r.player.shutdown().await;

    let mut again = rig_with(&kept);
    let s = again.until("the kept edit restored", |s| s.pending_edits == 1).await;
    let restored: Vec<i64> = s.queue.entries().iter().map(|e| num(e.track)).collect();
    assert_eq!(restored, vec![1, 2]);
}

/// A server that takes an edit only on the queue it was made on, and may lose an answer.
#[derive(Debug, Default)]
struct Strict {
    queue: Arc<Mutex<chorus_domain::queue::Queue>>,
    /// The next edit is taken, and its answer lost.
    lose: Arc<std::sync::atomic::AtomicBool>,
    asked: Arc<AtomicU32>,
}

fn dto_of(q: &chorus_domain::queue::Queue) -> QueueDto {
    QueueDto {
        version: q.version(),
        entries: q.entries(),
        current: q.current(),
        repeat: q.repeat(),
        position_ms: 0,
        state: Some(Box::new(q.clone())),
    }
}

impl QueueRemote for Strict {
    fn edit(&self, edit: Edit) -> BoxFuture<'static, Result<QueueDto, QueueEditError>> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let mut q = self.queue.lock().unwrap();
        let answer = if edit.expect == q.version() {
            q.apply(edit.op).unwrap();
            Ok(dto_of(&q))
        } else {
            Err(QueueEditError::Conflict(dto_of(&q)))
        };
        let lost = self.lose.swap(false, Ordering::SeqCst);
        Box::pin(async move {
            if lost { Err(QueueEditError::Failed(crate::api::Failure::Decode("cut".into()))) } else { answer }
        })
    }
}

fn shown(s: &Snapshot) -> Vec<i64> {
    s.queue.entries().iter().map(|e| num(e.track)).collect()
}

/// A server restored from a backup counts from a lower number again. Its queue was ignored as an old one, and the
/// edit it refused was sent again at once, for ever.
#[tokio::test]
async fn the_queue_of_a_server_restored_from_a_backup_counts() {
    let server = Strict::default();
    let (queue, asked) = (server.queue.clone(), server.asked.clone());
    let mut r = rig_remote(Arc::new(server), None);
    for n in 1..=3 {
        r.send(Command::Edit(QueueOp::Append { tracks: tracks(&[n]) })).await;
        r.until("the edit taken", |s| s.pending_edits == 0 && s.queue.entries().len() == usize::try_from(n).unwrap())
            .await;
    }
    let mut old = chorus_domain::queue::Queue::default();
    old.apply(QueueOp::Append { tracks: tracks(&[7]) }).unwrap();
    *queue.lock().unwrap() = old;
    let before = asked.load(Ordering::SeqCst);
    r.send(Command::Edit(QueueOp::Append { tracks: tracks(&[8]) })).await;
    r.until("the older queue, with the new song", |s| s.pending_edits == 0 && shown(s) == [7, 8]).await;
    assert_eq!(asked.load(Ordering::SeqCst) - before, 2, "refused once, then taken");
}

/// The server took the songs, its answer was lost: they are in the queue once, however that is found out.
#[tokio::test(start_paused = true)]
async fn songs_whose_answer_was_lost_are_added_once() {
    for told_first in [false, true] {
        let server = Strict::default();
        let (queue, lose) = (server.queue.clone(), server.lose.clone());
        let mut r = rig_remote(Arc::new(server), None);
        r.send(Command::Edit(QueueOp::Append { tracks: tracks(&[1]) })).await;
        r.until("the first song", |s| s.pending_edits == 0 && shown(s) == [1]).await;
        lose.store(true, Ordering::SeqCst);
        r.send(Command::Edit(QueueOp::Append { tracks: tracks(&[2, 3]) })).await;
        r.until("the songs here", |s| shown(s) == [1, 2, 3]).await;
        if told_first {
            tokio::time::sleep(Duration::from_millis(300)).await;
            let theirs = dto_of(&queue.lock().unwrap());
            r.send(Command::Adopt(theirs)).await;
        }
        let s = r.until("nothing left to send", |s| s.pending_edits == 0).await;
        assert_eq!(shown(&s), [1, 2, 3], "told first: {told_first}");
        assert_eq!(queue.lock().unwrap().entries().len(), 3);
    }
}

/// The clock stands still between the skips, so they are a burst.
#[tokio::test]
async fn of_a_burst_of_skips_only_the_last_song_is_looked_up() {
    let mut r = rig();
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1, 2, 3, 4]), start: 0 })).await;
    r.playing(1).await;
    for _ in 0..3 {
        r.send(Command::Next).await;
    }
    let shown = r.snaps.borrow().queue.current_track();
    assert_eq!(shown, Some(tid(4)), "shown at once");
    r.playing(4).await;
    let began: Vec<i64> = r.events().iter().filter(|e| e.3 == started(0)).map(|e| e.0).collect();
    assert_eq!(began, [1, 4]);
}

#[tokio::test]
async fn a_song_without_sound_is_passed_over_but_not_a_whole_queue_of_them() {
    let mut r = rig();
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[99, 2]), start: 0 })).await;
    r.playing(2).await;
    let s = r.snaps.borrow().clone();
    assert_eq!((s.error.as_deref(), s.failures), (Some("no such file"), 0));
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[99, 99, 99, 99, 2]), start: 0 })).await;
    let s = r.until("it stops", |s| s.transport == Transport::Stopped).await;
    let third = s.queue.entries()[2].id;
    assert_eq!((s.queue.current(), s.failures), (Some(third), 1), "after the third");
}

/// "it just does not play the next one" (owner, 2026-12-22): the next song's connection had died in a long
/// pause, which showed only once the sound had gone over to it.
#[tokio::test]
async fn a_next_song_that_broke_as_it_took_over_is_begun_anew() {
    let mut r = rig();
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1, 2, 3]), start: 0 })).await;
    r.playing(1).await;
    r.until_preloaded().await;
    let (dead, _) = r.ctl.preloaded().unwrap();
    r.clock.advance(Duration::from_secs(9));
    r.ctl.emit(BackendEvent::Failed { load: dead, at: Position(0), error: "connection reset".into() });
    r.ctl.finish();
    r.playing(2).await;
    assert_ne!(r.ctl.loaded().map(|l| l.0), Some(dead));
    let ends: Vec<_> = r.events().iter().map(|e| (e.0, e.3)).collect();
    assert_eq!(ends, [(1, started(0)), (1, ended(9_000, EndReason::Completed)), (2, started(0))]);
}

/// A song whose bytes ran out loads again for whoever looks. It can be paused meanwhile.
#[tokio::test]
async fn a_song_that_ran_dry_shows_that_it_loads() {
    let mut r = rig();
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1, 2]), start: 0 })).await;
    r.playing(1).await;
    let load = r.ctl.loaded().unwrap().0;
    r.ctl.emit(BackendEvent::Dry { load });
    r.until("it loads", |s| s.transport == Transport::Loading).await;
    r.send(Command::Pause).await;
    r.until("it is paused", |s| s.transport == Transport::Paused).await;
    assert!(!r.ctl.loaded().unwrap().2);
    r.send(Command::Play).await;
    r.until("it loads still", |s| s.transport == Transport::Loading).await;
    r.ctl.emit(BackendEvent::Flows { load });
    r.until("it plays", |s| s.transport == Transport::Playing).await;
}

#[tokio::test]
async fn a_next_song_made_ready_before_a_long_pause_is_made_ready_again() {
    let mut r = rig();
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1, 2]), start: 0 })).await;
    r.playing(1).await;
    r.until_preloaded().await;
    let (before, _) = r.ctl.preloaded().unwrap();
    r.send(Command::Pause).await;
    r.clock.advance(Duration::from_secs(14 * 60));
    r.send(Command::Play).await;
    r.until_preloaded().await;
    assert_ne!(r.ctl.preloaded().unwrap().0, before);
}

/// The server was restarted as a song ended (owner's server, 2026-12-22): nothing started, and nobody said why.
#[tokio::test]
async fn at_the_end_of_a_song_the_server_is_waited_for() {
    let mut r = rig_at(true);
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1, 80]), start: 0 })).await;
    r.playing(1).await;
    r.clock.advance(Duration::from_secs(9));
    r.ctl.finish();
    let s = r.until("it says what it waits for", |s| s.error.is_some()).await;
    assert_eq!((s.transport, s.queue.current_track()), (Transport::Loading, Some(tid(80))));
    r.clock.advance(Duration::from_secs(300));
    assert_eq!(r.snaps.borrow().position_now(&r.clock), Position(0), "no song runs meanwhile");
    r.back.store(true, Ordering::SeqCst);
    r.playing(80).await;
    assert_eq!(r.snaps.borrow().error, None);
    assert_eq!(r.plays().len(), 2);
}

/// Its waits grow to ten seconds: whoever knows that the server is back says so, and the music goes on at once.
#[tokio::test]
async fn a_song_that_waits_goes_on_as_soon_as_the_server_answers() {
    let mut r = rig_at(true);
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[80]), start: 0 })).await;
    r.until("it waits", |s| s.error.is_some()).await;
    // The first try, after a second, finds nobody; the next one is two seconds off.
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    r.back.store(true, Ordering::SeqCst);
    r.send(Command::ServerAnswers).await;
    tokio::time::timeout(Duration::from_millis(1_400), r.playing(80)).await.expect("it goes on at once");
    assert_eq!(r.snaps.borrow().error, None);
}

#[tokio::test]
async fn a_song_that_breaks_off_goes_on_as_the_same_play() {
    let mut r = rig();
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1]), start: 0 })).await;
    r.playing(1).await;
    r.clock.advance(Duration::from_secs(20));
    r.breaks_and_is_asked_for_again("connection reset").await;
    let again = |s: &Snapshot| s.transport == Transport::Playing && s.position == Position(20_000);
    let s = r.until("plays again from there", again).await;
    assert_eq!(s.error, None);
    assert_eq!(r.events(), [(1, 0, 0, started(0))]);
}

/// Taken up again on mobile data: the transcode is still being made, and can't be sought in the first time.
#[tokio::test]
async fn a_song_restored_paused_keeps_its_place_when_its_first_load_fails() {
    let mut r = rig();
    r.send(Command::OtherPlayer(true)).await;
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1, 2]), start: 0 })).await;
    r.send(Command::OtherPlayer(false)).await;
    r.send(Command::StartAt { at: Position(20_000), play: false }).await;
    r.until("it waits", |s| s.transport == Transport::Paused).await;
    let (before, _, _) = r.ctl.loaded().unwrap();
    r.ctl.emit(BackendEvent::Failed { load: before, at: Position(20_000), error: "no Range".into() });
    let ctl = &r.ctl;
    let again = async {
        while ctl.loaded().is_none_or(|l| l.0 == before) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(2), again).await.expect("asked for again");
    let s = r.until("it waits again", |s| s.transport == Transport::Paused).await;
    assert_eq!((s.queue.current_track(), s.error), (Some(tid(1)), None));
    r.send(Command::Play).await;
    r.playing(1).await;
    assert_eq!(r.events()[0], (1, 0, 0, started(20_000)));
}

/// The other device had counted on past the end of its song: that is no play of its own.
#[tokio::test]
async fn a_start_past_the_end_begins_the_song() {
    let mut r = rig();
    r.send(Command::OtherPlayer(true)).await;
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[50, 2]), start: 0 })).await;
    r.send(Command::OtherPlayer(false)).await;
    r.send(Command::StartAt { at: Position(307_919), play: true }).await;
    r.playing(50).await;
    r.until("the intro is passed over", |s| s.position == Position(10_000)).await;
    assert_eq!(r.events()[0], (50, 0, 0, started(0)));
    r.clock.advance(Duration::from_secs(3_600));
    let shown = r.snaps.borrow().position_now(&r.clock);
    assert!(shown <= Position(60_000), "{shown:?}");
}
