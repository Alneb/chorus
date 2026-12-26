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
        moved: None,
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
            moved: None,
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

/// A radio of eight songs in a queue that plays the first, and their entries.
fn playing() -> (Running, Queue, Vec<EntryId>) {
    let of = RadioOf { kind: RadioFrom::Artist, item: Uuid::nil(), name: "Alder".to_owned() };
    let mut radio = Running::new(of, Controls::default(), 1, UnixMs(0));
    let mut queue = Queue::default();
    let tracks = (1..=8).map(TrackUid::from_u128).collect();
    queue.apply(QueueOp::Replace { tracks, start: 0 }).unwrap();
    for (e, recording) in queue.entries().iter().zip(1..) {
        radio.placed.push(Placed {
            entry: e.id,
            track: e.track,
            recording,
            back: false,
            why: Reason::Back { to: String::new() },
            known: Known::New,
            moved: None,
        });
    }
    let entries = queue.entries().iter().map(|e| e.id).collect();
    (radio, queue, entries)
}

fn put(radio: &mut Running, queue: &mut Queue, entry: EntryId, beside: EntryId) {
    let op = QueueOp::Arrange { entries: vec![entry], beside, after: true };
    let entries = moves(&op);
    queue.apply(op).unwrap();
    radio.arranged(queue, &entries);
}

/// Owner, 2026-12-26: "it was constantly changing and at some point the move would not be applied".
#[test]
fn what_a_person_placed_stays_with_all_before_it() {
    let (mut radio, mut queue, e) = playing();
    assert_eq!(radio.stay(&queue), FIXED);
    put(&mut radio, &mut queue, e[7], e[4]);
    assert_eq!(radio.stay(&queue), 5, "2 3 4 5 and the one moved");
    assert_eq!(radio.held(&queue, &[]), Some(e[7]));
    assert_eq!(radio.held(&queue, &[e[7]]), None, "it was hidden");
    // New songs come behind it.
    let QueueOp::Insert { after, .. } = follows(&queue, radio.held(&queue, &[]), &[e[5], e[6]], Vec::new()) else {
        panic!("not into the list");
    };
    assert_eq!(after, e[7]);
    assert!(!radio.chooses_again(Look::Found, &queue, 0) && !radio.chooses_again(Look::Happened, &queue, 0));
    assert!(radio.chooses_again(Look::Happened, &queue, 1), "a song was skipped");
    // A song of their own holds what is before it too.
    queue.apply(QueueOp::Fill { tracks: vec![TrackUid::from_u128(99)], beside: e[6], after: true }).unwrap();
    assert_eq!(radio.stay(&queue), 7);
}

/// Owner, 2026-12-26: a song moved nearer "could be good".
#[test]
fn a_move_says_something_of_the_song_that_was_moved_only() {
    let (mut radio, mut queue, e) = playing();
    let said =
        |radio: &Running| -> Vec<Option<Went>> { radio.placed.iter().map(|p| p.moved.map(Moved::went)).collect() };
    put(&mut radio, &mut queue, e[6], e[1]);
    put(&mut radio, &mut queue, e[2], e[7]);
    let mut expected = vec![None; 8];
    expected[6] = Some(Went::Raised);
    expected[2] = Some(Went::Lowered);
    assert_eq!(said(&radio), expected);
    // Moved again it counts once, from where the radio had it.
    put(&mut radio, &mut queue, e[6], e[7]);
    expected[6] = Some(Went::Open);
    assert_eq!(said(&radio), expected, "the seventh again");
    put(&mut radio, &mut queue, e[6], e[2]);
    expected[6] = Some(Went::Lowered);
    assert_eq!(said(&radio), expected);
}

/// Songs are chosen beside the listener's edits: what they moved meanwhile isn't forgotten.
#[test]
fn a_move_made_while_songs_were_chosen_is_kept() {
    let (mut radio, mut queue, e) = playing();
    let mut chosen = radio.clone();
    put(&mut radio, &mut queue, e[7], e[4]);
    let mut kept = Kept { running: Some(radio), ..Kept::default() };
    kept.take_up(&mut chosen);
    assert_eq!(kept.running.unwrap().stay(&queue), 5);
}
