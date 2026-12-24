//! The whole library, shuffled and dealt in parts: every song comes, and none twice before every other one did.

use std::collections::HashSet;

use chorus_domain::audio::Codec;
use chorus_domain::id::{Id, TrackUid, UserId};
use chorus_domain::queue::{ContextRef, Queue, QueueOp, Repeat};
use chorus_domain::shuffle::Algorithm;
use chorus_store::testutil::{DIR, file, owner, store};
use chorus_store::{Store, StoreOptions, Years};

use crate::services::Services;

/// More than twice what is dealt at once.
const SONGS: u32 = 700;

/// The library is these songs now.
async fn scan(store: &Store, songs: impl Iterator<Item = u32>) {
    let scan = store.begin_scan(DIR).await.unwrap();
    let mut tx = store.write().await.unwrap();
    for n in songs {
        let song = file(&format!("Burial/Untrue/{n:03}.opus"), &format!("Song {n}"), n, Codec::Opus);
        tx.upsert_local_file(&song, scan).await.unwrap();
    }
    tx.mark_missing(scan).await.unwrap();
    tx.commit().await.unwrap();
}

/// Every song a shuffle may choose.
async fn library(store: &Store, user: UserId) -> HashSet<TrackUid> {
    let all = store.mix_candidates(user, Years::default(), None).await.unwrap();
    let ids: Vec<_> = all.iter().map(|c| Id::from_raw(c.track)).collect();
    store.uids_of(&ids).await.unwrap().into_values().collect()
}

struct Listener {
    store: Store,
    user: UserId,
}

impl Listener {
    async fn queue(&self) -> Queue {
        self.store.queue(self.user).await.unwrap().queue
    }

    /// An edit, and what the server does after each.
    async fn edit(&self, op: QueueOp) -> Queue {
        let queues = Services::new(&self.store).queue();
        let version = self.queue().await.version();
        queues.edit(self.user, version, op).await.unwrap().unwrap();
        queues.deal(self.user).await.unwrap();
        let queue = self.queue().await;
        assert!(queue.entries().len() <= 500, "short enough to be told to every device");
        queue
    }

    async fn shuffle_everything(&self) {
        let library = Services::new(&self.store).library();
        let (_, _, tracks) = library.shuffled_uids(self.user, (Years::default(), None), 300, None).await.unwrap();
        let source = ContextRef::Library { whole: true };
        self.edit(QueueOp::PlayContext { source, tracks, start: None, seed: 1 }).await;
    }

    async fn next(&self) {
        let from = self.queue().await.current();
        self.edit(QueueOp::Advance { from }).await;
    }

    /// The songs that play from now on, `n` at most.
    async fn hear(&self, n: usize) -> Vec<TrackUid> {
        let mut heard = Vec::new();
        while heard.len() < n
            && let Some(t) = self.queue().await.current_track()
        {
            heard.push(t);
            self.next().await;
        }
        heard
    }
}

/// `heard` has no song twice.
fn once(heard: &[TrackUid]) -> HashSet<TrackUid> {
    let all: HashSet<TrackUid> = heard.iter().copied().collect();
    assert_eq!(all.len(), heard.len(), "a song came twice");
    all
}

async fn listener() -> (Listener, tempfile::TempDir) {
    let (store, dir) = store().await;
    let user = owner(&store).await;
    scan(&store, 1..=SONGS).await;
    let l = Listener { store, user };
    l.shuffle_everything().await;
    (l, dir)
}

#[tokio::test]
async fn every_song_comes_once_and_again_only_with_repeat() {
    let (l, _dir) = listener().await;
    let all = library(&l.store, l.user).await;
    assert_eq!(all.len(), SONGS as usize);
    l.edit(QueueOp::SetRepeat { repeat: Repeat::All }).await;
    assert_eq!(once(&l.hear(all.len()).await), all);
    // The next pass has begun: the rest of it, and there it ends.
    l.edit(QueueOp::SetRepeat { repeat: Repeat::Off }).await;
    assert_eq!(once(&l.hear(usize::MAX).await), all);
    assert_eq!(l.queue().await.current(), None);
}

