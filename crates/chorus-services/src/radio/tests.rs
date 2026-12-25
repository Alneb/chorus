use super::*;

#[test]
fn new_songs_go_where_the_old_ones_stood_and_never_behind_the_playing_one() {
    let tracks: Vec<TrackUid> = (1..=5).map(TrackUid::from_u128).collect();
    let mut queue = Queue::default();
    let op =
        QueueOp::PlayContext { source: chorus_domain::queue::ContextRef::default(), tracks, start: Some(2), seed: 1 };
    queue.apply(op).unwrap();
    let e: Vec<EntryId> = queue.entries().iter().map(|e| e.id).collect();
    let after = |queue: &Queue, last, gone: &[EntryId]| match follows(queue, last, gone, Vec::new()) {
        QueueOp::Insert { after, .. } => Some(after),
        _ => None,
    };
    assert_eq!(after(&queue, Some(e[3]), &[e[4]]), Some(e[3]));
    assert_eq!(after(&queue, None, &[e[4]]), Some(e[3]), "one that is not the radio's");
    assert_eq!(after(&queue, None, &[e[3], e[4]]), Some(e[2]));
    assert_eq!(after(&queue, None, &[]), Some(e[4]));
    // A song of the user queue can't be inserted behind.
    queue.apply(QueueOp::PlayNext { tracks: vec![TrackUid::from_u128(9)] }).unwrap();
    let own = queue.user()[0].id;
    assert_eq!(after(&queue, Some(own), &[e[3]]), Some(e[2]));
    let mut bare = Queue::default();
    bare.apply(QueueOp::Append { tracks: vec![TrackUid::from_u128(9)] }).unwrap();
    assert_eq!(after(&bare, bare.current(), &[]), None);
}

/// A list was played while the radio before it chose songs: the old one was written over the new one, whose queue
/// then ran out.
#[test]
fn a_radio_that_began_meanwhile_stays() {
    let of = RadioOf { kind: RadioFrom::Queue, item: Uuid::nil(), name: "Alder".to_owned() };
    let radio = |seed: u64, since: i64| Running::new(of.clone(), Controls::default(), seed, UnixMs(since));
    let mut kept = Kept { running: Some(radio(2, 20)), ..Kept::default() };
    kept.take_up(&mut radio(1, 10));
    assert_eq!(kept.running, Some(radio(2, 20)));
    // One planned later takes its turn, and is not planned any more.
    kept.planned = Some(radio(3, 30));
    kept.take_up(&mut radio(3, 30));
    assert_eq!((&kept.running, &kept.planned), (&Some(radio(3, 30)), &None));
}

#[test]
fn what_the_last_radios_began_with_is_remembered_and_the_oldest_forgotten() {
    let placed = |recording: i64| Placed {
        entry: EntryId::NONE,
        track: TrackUid::from_u128(1),
        recording,
        back: false,
        why: Reason::Back { to: String::new() },
        known: Known::New,
    };
    let mut kept = Kept::default();
    for radio in 0..7 {
        kept.began(&(0..10).map(|i| placed(radio * 10 + i)).collect::<Vec<_>>());
    }
    assert_eq!(kept.gave, (10..70).collect::<Vec<_>>());
}

#[test]
fn a_radio_through_the_taste_leaves_the_controls_of_the_others_alone() {
    let radio = |kind: RadioFrom, controls: Controls, seed: u64| {
        let of = RadioOf { kind, item: Uuid::nil(), name: String::new() };
        Running::new(of, controls, seed, UnixMs(i64::try_from(seed).unwrap()))
    };
    let set = Controls { wander: 10, fresh: 20, language: 30 };
    let mut kept = Kept::default();
    kept.take_up(&mut radio(RadioFrom::Song, set, 1));
    // It chooses songs more than once.
    for _ in 0..2 {
        kept.take_up(&mut radio(RadioFrom::Taste, Controls::DISCOVERS, 2));
        assert_eq!(kept.controls(), set);
    }
    kept.take_up(&mut radio(RadioFrom::Song, Controls::default(), 3));
    assert_eq!(kept.controls(), Controls::default());
}

/// Seen once in the API's tests, 2026-12-24: the radio that played had most songs of the next one, which was taken
/// for running on that queue and was gone when its own came.
#[test]
fn a_planned_radio_is_not_the_one_that_plays_the_same_songs_in_another_order() {
    let of = RadioOf { kind: RadioFrom::Song, item: Uuid::nil(), name: "Birch 1".to_owned() };
    let mut planned = Running::new(of, Controls::default(), 1, UnixMs(0));
    for n in 1..=6_u8 {
        planned.placed.push(Placed {
            entry: EntryId::NONE,
            track: TrackUid::from_u128(n.into()),
            recording: n.into(),
            back: false,
            why: Reason::Back { to: String::new() },
            known: Known::New,
        });
    }
    let plays = |tracks: &[u128]| {
        let mut queue = Queue::default();
        let tracks = tracks.iter().map(|t| TrackUid::from_u128(*t)).collect();
        queue.apply(QueueOp::Replace { tracks, start: 0 }).unwrap();
        planned.begun(&queue).map(|r| r.placed.len())
    };
    assert_eq!(plays(&[1, 2, 3, 4, 5, 6]), Some(6));
    assert_eq!(plays(&[1, 2, 4, 5, 6]), Some(5), "an app leaves out one it doesn't know yet");
    assert_eq!(plays(&[9, 3, 1, 5, 2, 6, 4]), None, "another radio");
    assert_eq!(plays(&[1, 2, 3]), None, "too few of them");
    assert_eq!(plays(&[2, 3, 4, 5, 6]), None, "it doesn't begin with its song");
}
