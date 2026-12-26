//! The two-layer queue's tests (docs/design/SHUFFLE.md §Tests, the queue table).

use proptest::prelude::*;

use super::*;

mod whole;

fn t(n: i64) -> Uid<Track> {
    Uid::from_uuid(uuid::Uuid::from_u128(n.unsigned_abs().into()))
}

fn ts(ns: &[i64]) -> Vec<Uid<Track>> {
    ns.iter().map(|n| t(*n)).collect()
}

fn num(track: Uid<Track>) -> i64 {
    i64::try_from(track.uuid().as_u128()).unwrap()
}

/// The flat view as track numbers.
fn flat(q: &Queue) -> Vec<i64> {
    q.entries().iter().map(|e| num(e.track)).collect()
}

fn now(q: &Queue) -> Option<i64> {
    q.current_track().map(num)
}

fn advance(q: &mut Queue) {
    q.apply(QueueOp::Advance { from: q.current() }).unwrap();
}

fn album(q: &mut Queue, ns: &[i64], start: Option<usize>) {
    q.apply(QueueOp::PlayContext { source: ContextRef::Tracks, tracks: ts(ns), start, seed: 7 }).unwrap();
}

#[test]
fn an_album_from_its_third_track() {
    let mut q = Queue::default();
    album(&mut q, &[1, 2, 3, 4], Some(2));
    assert_eq!(now(&q), Some(3));
    assert_eq!(flat(&q), [1, 2, 3, 4]);
    advance(&mut q);
    assert_eq!(now(&q), Some(4));
    advance(&mut q);
    assert_eq!(now(&q), None, "the end (repeat off)");
}

#[test]
fn user_queue_plays_before_the_context() {
    let mut q = Queue::default();
    album(&mut q, &[1, 2, 3], Some(0));
    q.apply(QueueOp::Append { tracks: ts(&[9]) }).unwrap();
    assert_eq!(flat(&q), [1, 9, 2, 3], "the flat view: current, user queue, rest of the context");
    advance(&mut q);
    assert_eq!(now(&q), Some(9));
    advance(&mut q);
    assert_eq!(now(&q), Some(2), "the context continues where it was");
}

#[test]
fn play_next_goes_to_the_front_add_to_the_end() {
    let mut q = Queue::default();
    album(&mut q, &[1, 2], Some(0));
    q.apply(QueueOp::Append { tracks: ts(&[7]) }).unwrap();
    q.apply(QueueOp::PlayNext { tracks: ts(&[8]) }).unwrap();
    q.apply(QueueOp::PlayNext { tracks: ts(&[9]) }).unwrap();
    let user: Vec<i64> = q.user().iter().map(|e| num(e.track)).collect();
    assert_eq!(user, [9, 8, 7]);
}

#[test]
fn a_new_context_replaces_the_user_queue_too() {
    let mut q = Queue::default();
    album(&mut q, &[1, 2], Some(0));
    q.apply(QueueOp::Append { tracks: ts(&[9]) }).unwrap();
    album(&mut q, &[5, 6], Some(0));
    assert_eq!(q.user(), []);
    assert_eq!(flat(&q), [5, 6]);
}

/// The owner, 2026-12-26: the previous songs are those of this queue, not of what played before it.
#[test]
fn another_list_begins_without_previous_songs() {
    let mut q = Queue::default();
    album(&mut q, &[1, 2], Some(0));
    advance(&mut q);
    let old = q.current().unwrap();
    album(&mut q, &[5, 6], Some(0));
    assert_eq!(q.history().count(), 0);
    assert_eq!(q.apply(QueueOp::Jump { entry: old }), Err(QueueError::UnknownEntry(old)));
    assert_eq!(now(&q), Some(5));
}

/// The owner, 2026-12-26: "it literally goes back on the queue, not only replace the current song".
#[test]
fn a_previous_song_takes_the_whole_queue_back() {
    let mut q = Queue::default();
    album(&mut q, &[1, 2, 3, 4, 5], Some(0));
    let first = q.current().unwrap();
    advance(&mut q);
    q.apply(QueueOp::Append { tracks: ts(&[90, 91]) }).unwrap();
    for _ in 0..3 {
        advance(&mut q);
    }
    let played = |q: &Queue| q.history().map(|e| num(e.track)).collect::<Vec<_>>();
    assert_eq!((now(&q), played(&q)), (Some(3), vec![1, 2, 90, 91]));
    q.apply(QueueOp::Jump { entry: first }).unwrap();
    assert_eq!((now(&q), played(&q)), (Some(1), vec![]), "nothing played before it yet");
    let mut q = q.validate().unwrap();
    let mut again = Vec::new();
    while let Some(track) = now(&q) {
        again.push(track);
        advance(&mut q);
    }
    assert_eq!(again, [1, 90, 91, 2, 3, 4, 5], "all that followed comes again, by hand first as always");
}

