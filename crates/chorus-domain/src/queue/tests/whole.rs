//! The whole library, shuffled: the queue holds a part of it (docs/design/SHUFFLE.md, "The whole library").

use super::*;

fn library(q: &mut Queue, ns: &[i64], start: usize) {
    let source = ContextRef::Library { whole: true };
    q.apply(QueueOp::PlayContext { source, tracks: ts(ns), start: Some(start), seed: 7 }).unwrap();
}

fn shuffle(q: &mut Queue, shuffle: Option<Algorithm>) {
    q.apply(QueueOp::SetShuffle { shuffle, seed: 5 }).unwrap();
}

fn sorted(mut ns: Vec<i64>) -> Vec<i64> {
    ns.sort_unstable();
    ns
}

/// What the wire says; an older app sends no `whole`, and doesn't mind one.
#[test]
fn a_plain_library_looks_as_it_did() {
    let json = |whole| serde_json::to_string(&ContextRef::Library { whole }).unwrap();
    assert_eq!(json(false), r#"{"kind":"library"}"#);
    assert_eq!(json(true), r#"{"kind":"library","whole":true}"#);
    let old: ContextRef = serde_json::from_str(r#"{"kind":"library"}"#).unwrap();
    assert_eq!(old, ContextRef::Library { whole: false });
}

#[test]
fn the_shuffle_button_changes_only_what_is_to_come() {
    let mut q = Queue::default();
    library(&mut q, &(1..=30).collect::<Vec<_>>(), 0);
    for _ in 0..9 {
        advance(&mut q);
    }
    let played: Vec<i64> = (1..=10).collect();
    shuffle(&mut q, Some(Algorithm::Pure));
    let order = flat(&q);
    assert_eq!((&order[..10], now(&q)), (&played[..], Some(10)));
    assert_ne!(order[10..], (11..=30).collect::<Vec<_>>());
    assert_eq!(sorted(order[10..].to_vec()), (11..=30).collect::<Vec<_>>());
    // Off: there is no other order to go back to, and nothing is lost.
    shuffle(&mut q, None);
    assert_eq!((flat(&q), now(&q)), (order, Some(10)));
    q.validate().unwrap();
}

#[test]
fn a_long_list_keeps_its_first_songs() {
    let mut q = Queue::default();
    shuffle(&mut q, Some(Algorithm::Pure));
    library(&mut q, &(1..=1000).collect::<Vec<_>>(), 700);
    let (version, order) = (q.version(), flat(&q));
    let double = q.entries()[2].id;
    q.shorten(&HashSet::from([double]));
    let mut kept = order[..DEALT_AHEAD + 2].to_vec();
    kept.remove(2);
    assert_eq!((flat(&q), now(&q), q.version()), (kept, Some(701), version));
    q.validate().unwrap();
}

#[test]
fn songs_are_dealt_behind_the_others_and_old_ones_go() {
    let mut q = Queue::default();
    library(&mut q, &(1..=250).collect::<Vec<_>>(), 0);
    shuffle(&mut q, Some(Algorithm::Spread));
    let order = flat(&q);
    for _ in 0..200 {
        advance(&mut q);
    }
    q.apply(QueueOp::PlayNext { tracks: ts(&[900]) }).unwrap();
    let (version, playing) = (q.version().0, now(&q));
    let out = q.entries().iter().find(|e| num(e.track) == order[240]).unwrap().id;
    q.deal(&HashSet::from([out]), &ts(&[501, 502])).unwrap();
    assert_eq!((now(&q), q.version().0), (playing, version + 1));
    let mut expected = order[100..=200].to_vec();
    expected.push(900);
    expected.extend(order[201..].iter().filter(|n| **n != order[240]));
    expected.extend([501, 502]);
    assert_eq!(flat(&q), expected, "100 played, what plays, the user's own, and what comes");
    let mut q = q.validate().unwrap();
    // Going back works as far as the history does, and forward again.
    for _ in 0..MAX_HISTORY {
        q.apply(QueueOp::Previous { from: q.current() }).unwrap();
    }
    assert_eq!(now(&q), Some(order[100]));
    let mut came = Vec::new();
    while let Some(n) = now(&q) {
        came.push(n);
        advance(&mut q);
    }
    assert_eq!(came, [vec![order[100], 900], expected[1..=100].to_vec(), expected[102..].to_vec()].concat());
}

#[test]
fn songs_are_dealt_while_the_users_own_song_plays() {
    let mut q = Queue::default();
    library(&mut q, &(1..=150).collect::<Vec<_>>(), 119);
    q.apply(QueueOp::PlayNext { tracks: ts(&[900]) }).unwrap();
    advance(&mut q);
    q.deal(&HashSet::new(), &ts(&[501])).unwrap();
    assert_eq!(now(&q), Some(900));
    advance(&mut q);
    assert_eq!(now(&q), Some(121));
    q.apply(QueueOp::Previous { from: q.current() }).unwrap();
    q.apply(QueueOp::Previous { from: q.current() }).unwrap();
    assert_eq!(now(&q), Some(120));
    q.validate().unwrap();
}