#[tokio::test]
async fn edits_in_the_middle_lose_and_repeat_nothing() {
    let (l, _dir) = listener().await;
    let all = library(&l.store, l.user).await;
    let mut heard = l.hear(150).await;

    // One goes, another plays next.
    let queue = l.queue().await;
    let (_, to_come) = queue.context_parts();
    let (gone, next) = (to_come[40], to_come[60]);
    l.edit(QueueOp::Remove { entries: vec![gone.id] }).await;
    l.edit(QueueOp::Move { entry: next.id, before: None }).await;
    heard.extend(l.hear(1).await);
    assert_eq!(l.queue().await.current_track(), Some(next.track));
    heard.extend(l.hear(100).await);

    // Back, and on again.
    let at = l.queue().await;
    l.edit(QueueOp::Previous { from: at.current() }).await;
    assert_eq!(l.queue().await.current_track(), heard.last().copied());
    l.next().await;
    assert_eq!(l.queue().await.current_track(), at.current_track());

    // Another shuffler, then none.
    let to_come = |q: &Queue| q.context_parts().1.iter().map(|e| e.track).collect::<Vec<_>>();
    let before = to_come(&l.queue().await);
    let after = to_come(&l.edit(QueueOp::SetShuffle { shuffle: Some(Algorithm::Pure), seed: 3 }).await);
    assert_eq!(after.len(), 300);
    assert_ne!(once(&after), once(&before), "chosen from every song that is left, not from the same ones");
    heard.extend(l.hear(50).await);
    let before = to_come(&l.queue().await);
    assert_eq!(to_come(&l.edit(QueueOp::SetShuffle { shuffle: None, seed: 0 }).await), before);

    heard.extend(l.hear(usize::MAX).await);
    let mut came = once(&heard);
    assert!(came.insert(gone.track), "taken out, it doesn't come");
    assert_eq!(came, all);
}

#[tokio::test]
async fn a_restart_goes_on_with_the_same_shuffle() {
    let (l, dir) = listener().await;
    let all = library(&l.store, l.user).await;
    let mut heard = l.hear(350).await;
    let Listener { store, user } = l;
    drop(store);
    let store = Store::open(&dir.path().join("chorus.db"), &StoreOptions::default()).await.unwrap();
    heard.extend(Listener { store, user }.hear(usize::MAX).await);
    assert_eq!(once(&heard), all);
}

#[tokio::test]
async fn a_library_may_grow_and_shrink_meanwhile() {
    let (l, _dir) = listener().await;
    let before = library(&l.store, l.user).await;
    let mut heard = l.hear(50).await;
    let in_queue: HashSet<TrackUid> = l.queue().await.entries().iter().map(|e| e.track).collect();
    scan(&l.store, 101..=SONGS + 50).await;
    let after = library(&l.store, l.user).await;
    assert_eq!((after.difference(&before).count(), before.difference(&after).count()), (50, 100));

    heard.extend(l.hear(usize::MAX).await);
    let came = once(&heard);
    assert!(after.is_subset(&came), "every song there is, the new ones too");
    let gone: Vec<_> = came.difference(&after).collect();
    assert!(gone.iter().all(|t| in_queue.contains(*t)), "none that was gone before it was dealt");
}

#[tokio::test]
async fn any_other_list_is_left_alone() {
    let (l, _dir) = listener().await;
    let tracks: Vec<TrackUid> = library(&l.store, l.user).await.into_iter().collect();
    assert!(l.store.queue_with_deck(l.user).await.unwrap().is_some());
    // A library as an older app sends it: all of it at once.
    let source = ContextRef::Library { whole: false };
    let op = QueueOp::PlayContext { source, tracks: tracks.clone(), start: None, seed: 1 };
    let version = l.queue().await.version();
    let stored = Services::new(&l.store).queue().edit(l.user, version, op).await.unwrap().unwrap();
    assert_eq!(stored.queue.entries().len(), tracks.len());
    assert_eq!(l.store.queue_with_deck(l.user).await.unwrap(), None);
    assert_eq!(Services::new(&l.store).queue().deal(l.user).await.unwrap(), None);
}