/// The owner, 2026-12-26: "if i skip a song the ones i did not play dont end up of the previous list".
#[test]
fn songs_passed_over_are_previous_songs() {
    let before = |q: &Queue| q.history().map(|e| num(e.track)).collect::<Vec<_>>();
    let mut q = Queue::default();
    album(&mut q, &[1, 2, 3, 4, 5], Some(0));
    let ids: Vec<_> = q.entries().iter().map(|e| e.id).collect();
    q.apply(QueueOp::Jump { entry: ids[3] }).unwrap();
    assert_eq!((now(&q), before(&q)), (Some(4), vec![1, 2, 3]));
    let mut q = q.validate().unwrap();
    q.apply(QueueOp::Previous { from: q.current() }).unwrap();
    assert_eq!((now(&q), before(&q)), (Some(3), vec![1, 2]), "back is one up in that list");
    q.apply(QueueOp::Jump { entry: ids[1] }).unwrap();
    advance(&mut q);
    assert_eq!((now(&q), before(&q)), (Some(3), vec![1, 2]), "and nothing is there twice");

    // Those queued by hand are not lost either.
    q.apply(QueueOp::Append { tracks: ts(&[7, 8, 9]) }).unwrap();
    let nine = q.user()[2].id;
    q.apply(QueueOp::Jump { entry: nine }).unwrap();
    assert_eq!((now(&q), before(&q)), (Some(9), vec![1, 2, 3, 7, 8]));
    advance(&mut q);
    assert_eq!(now(&q), Some(4));
}

/// The same for a list that begins in the middle; mixed, nothing lies before its first song.
#[test]
fn a_list_begun_in_the_middle_has_the_songs_above_as_previous_ones() {
    let before = |q: &Queue| q.history().map(|e| num(e.track)).collect::<Vec<_>>();
    let mut q = Queue::default();
    album(&mut q, &[1, 2, 3, 4], Some(2));
    assert_eq!((now(&q), before(&q)), (Some(3), vec![1, 2]));
    q.apply(QueueOp::Previous { from: q.current() }).unwrap();
    assert_eq!((now(&q), before(&q)), (Some(2), vec![1]));
    q.apply(QueueOp::SetShuffle { shuffle: Some(Algorithm::Pure), seed: 5 }).unwrap();
    album(&mut q, &[1, 2, 3, 4], Some(2));
    assert_eq!((now(&q), before(&q)), (Some(3), vec![]));
}

/// Repeated, a list comes to a song again that played before: tapped among what comes, it is gone on to.
#[test]
fn a_song_to_come_again_is_gone_on_to() {
    let mut q = Queue::default();
    album(&mut q, &[1, 2, 3], Some(0));
    q.apply(QueueOp::SetRepeat { repeat: Repeat::All }).unwrap();
    let third = q.entries()[2].id;
    for _ in 0..3 {
        advance(&mut q);
    }
    assert_eq!(now(&q), Some(1), "the second round");
    q.apply(QueueOp::Jump { entry: third }).unwrap();
    assert_eq!(
        (now(&q), q.history().count()),
        (Some(3), 5),
        "the round before, this one's first, and the one passed over"
    );
}

#[test]
fn user_queue_is_never_shuffled() {
    let mut q = Queue::default();
    album(&mut q, &(1..=20).collect::<Vec<_>>(), Some(0));
    q.apply(QueueOp::Append { tracks: ts(&[90, 91, 92]) }).unwrap();
    for a in [Algorithm::Pure, Algorithm::Spread, Algorithm::Weighted] {
        q.apply(QueueOp::SetShuffle { shuffle: Some(a), seed: 3 }).unwrap();
        let user: Vec<i64> = q.user().iter().map(|e| num(e.track)).collect();
        assert_eq!(user, [90, 91, 92], "{a:?}");
    }
}

