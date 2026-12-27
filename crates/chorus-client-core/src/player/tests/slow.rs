//! A slow network, and a library that is busy: music begins as soon as it can, and what it waited for is told.

use super::*;

/// A sync or a big list reads the library, and the shuffle's question about it isn't answered.
#[tokio::test(start_paused = true)]
async fn a_busy_library_does_not_hold_up_a_shuffle() {
    let mut r = rig();
    r.send(Command::Edit(QueueOp::Append { tracks: tracks(&[61, 1, 2]) })).await;
    let begun = tokio::time::Instant::now();
    let op = QueueOp::SetShuffle { shuffle: Some(chorus_domain::shuffle::Algorithm::Spread), seed: 42 };
    r.send(Command::Edit(op)).await;
    r.send(Command::Play).await;
    r.until("music", |s| s.transport == Transport::Playing).await;
    assert!(begun.elapsed() < KNOWN_WITHIN * 2, "{:?}", begun.elapsed());
}

#[tokio::test(start_paused = true)]
async fn a_song_that_takes_long_to_begin_is_told_with_what_it_waited_for() {
    let mut r = rig();
    r.send(Command::Edit(QueueOp::Replace { tracks: tracks(&[1, 62]), start: 0 })).await;
    r.playing(1).await;
    assert_eq!(r.snaps.borrow().slow, SlowBegins::default());
    r.send(Command::Next).await;
    tokio::time::sleep(Duration::from_secs(6)).await;
    r.playing(62).await;
    let slow = r.snaps.borrow().slow.clone();
    assert_eq!(slow.count, 1);
    // The five seconds, and the pause of a skip soon after another start.
    assert!(
        slow.last.starts_with("a song took 5.4 s") && slow.last.contains("5.4 s to find what plays it"),
        "{slow:?}"
    );
}
