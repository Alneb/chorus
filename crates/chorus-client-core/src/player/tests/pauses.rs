//! What a pause keeps: the place in a song whose bytes are gone, and the silence at a song's end.

use super::*;

/// Paused in a tunnel, the song was stopped with the next try, and began again from its start.
#[tokio::test]
async fn a_song_paused_while_the_server_is_away_keeps_its_place() {
    let mut r = rig_at(true);
    r.back.store(true, Ordering::SeqCst);
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[80]), start: 0 })).await;
    r.playing(80).await;
    r.clock.advance(Duration::from_secs(20));
    r.back.store(false, Ordering::SeqCst);
    r.ctl.fail("the connection was lost");
    r.until("it waits", |s| s.transport == Transport::Loading && s.error.is_some()).await;
    r.send(Command::Pause).await;
    let s = r.until("the next try is over", |s| s.transport != Transport::Loading).await;
    assert_eq!((s.transport, s.position, s.error), (Transport::Paused, Position(20_000), None));
    r.back.store(true, Ordering::SeqCst);
    r.send(Command::Play).await;
    r.playing(80).await;
    assert_eq!(r.snaps.borrow().position, Position(20_000));
    let kinds: Vec<_> = r.events().into_iter().map(|e| e.3).collect();
    let at = Position(20_000);
    assert_eq!(kinds, [started(0), PlayEventKind::Paused { at }, PlayEventKind::Resumed { at }], "one play");
}

#[tokio::test(start_paused = true)]
async fn a_song_waited_for_in_vain_is_paused_where_it_was() {
    let mut r = rig_at(true);
    r.back.store(true, Ordering::SeqCst);
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[80]), start: 0 })).await;
    r.playing(80).await;
    r.clock.advance(Duration::from_secs(20));
    r.back.store(false, Ordering::SeqCst);
    r.ctl.fail("the connection was lost");
    tokio::time::sleep(Duration::from_secs(700)).await;
    let s = r.snaps.borrow().clone();
    assert_eq!((s.transport, s.position, s.failures), (Transport::Paused, Position(20_000), 1));
    assert_eq!(s.error.as_deref(), Some("not on this device"));
    assert_eq!(r.events().last().map(|e| e.3), Some(PlayEventKind::Paused { at: Position(20_000) }));
}

/// The connection of a paused song dies: that is found out by whoever presses play, and mended then.
#[tokio::test]
async fn a_song_that_breaks_while_it_is_paused_goes_on_from_there() {
    let mut r = rig();
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1]), start: 0 })).await;
    r.playing(1).await;
    r.clock.advance(Duration::from_secs(20));
    r.send(Command::Pause).await;
    r.ctl.fail("connection reset");
    tokio::time::sleep(Duration::from_millis(50)).await;
    let s = r.snaps.borrow().clone();
    assert_eq!((s.transport, s.position, s.error), (Transport::Paused, Position(20_000), None));
    r.send(Command::Play).await;
    r.playing(1).await;
    assert_eq!(r.snaps.borrow().position, Position(20_000));
    assert_eq!(r.plays().len(), 1, "{:?}", r.events());
}

/// The song ended just as pause was pressed: the next one played all the same.
#[tokio::test]
async fn a_pause_at_the_very_end_of_a_song_holds() {
    let mut r = rig();
    let waits =
        |n: i64| move |s: &Snapshot| s.transport == Transport::Paused && s.queue.current_track() == Some(tid(n));
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1, 2, 3]), start: 0 })).await;
    r.playing(1).await;
    r.until_preloaded().await;
    r.clock.advance(Duration::from_secs(200));
    r.send(Command::Pause).await;
    r.ctl.finish(); // the one loaded ahead took over
    r.until("the second waits", waits(2)).await;
    assert!(!r.ctl.loaded().unwrap().2, "no sound");
    assert!(r.events().iter().all(|e| e.0 == 1), "it isn't played yet: {:?}", r.events());
    r.send(Command::Play).await;
    r.playing(2).await;
    assert_eq!(r.events().last().map(|e| (e.0, e.3)), Some((2, started(0))));

    r.send(Command::Pause).await;
    let load = r.ctl.loaded().unwrap().0;
    r.ctl.emit(BackendEvent::Ended { load, at: Position(0) });
    r.until("the third waits", waits(3)).await;
    assert!(!r.ctl.loaded().unwrap().2, "no sound");
}