#[test]
fn shuffle_on_keeps_the_current_track_first_and_off_restores_the_order() {
    let mut q = Queue::default();
    let tracks: Vec<i64> = (1..=10).collect();
    album(&mut q, &tracks, Some(3));
    q.apply(QueueOp::SetShuffle { shuffle: Some(Algorithm::Pure), seed: 11 }).unwrap();
    assert_eq!(now(&q), Some(4));
    let shuffled = flat(&q);
    assert_eq!(shuffled[0], 4, "the current track leads the shuffled order: {shuffled:?}");
    assert_ne!(shuffled, tracks);
    advance(&mut q);
    advance(&mut q);
    let playing = now(&q).unwrap();
    q.apply(QueueOp::SetShuffle { shuffle: None, seed: 0 }).unwrap();
    assert_eq!(now(&q), Some(playing));
    advance(&mut q);
    let after = if playing == 10 { None } else { Some(playing + 1) };
    assert_eq!(now(&q), after, "off continues at the context's next track");
}

#[test]
fn a_shuffled_context_starts_at_the_pick() {
    let mut q = Queue::default();
    q.apply(QueueOp::SetShuffle { shuffle: Some(Algorithm::Spread), seed: 1 }).unwrap();
    album(&mut q, &(1..=8).collect::<Vec<_>>(), Some(5));
    assert_eq!(now(&q), Some(6));
    let mut played = vec![6];
    for _ in 0..7 {
        advance(&mut q);
        played.push(now(&q).unwrap());
    }
    played.sort_unstable();
    assert_eq!(played, (1..=8).collect::<Vec<_>>(), "every track once");
}

#[test]
fn advance_is_conditional() {
    let mut q = Queue::default();
    album(&mut q, &[1, 2, 3], Some(0));
    let first = q.current();
    advance(&mut q);
    assert_eq!(q.apply(QueueOp::Advance { from: first }), Err(QueueError::NotCurrent(first)), "a doubled advance");
    assert_eq!(now(&q), Some(2));
}

#[test]
fn previous_goes_back_and_the_user_entry_returns_to_the_queue() {
    let mut q = Queue::default();
    album(&mut q, &[1, 2, 3], Some(0));
    q.apply(QueueOp::Append { tracks: ts(&[9]) }).unwrap();
    advance(&mut q); // 9 (user)
    q.apply(QueueOp::Previous { from: q.current() }).unwrap();
    assert_eq!(now(&q), Some(1));
    assert_eq!(q.user().len(), 1, "9 is back at the front of the user queue");
    advance(&mut q);
    assert_eq!(now(&q), Some(9));
    advance(&mut q);
    assert_eq!(now(&q), Some(2));
}

#[test]
fn jump_into_the_user_queue_leaves_the_entries_before_it_behind() {
    let mut q = Queue::default();
    album(&mut q, &[1, 2], Some(0));
    q.apply(QueueOp::Append { tracks: ts(&[7, 8, 9]) }).unwrap();
    let nine = q.user()[2].id;
    q.apply(QueueOp::Jump { entry: nine }).unwrap();
    assert_eq!(now(&q), Some(9));
    assert_eq!(q.user(), &[]);
}

#[test]
fn repeat_all_starts_a_new_pass_with_a_new_order() {
    let mut q = Queue::default();
    q.apply(QueueOp::SetRepeat { repeat: Repeat::All }).unwrap();
    q.apply(QueueOp::SetShuffle { shuffle: Some(Algorithm::Pure), seed: 5 }).unwrap();
    album(&mut q, &(1..=12).collect::<Vec<_>>(), None);
    let pass = |q: &mut Queue| {
        let mut v = vec![now(q).unwrap()];
        for _ in 0..11 {
            advance(q);
            v.push(now(q).unwrap());
        }
        advance(q);
        v
    };
    let p0 = pass(&mut q);
    let p1 = pass(&mut q);
    assert_ne!(p0, p1, "a new order each pass");
    let g = 12 / 4;
    for x in &p1[..g] {
        assert!(!p0[12 - g..].contains(x), "{x} replays across the seam: {p0:?} / {p1:?}");
    }
}

#[test]
fn removing_the_current_entry_plays_what_comes_next() {
    let mut q = Queue::default();
    album(&mut q, &[1, 2, 3], Some(1));
    q.apply(QueueOp::Remove { entries: vec![q.current().unwrap()] }).unwrap();
    assert_eq!(now(&q), Some(3));
    assert_eq!(flat(&q), [1, 3]);
}

#[test]
fn a_context_entry_moved_into_the_user_queue_is_promoted() {
    let mut q = Queue::default();
    album(&mut q, &[1, 2, 3, 4], Some(0));
    let four = q.entries()[3].id;
    q.apply(QueueOp::Move { entry: four, before: None }).unwrap();
    assert_eq!(q.user().iter().map(|e| num(e.track)).collect::<Vec<_>>(), [4]);
    assert_eq!(flat(&q), [1, 4, 2, 3]);
}

/// The queue as it is dragged: within either layer, between them, and several at once.
#[test]
fn entries_to_come_go_where_they_are_put() {
    let mut q = Queue::default();
    album(&mut q, &[1, 2, 3, 4, 5], Some(1));
    let id = |q: &Queue, n| q.entries().iter().find(|e| num(e.track) == n).unwrap().id;
    let put = |q: &mut Queue, ns: &[i64], beside, after| {
        let entries = ns.iter().map(|n| id(q, *n)).collect();
        q.apply(QueueOp::Arrange { entries, beside: id(q, beside), after }).map(drop)
    };
    put(&mut q, &[5], 3, false).unwrap();
    assert_eq!(flat(&q), [1, 2, 5, 3, 4], "within the list");
    put(&mut q, &[4], 2, true).unwrap();
    assert_eq!(flat(&q), [1, 2, 4, 5, 3], "right after what plays");
    q.apply(QueueOp::Append { tracks: ts(&[8, 9]) }).unwrap();
    put(&mut q, &[3], 9, false).unwrap();
    assert_eq!(flat(&q), [1, 2, 8, 3, 9, 4, 5], "into what was queued by hand");
    assert_eq!(q.user().len(), 3);
    put(&mut q, &[9, 8], 5, true).unwrap();
    assert_eq!(flat(&q), [1, 2, 3, 4, 5, 9, 8], "and out of it, several in the order given");
    assert_eq!(q.user().len(), 1);
    let before = q.clone();
    assert!(put(&mut q, &[2], 5, true).is_err(), "what plays stays");
    assert!(put(&mut q, &[1], 5, true).is_err(), "what has played too");
    assert!(put(&mut q, &[5], 1, true).is_err(), "nothing goes into the past");
    assert!(put(&mut q, &[5], 5, true).is_err());
    assert_eq!(q, before);
    for n in [3, 4, 5, 9, 8] {
        advance(&mut q);
        assert_eq!(now(&q), Some(n));
    }
}

#[test]
fn a_shuffled_order_is_rearranged_and_the_list_keeps_its_own() {
    let mut q = Queue::default();
    q.apply(QueueOp::SetShuffle { shuffle: Some(Algorithm::Pure), seed: 3 }).unwrap();
    album(&mut q, &[1, 2, 3, 4, 5, 6], Some(0));
    let order = flat(&q);
    let ids: Vec<_> = q.entries().iter().map(|e| e.id).collect();
    q.apply(QueueOp::Arrange { entries: vec![ids[5]], beside: ids[1], after: false }).unwrap();
    assert_eq!(flat(&q), [order[0], order[5], order[1], order[2], order[3], order[4]]);
    assert!(q.clone().validate().is_ok());
}

#[test]
fn failed_edits_change_nothing() {
    let mut q = Queue::default();
    q.apply(QueueOp::Append { tracks: ts(&[1]) }).unwrap();
    let before = q.clone();
    assert!(q.apply(QueueOp::Jump { entry: EntryId(99) }).is_err());
    assert!(q.apply(QueueOp::Replace { tracks: ts(&[1]), start: 1 }).is_err());
    assert!(q.apply(QueueOp::Remove { entries: vec![EntryId(0), EntryId(42)] }).is_err());
    assert!(q.apply(QueueOp::Append { tracks: vec![t(1); MAX_USER + 1] }).is_err());
    assert!(q.apply(QueueOp::Advance { from: Some(EntryId(77)) }).is_err());
    assert_eq!(q, before);
}

#[test]
fn a_v1_queue_reads_as_one_context() {
    let v1 = r#"{"version":3,"entries":[{"id":0,"track":"00000000-0000-0000-0000-000000000005"},{"id":1,"track":"00000000-0000-0000-0000-000000000006"}],"current":1,"repeat":"all","next_id":2}"#;
    let q: Queue = serde_json::from_str(v1).unwrap();
    let q = q.validate().unwrap();
    assert_eq!((q.version(), q.repeat(), now(&q)), (QueueVersion(3), Repeat::All, Some(6)));
    assert_eq!(flat(&q), [5, 6]);
    assert_eq!(q.source(), Some(&ContextRef::Tracks));
    let dangling = r#"{"version":3,"next_id":1,"repeat":"off","shuffle":null,"now":{"layer":"context","slot":4},"user":[],"context":null,"history":[]}"#;
    let q: Queue = serde_json::from_str(dangling).unwrap();
    assert!(matches!(q.validate(), Err(QueueError::Inconsistent(_))));
}

fn op() -> impl Strategy<Value = QueueOp> {
    let tracks = prop::collection::vec((1i64..20).prop_map(t), 0..6);
    let id = (0u64..40).prop_map(EntryId);
    let algo = prop_oneof![Just(None), prop::sample::select(Algorithm::ALL.to_vec()).prop_map(Some),];
    prop_oneof![
        (tracks.clone(), prop::option::of(0usize..6), any::<u64>())
            .prop_map(|(tracks, start, seed)| QueueOp::PlayContext { source: ContextRef::Tracks, tracks, start, seed }),
        (tracks.clone(), 0usize..6).prop_map(|(tracks, start)| QueueOp::Replace { tracks, start }),
        tracks.clone().prop_map(|tracks| QueueOp::Append { tracks }),
        tracks.prop_map(|tracks| QueueOp::PlayNext { tracks }),
        prop::collection::vec(id.clone(), 0..3).prop_map(|entries| QueueOp::Remove { entries }),
        (id.clone(), prop::option::of(id.clone())).prop_map(|(entry, before)| QueueOp::Move { entry, before }),
        (prop::collection::vec(id.clone(), 0..4), id.clone(), any::<bool>())
            .prop_map(|(entries, beside, after)| QueueOp::Arrange { entries, beside, after }),
        id.clone().prop_map(|entry| QueueOp::Jump { entry }),
        prop::option::of(id.clone()).prop_map(|from| QueueOp::Advance { from }),
        prop::option::of(id).prop_map(|from| QueueOp::Previous { from }),
        (algo, any::<u64>()).prop_map(|(shuffle, seed)| QueueOp::SetShuffle { shuffle, seed }),
        Just(QueueOp::ClearUserQueue),
        Just(QueueOp::Clear),
        prop_oneof![Just(Repeat::Off), Just(Repeat::All), Just(Repeat::One)]
            .prop_map(|repeat| QueueOp::SetRepeat { repeat }),
    ]
}

/// Ops that name the current entry, so `Advance`/`Previous` get exercised, not only refused.
fn fix_from(q: &Queue, op: QueueOp) -> QueueOp {
    match op {
        QueueOp::Advance { .. } => QueueOp::Advance { from: q.current() },
        QueueOp::Previous { .. } => QueueOp::Previous { from: q.current() },
        other => other,
    }
}

proptest! {
    /// Any sequence of edits keeps every invariant, and the version counts successes exactly.
    #[test]
    fn invariants_survive_any_edit_sequence(ops in prop::collection::vec(op(), 0..60)) {
        let mut q = Queue::default();
        let mut ok = 0;
        for op in ops {
            let op = fix_from(&q, op);
            let before = q.clone();
            if q.apply(op).is_ok() {
                ok += 1;
            } else {
                prop_assert_eq!(&q, &before);
            }
            prop_assert!(q.clone().validate().is_ok(), "{:?}", q);
            // The flat view lists each entry once, and the current entry is in it.
            let flat = q.entries();
            let mut ids: Vec<EntryId> = flat.iter().map(|e| e.id).collect();
            ids.sort_unstable();
            ids.dedup();
            prop_assert_eq!(ids.len(), flat.len());
            if let Some(c) = q.current() {
                prop_assert!(flat.iter().any(|e| e.id == c));
            }
        }
        prop_assert_eq!(q.version(), QueueVersion(ok));
        // A round trip through storage gives the same queue.
        let back: Queue = serde_json::from_str(&serde_json::to_string(&q).unwrap()).unwrap();
        prop_assert_eq!(back, q);
    }
}

#[test]
fn songs_found_while_a_context_plays_go_after_their_entry_and_never_into_the_past() {
    for shuffle in [None, Some(Algorithm::Pure)] {
        let t = |n: u128| Uid::from_u128(n);
        let mut q = Queue::default();
        q.apply(QueueOp::SetShuffle { shuffle, seed: 7 }).unwrap();
        let tracks: Vec<TrackUid> = (1..=5).map(t).collect();
        q.apply(QueueOp::PlayContext { source: ContextRef::Library { whole: false }, tracks, start: Some(1), seed: 7 })
            .unwrap();
        let current = q.current();
        let before = q.entries();
        let last = before.last().unwrap().id;
        q.apply(QueueOp::Insert { after: last, tracks: vec![t(9)] }).unwrap();
        assert_eq!(q.entries().last().unwrap().track, t(9), "{shuffle:?}");
        // After an entry that has played: next, not behind the playing one.
        q.apply(QueueOp::Advance { from: current }).unwrap();
        let playing = q.current();
        q.apply(QueueOp::Insert { after: current.unwrap(), tracks: vec![t(10), t(11)] }).unwrap();
        assert_eq!(q.current(), playing, "{shuffle:?}");
        assert_eq!(q.upcoming(3)[1..], [t(10), t(11)], "{shuffle:?}");
        let q = q.validate().unwrap();
        assert_eq!(q.entries().len(), 8);
        assert!(q.clone().apply(QueueOp::Insert { after: EntryId(99), tracks: vec![t(1)] }).is_err());
    }
}

#[test]
fn more_songs_follow_the_last_one_in_the_order_played() {
    let t = |n: u128| Uid::from_u128(n);
    for shuffle in [None, Some(Algorithm::Pure)] {
        let mut q = Queue::default();
        assert!(!q.at_the_end(), "nothing plays");
        q.apply(QueueOp::SetShuffle { shuffle, seed: 3 }).unwrap();
        let tracks = (1..=4).map(t).collect();
        q.apply(QueueOp::PlayContext { source: ContextRef::Library { whole: false }, tracks, start: Some(0), seed: 3 })
            .unwrap();
        while !q.at_the_end() {
            q.apply(QueueOp::Advance { from: q.current() }).unwrap();
        }
        assert_eq!(q.upcoming(9).len(), 1);
        q.apply(q.follow_with(vec![t(10), t(11)])).unwrap();
        assert_eq!(q.upcoming(9)[1..], [t(10), t(11)], "{shuffle:?}");
        assert!(!q.at_the_end());
    }
    // A queued song alone; and one that is played again has no end.
    let mut q = Queue::default();
    q.apply(QueueOp::Append { tracks: vec![t(1)] }).unwrap();
    assert!(q.at_the_end());
    q.apply(q.follow_with(vec![t(2)])).unwrap();
    assert_eq!(q.upcoming(9), [t(1), t(2)]);
    q.apply(QueueOp::Advance { from: q.current() }).unwrap();
    q.apply(QueueOp::SetRepeat { repeat: Repeat::One }).unwrap();
    assert!(!q.at_the_end());
}

#[test]
fn an_album_begun_in_the_middle_is_filled_in_around_what_plays_and_repeats_from_its_start() {
    for shuffle in [None, Some(Algorithm::Pure)] {
        let t = |n: u128| Uid::from_u128(n);
        let mut q = Queue::default();
        q.apply(QueueOp::SetShuffle { shuffle, seed: 7 }).unwrap();
        q.apply(QueueOp::SetRepeat { repeat: Repeat::All }).unwrap();
        // Songs 2, 4 and 6 are known; 4 plays.
        let tracks = vec![t(2), t(4), t(6)];
        q.apply(QueueOp::PlayContext { source: ContextRef::Library { whole: false }, tracks, start: Some(1), seed: 7 })
            .unwrap();
        let of = |q: &Queue, n: u128| q.entries().iter().find(|e| e.track == t(n)).unwrap().id;
        let playing = q.current();
        for (new, beside, after) in [(1, 2, false), (3, 4, false), (5, 4, true), (7, 6, true)] {
            let beside = of(&q, beside);
            q.apply(QueueOp::Fill { tracks: vec![t(new)], beside, after }).unwrap();
            assert_eq!(q.current(), playing, "{shuffle:?}");
        }
        let mut q = q.validate().unwrap();
        assert_eq!(q.entries().len(), 7);
        if shuffle.is_none() {
            let order: Vec<TrackUid> = q.entries().iter().map(|e| e.track).collect();
            assert_eq!(order, (1..=7).map(t).collect::<Vec<_>>());
            for want in [5, 6, 7, 1, 2, 3, 4] {
                q.apply(QueueOp::Advance { from: q.current() }).unwrap();
                assert_eq!(q.current(), Some(of(&q, want)));
            }
        }
        assert!(q.apply(QueueOp::Fill { tracks: vec![t(9)], beside: EntryId(99), after: true }).is_err());
    }
}
